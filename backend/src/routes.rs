//! The HTTP API, mounted below `/api/admin/extensions/dev.hungernet.activitymanager`.
//!
//! Only `router` is public to the crate, and it wraps every route in `superusers_only`.

use crate::{
    PACKAGE_NAME,
    export::{Format, export},
    logs::{Filter, Log, Target},
    store::{self, Actor, Changes, Outcome, Purge, Redaction, RuleOptions},
};
use axum::{
    Json,
    extract::{Path, Query, Request},
    http::StatusCode,
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use shared::{
    ApiError, GetState, State,
    models::{
        Pagination, PaginationParams,
        admin_activity::GetAdminActivityLogger,
        user::{GetPermissionManager, GetUser, PermissionManager},
    },
    response::{ApiResponse, ApiResponseResult},
};
use sqlx::{Postgres, QueryBuilder, Row, postgres::PgRow};
use utoipa_axum::router::OpenApiRouter;

const MAX_REASON_CHARS: usize = 500;

pub fn router(router: OpenApiRouter<State>) -> OpenApiRouter<State> {
    let path = |suffix: &str| format!("/extensions/{PACKAGE_NAME}{suffix}");

    router
        .route(&path("/logs"), get(list_logs))
        .route(&path("/entries/{log}"), get(list_entries))
        .route(&path("/entries/{log}/preview"), post(preview_entries))
        .route(&path("/entries/{log}/edit"), post(edit_entries))
        .route(&path("/entries/{log}/redact"), post(redact_entries))
        .route(&path("/entries/{log}/delete"), post(delete_entries))
        .route(&path("/entries/{log}/pin"), post(pin_entries))
        .route(&path("/entries/{log}/unpin"), post(unpin_entries))
        .route(&path("/entries/{log}/export"), get(export_entries))
        .route(&path("/entries/{log}/{entry}/history"), get(entry_history))
        .route(&path("/pins"), get(list_pins))
        .route(&path("/history"), get(list_history))
        .route(&path("/history/purge"), post(purge_history))
        .route(&path("/history/{batch}/changes"), get(list_changes))
        .route(&path("/history/{batch}/undo"), post(undo_batch))
        .route(&path("/history/{batch}/purge"), post(purge_batch))
        .route(&path("/rules"), get(list_rules).post(create_rule))
        .route(&path("/rules/preview"), post(preview_rule))
        .route(&path("/rules/{rule}"), put(update_rule).delete(delete_rule))
        .route(&path("/rules/{rule}/run"), post(run_rule))
        .route_layer(axum::middleware::from_fn(superusers_only))
}

/// Full administrators only, whatever admin permissions a role grants. The history names a person
/// for every action, so admin API keys, which belong to nobody, are refused as well.
async fn superusers_only(request: Request, next: Next) -> Response {
    let refused = match request.extensions().get::<PermissionManager>() {
        Some(permissions)
            if permissions.is_unrestricted_admin() && !uses_admin_api_key(permissions) =>
        {
            permissions.deny_while_impersonating().err()
        }
        _ => Some(
            ApiResponse::error("only superusers can manage activity logs")
                .with_status(StatusCode::FORBIDDEN),
        ),
    };

    match refused {
        Some(response) => response.into_response(),
        None => next.run(request).await,
    }
}

#[cfg(panel_1_3)]
fn uses_admin_api_key(permissions: &PermissionManager) -> bool {
    permissions.admin_api_key_uuid().is_some()
}

/// Panels before 1.3.0 have no admin API keys.
#[cfg(not(panel_1_3))]
fn uses_admin_api_key(_permissions: &PermissionManager) -> bool {
    false
}

/// Asks for the password or second factor again before something is erased for good.
#[cfg(panel_1_3)]
async fn confirm_sign_in(
    permissions: &PermissionManager,
    state: &State,
) -> Result<(), ApiResponse> {
    use shared::models::user_session::UserSessionReauthenticationLevel;

    permissions
        .require_reauthentication(state, UserSessionReauthenticationLevel::Any)
        .await
}

/// Panels before 1.3.0 have no such prompt.
#[cfg(not(panel_1_3))]
async fn confirm_sign_in(
    _permissions: &PermissionManager,
    _state: &State,
) -> Result<(), ApiResponse> {
    Ok(())
}

fn check_pagination(pagination: &PaginationParams) -> Result<(), ApiResponse> {
    shared::utils::validate_data(pagination).map_err(|errors| {
        ApiResponse::new_serialized(ApiError::new_strings_value(errors))
            .with_status(StatusCode::BAD_REQUEST)
    })
}

/// Trims free text and turns an empty one into nothing.
fn optional_text(value: Option<String>) -> Result<Option<String>, ApiResponse> {
    let value = value
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    if value
        .as_ref()
        .is_some_and(|value| value.chars().count() > MAX_REASON_CHARS || value.contains('\0'))
    {
        return Err(ApiResponse::error(
            "Reasons and notes must be valid text of at most 500 characters.",
        ));
    }

    Ok(value)
}

fn actor(user: &GetUser) -> Actor {
    Actor {
        uuid: Some(user.uuid),
        name: user.username.to_string(),
    }
}

fn not_found(what: &str) -> ApiResponse {
    ApiResponse::error(format!("{what} not found")).with_status(StatusCode::NOT_FOUND)
}

/// Runs `SELECT {columns} {body} ORDER BY {order}` for one page, and counts all of it.
async fn paginate<T: Serialize>(
    state: &State,
    pagination: &PaginationParams,
    columns: &str,
    body: impl Fn(&mut QueryBuilder<Postgres>),
    order: &str,
    map: impl Fn(PgRow) -> Result<T, sqlx::Error>,
) -> Result<Pagination<T>, sqlx::Error> {
    let mut count = QueryBuilder::new("SELECT COUNT(*) ");
    body(&mut count);
    let mut page = QueryBuilder::new(format!("SELECT {columns} "));
    body(&mut page);
    page.push(format!(" ORDER BY {order} LIMIT "))
        .push_bind(pagination.per_page)
        .push(" OFFSET ")
        .push_bind((pagination.page - 1) * pagination.per_page);

    // The primary, because a page is reloaded right after changing it.
    let pool = state.database.write();
    let (total, rows) = tokio::try_join!(
        count.build_query_scalar::<i64>().fetch_one(pool),
        page.build().fetch_all(pool)
    )?;

    Ok(Pagination {
        total,
        per_page: pagination.per_page,
        page: pagination.page,
        data: rows.into_iter().map(map).collect::<Result<_, _>>()?,
    })
}

/// The logs this panel has, for the page to offer.
async fn list_logs() -> ApiResponseResult {
    ApiResponse::new_serialized(json!({ "logs": Log::ALL })).ok()
}

async fn list_entries(
    state: GetState,
    Path(log): Path<Log>,
    Query(pagination): Query<PaginationParams>,
    Query(filter): Query<ListFilter>,
) -> ApiResponseResult {
    check_pagination(&pagination)?;
    let filter = Filter::from(filter);
    filter.validate().map_err(ApiResponse::error)?;

    let entries = paginate(
        &state,
        &pagination,
        &format!(
            "{} AS entry, {} AS pinned, (
                SELECT COUNT(*) FROM activity_manager_changes c
                WHERE c.log = '{}' AND c.entry_uuid = a.activity_manager_uuid AND c.undone IS NULL
            ) AS changes",
            log.snapshot_sql(),
            log.pinned_sql(),
            log.as_str()
        ),
        |query| {
            query.push(format!("FROM {} a WHERE TRUE", log.table()));
            filter.push(log, query);
        },
        "a.created DESC, a.activity_manager_uuid DESC",
        |row| {
            Ok(json!({
                "entry": row.try_get::<Value, _>("entry")?,
                "pinned": row.try_get::<bool, _>("pinned")?,
                "changes": row.try_get::<i64, _>("changes")?,
            }))
        },
    )
    .await?;

    ApiResponse::new_serialized(json!({ "entries": entries })).ok()
}

/// `Filter` as query parameters, which share the query string with other extractors and so cannot
/// reject unknown keys.
#[derive(Deserialize)]
struct ListFilter {
    search: Option<String>,
    event: Option<String>,
    actor: Option<String>,
    subject: Option<String>,
    ip: Option<String>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
}

impl From<ListFilter> for Filter {
    fn from(filter: ListFilter) -> Self {
        Self {
            search: filter.search,
            event: filter.event,
            actor: filter.actor,
            subject: filter.subject,
            ip: filter.ip,
            from: filter.from,
            to: filter.to,
        }
    }
}

async fn preview_entries(
    state: GetState,
    Path(log): Path<Log>,
    Json(filter): Json<Filter>,
) -> ApiResponseResult {
    filter.validate().map_err(ApiResponse::error)?;

    let pool = state.database.write();
    let as_of: DateTime<Utc> = sqlx::query_scalar("SELECT now()").fetch_one(pool).await?;
    let target = Target::Matching { filter, as_of };
    let mut query = QueryBuilder::new(format!(
        "SELECT COUNT(*) AS total, COUNT(*) FILTER (WHERE {}) AS pinned FROM {} a WHERE TRUE",
        log.pinned_sql(),
        log.table()
    ));
    target.push(log, &mut query);
    let row = query.build().fetch_one(pool).await?;

    ApiResponse::new_serialized(json!({
        "as_of": as_of,
        "total": row.try_get::<i64, _>("total")?,
        "pinned": row.try_get::<i64, _>("pinned")?,
    }))
    .ok()
}

#[derive(Deserialize)]
struct EditPayload {
    target: Target,
    changes: Changes,
    reason: Option<String>,
}

async fn edit_entries(
    state: GetState,
    user: GetUser,
    logger: GetAdminActivityLogger,
    Path(log): Path<Log>,
    Json(payload): Json<EditPayload>,
) -> ApiResponseResult {
    payload.target.validate().map_err(ApiResponse::error)?;
    payload
        .changes
        .validate(&payload.target)
        .map_err(ApiResponse::error)?;
    let reason = optional_text(payload.reason)?;

    let outcome = store::edit(
        state.database.write(),
        log,
        &payload.target,
        &payload.changes,
        &actor(&user),
        reason.as_deref(),
    )
    .await?;
    finish(&logger, "entries.edit", log, outcome).await
}

#[derive(Deserialize)]
struct RedactPayload {
    target: Target,
    redaction: Redaction,
    reason: Option<String>,
}

async fn redact_entries(
    state: GetState,
    permissions: GetPermissionManager,
    user: GetUser,
    logger: GetAdminActivityLogger,
    Path(log): Path<Log>,
    Json(payload): Json<RedactPayload>,
) -> ApiResponseResult {
    payload.target.validate().map_err(ApiResponse::error)?;
    payload.redaction.validate().map_err(ApiResponse::error)?;
    let reason = optional_text(payload.reason)?;
    if !payload.redaction.keep_original {
        confirm_sign_in(&permissions, &state).await?;
    }

    let outcome = store::redact(
        state.database.write(),
        log,
        &payload.target,
        &payload.redaction,
        &actor(&user),
        reason.as_deref(),
    )
    .await?;
    finish(&logger, "entries.redact", log, outcome).await
}

#[derive(Deserialize)]
struct DeletePayload {
    target: Target,
    reason: Option<String>,
}

async fn delete_entries(
    state: GetState,
    user: GetUser,
    logger: GetAdminActivityLogger,
    Path(log): Path<Log>,
    Json(payload): Json<DeletePayload>,
) -> ApiResponseResult {
    payload.target.validate().map_err(ApiResponse::error)?;
    let reason = optional_text(payload.reason)?;

    let outcome = store::delete(
        state.database.write(),
        log,
        &payload.target,
        &actor(&user),
        reason.as_deref(),
    )
    .await?;
    finish(&logger, "entries.delete", log, outcome).await
}

/// Notes the action in the panel's own admin log too, without repeating what the entries said.
async fn finish(
    logger: &GetAdminActivityLogger,
    event: &str,
    log: Log,
    outcome: Outcome,
) -> ApiResponseResult {
    if outcome.affected > 0 {
        logger
            .log(
                format!("activity-manager:{event}"),
                json!({ "log": log, "count": outcome.affected }),
            )
            .await;
    }

    ApiResponse::new_serialized(outcome).ok()
}

#[derive(Deserialize)]
struct PinPayload {
    uuids: Vec<uuid::Uuid>,
    note: Option<String>,
}

async fn pin_entries(
    state: GetState,
    user: GetUser,
    logger: GetAdminActivityLogger,
    Path(log): Path<Log>,
    Json(payload): Json<PinPayload>,
) -> ApiResponseResult {
    let target = Target::Selected {
        uuids: payload.uuids.clone(),
    };
    target.validate().map_err(ApiResponse::error)?;
    let note = optional_text(payload.note)?;

    let affected = store::pin(
        state.database.write(),
        log,
        &payload.uuids,
        note.as_deref(),
        &actor(&user),
    )
    .await?;
    let outcome = Outcome {
        affected,
        skipped: 0,
    };
    finish(&logger, "entries.pin", log, outcome).await
}

async fn unpin_entries(
    state: GetState,
    logger: GetAdminActivityLogger,
    Path(log): Path<Log>,
    Json(payload): Json<PinPayload>,
) -> ApiResponseResult {
    let affected = store::unpin(state.database.write(), log, &payload.uuids).await?;
    let outcome = Outcome {
        affected,
        skipped: 0,
    };
    finish(&logger, "entries.unpin", log, outcome).await
}

#[derive(Deserialize)]
struct ExportParams {
    format: Format,
}

async fn export_entries(
    state: GetState,
    logger: GetAdminActivityLogger,
    Path(log): Path<Log>,
    Query(params): Query<ExportParams>,
    Query(filter): Query<ListFilter>,
) -> ApiResponseResult {
    let filter = Filter::from(filter);
    filter.validate().map_err(ApiResponse::error)?;

    logger
        .log(
            "activity-manager:entries.export",
            json!({ "log": log, "format": params.format }),
        )
        .await;

    export(&state, log, filter, params.format)
}

const CHANGE_COLUMNS: &str = "c.id, c.log, c.entry_uuid, c.before, c.after, c.undone, c.purged,
    b.uuid AS batch_uuid, b.action, b.actor_name, b.reason, b.created";

fn map_change(row: PgRow) -> Result<Value, sqlx::Error> {
    Ok(json!({
        "id": row.try_get::<i64, _>("id")?,
        "log": row.try_get::<String, _>("log")?,
        "entry_uuid": row.try_get::<uuid::Uuid, _>("entry_uuid")?,
        "before": row.try_get::<Option<Value>, _>("before")?,
        "after": row.try_get::<Option<Value>, _>("after")?,
        "undone": row.try_get::<Option<DateTime<Utc>>, _>("undone")?,
        "purged": row.try_get::<Option<DateTime<Utc>>, _>("purged")?,
        "batch_uuid": row.try_get::<uuid::Uuid, _>("batch_uuid")?,
        "action": row.try_get::<String, _>("action")?,
        "actor_name": row.try_get::<String, _>("actor_name")?,
        "reason": row.try_get::<Option<String>, _>("reason")?,
        "created": row.try_get::<DateTime<Utc>, _>("created")?,
    }))
}

async fn entry_history(
    state: GetState,
    Path((log, entry)): Path<(Log, uuid::Uuid)>,
    Query(pagination): Query<PaginationParams>,
) -> ApiResponseResult {
    check_pagination(&pagination)?;

    let changes = paginate(
        &state,
        &pagination,
        CHANGE_COLUMNS,
        |query| {
            query
                .push(
                    "FROM activity_manager_changes c
                    JOIN activity_manager_batches b ON b.uuid = c.batch_uuid WHERE c.log = ",
                )
                .push_bind(log.as_str())
                .push(" AND c.entry_uuid = ")
                .push_bind(entry);
        },
        "c.id DESC",
        map_change,
    )
    .await?;

    ApiResponse::new_serialized(json!({ "changes": changes })).ok()
}

async fn list_changes(
    state: GetState,
    Path(batch): Path<uuid::Uuid>,
    Query(pagination): Query<PaginationParams>,
) -> ApiResponseResult {
    check_pagination(&pagination)?;

    let changes = paginate(
        &state,
        &pagination,
        CHANGE_COLUMNS,
        |query| {
            query
                .push(
                    "FROM activity_manager_changes c
                    JOIN activity_manager_batches b ON b.uuid = c.batch_uuid WHERE b.uuid = ",
                )
                .push_bind(batch);
        },
        "c.id",
        map_change,
    )
    .await?;

    ApiResponse::new_serialized(json!({ "changes": changes })).ok()
}

async fn list_pins(
    state: GetState,
    Query(pagination): Query<PaginationParams>,
) -> ApiResponseResult {
    check_pagination(&pagination)?;

    let mut in_log = String::from("CASE p.log");
    for log in Log::ALL {
        in_log.push_str(&format!(
            " WHEN '{}' THEN EXISTS (SELECT 1 FROM {} a WHERE a.activity_manager_uuid = p.entry_uuid)",
            log.as_str(),
            log.table()
        ));
    }
    in_log.push_str(" ELSE FALSE END");

    let pins = paginate(
        &state,
        &pagination,
        &format!("p.*, {in_log} AS in_log"),
        |query| {
            query.push("FROM activity_manager_pins p");
        },
        "p.created DESC, p.uuid",
        |row| {
            Ok(json!({
                "log": row.try_get::<String, _>("log")?,
                "entry": row.try_get::<Value, _>("snapshot")?,
                "note": row.try_get::<Option<String>, _>("note")?,
                "actor_name": row.try_get::<String, _>("actor_name")?,
                "in_log": row.try_get::<bool, _>("in_log")?,
                "created": row.try_get::<DateTime<Utc>, _>("created")?,
            }))
        },
    )
    .await?;

    ApiResponse::new_serialized(json!({ "pins": pins })).ok()
}

async fn list_history(
    state: GetState,
    Query(pagination): Query<PaginationParams>,
) -> ApiResponseResult {
    check_pagination(&pagination)?;

    let batches = paginate(
        &state,
        &pagination,
        "b.*, (
            SELECT COUNT(*) FROM activity_manager_changes c WHERE c.batch_uuid = b.uuid
                AND c.undone IS NULL AND c.purged IS NULL
        ) AS undoable, (
            SELECT COUNT(*) FROM activity_manager_changes c WHERE c.batch_uuid = b.uuid
                AND c.undone IS NOT NULL
        ) AS undone, (
            SELECT COUNT(*) FROM activity_manager_changes c WHERE c.batch_uuid = b.uuid
                AND c.purged IS NOT NULL
        ) AS purged",
        |query| {
            query.push("FROM activity_manager_batches b");
        },
        "b.created DESC, b.uuid",
        |row| {
            Ok(json!({
                "uuid": row.try_get::<uuid::Uuid, _>("uuid")?,
                "action": row.try_get::<String, _>("action")?,
                "log": row.try_get::<Option<String>, _>("log")?,
                "actor_name": row.try_get::<String, _>("actor_name")?,
                "reason": row.try_get::<Option<String>, _>("reason")?,
                "details": row.try_get::<Value, _>("details")?,
                "entry_count": row.try_get::<i64, _>("entry_count")?,
                "undoable": row.try_get::<i64, _>("undoable")?,
                "undone": row.try_get::<i64, _>("undone")?,
                "purged": row.try_get::<i64, _>("purged")?,
                "created": row.try_get::<DateTime<Utc>, _>("created")?,
            }))
        },
    )
    .await?;

    ApiResponse::new_serialized(json!({ "batches": batches })).ok()
}

#[derive(Deserialize)]
struct ReasonPayload {
    reason: Option<String>,
}

async fn undo_batch(
    state: GetState,
    user: GetUser,
    logger: GetAdminActivityLogger,
    Path(batch): Path<uuid::Uuid>,
    Json(payload): Json<ReasonPayload>,
) -> ApiResponseResult {
    let reason = optional_text(payload.reason)?;
    let outcome = store::undo(
        state.database.write(),
        batch,
        &actor(&user),
        reason.as_deref(),
    )
    .await?
    .ok_or_else(|| not_found("undoable action"))?;

    log_history(&logger, "history.undo", json!({ "batch": batch }), &outcome).await;
    ApiResponse::new_serialized(outcome).ok()
}

async fn purge_batch(
    state: GetState,
    permissions: GetPermissionManager,
    user: GetUser,
    logger: GetAdminActivityLogger,
    Path(batch): Path<uuid::Uuid>,
    Json(payload): Json<ReasonPayload>,
) -> ApiResponseResult {
    let reason = optional_text(payload.reason)?;
    purge(
        &state,
        &permissions,
        &user,
        &logger,
        Purge::Batch(batch),
        reason,
    )
    .await
}

#[derive(Deserialize)]
struct PurgePayload {
    older_than_days: i32,
    reason: Option<String>,
}

async fn purge_history(
    state: GetState,
    permissions: GetPermissionManager,
    user: GetUser,
    logger: GetAdminActivityLogger,
    Json(payload): Json<PurgePayload>,
) -> ApiResponseResult {
    if !(0..=36_500).contains(&payload.older_than_days) {
        return ApiResponse::error("The age must be between 0 and 36,500 days.").ok();
    }
    let reason = optional_text(payload.reason)?;
    let target = Purge::OlderThanDays(payload.older_than_days);
    purge(&state, &permissions, &user, &logger, target, reason).await
}

async fn purge(
    state: &GetState,
    permissions: &GetPermissionManager,
    user: &GetUser,
    logger: &GetAdminActivityLogger,
    target: Purge,
    reason: Option<String>,
) -> ApiResponseResult {
    confirm_sign_in(permissions, state).await?;

    let outcome = store::purge(
        state.database.write(),
        &target,
        &actor(user),
        reason.as_deref(),
    )
    .await?;
    let details = match target {
        Purge::Batch(batch) => json!({ "batch": batch }),
        Purge::OlderThanDays(days) => json!({ "older_than_days": days }),
    };
    log_history(logger, "history.purge", details, &outcome).await;

    ApiResponse::new_serialized(outcome).ok()
}

async fn log_history(
    logger: &GetAdminActivityLogger,
    event: &str,
    mut details: Value,
    outcome: &Outcome,
) {
    if outcome.affected == 0 {
        return;
    }
    details["count"] = json!(outcome.affected);
    logger
        .log(format!("activity-manager:{event}"), details)
        .await;
}

async fn list_rules(state: GetState) -> ApiResponseResult {
    let rules = sqlx::query("SELECT * FROM activity_manager_rules ORDER BY created, uuid")
        .fetch_all(state.database.write())
        .await?
        .into_iter()
        .map(map_rule)
        .collect::<Result<Vec<_>, _>>()?;

    ApiResponse::new_serialized(json!({ "rules": rules })).ok()
}

fn map_rule(row: PgRow) -> Result<Value, sqlx::Error> {
    Ok(json!({
        "uuid": row.try_get::<uuid::Uuid, _>("uuid")?,
        "name": row.try_get::<String, _>("name")?,
        "enabled": row.try_get::<bool, _>("enabled")?,
        "log": row.try_get::<String, _>("log")?,
        "event_pattern": row.try_get::<String, _>("event_pattern")?,
        "older_than_days": row.try_get::<i32, _>("older_than_days")?,
        "keep_restorable": row.try_get::<bool, _>("keep_restorable")?,
        "last_run": row.try_get::<Option<DateTime<Utc>>, _>("last_run")?,
        "last_deleted": row.try_get::<i64, _>("last_deleted")?,
    }))
}

async fn preview_rule(state: GetState, Json(rule): Json<RuleOptions>) -> ApiResponseResult {
    rule.validate().map_err(ApiResponse::error)?;

    ApiResponse::new_serialized(json!({
        "total": rule.count(state.database.write()).await?,
    }))
    .ok()
}

async fn create_rule(
    state: GetState,
    logger: GetAdminActivityLogger,
    Json(rule): Json<RuleOptions>,
) -> ApiResponseResult {
    rule.validate().map_err(ApiResponse::error)?;

    let row = sqlx::query(
        "INSERT INTO activity_manager_rules
            (name, enabled, log, event_pattern, older_than_days, keep_restorable)
        VALUES ($1, $2, $3, $4, $5, $6)
        RETURNING *",
    )
    .bind(rule.name.trim())
    .bind(rule.enabled)
    .bind(rule.log.as_str())
    .bind(rule.event_pattern.trim())
    .bind(rule.older_than_days)
    .bind(rule.keep_restorable)
    .fetch_one(state.database.write())
    .await?;

    finish_rule(&logger, "rule.create", map_rule(row)?).await
}

async fn update_rule(
    state: GetState,
    logger: GetAdminActivityLogger,
    Path(uuid): Path<uuid::Uuid>,
    Json(rule): Json<RuleOptions>,
) -> ApiResponseResult {
    rule.validate().map_err(ApiResponse::error)?;

    let row = sqlx::query(
        "UPDATE activity_manager_rules SET name = $2, enabled = $3, log = $4, event_pattern = $5,
            older_than_days = $6, keep_restorable = $7
        WHERE uuid = $1
        RETURNING *",
    )
    .bind(uuid)
    .bind(rule.name.trim())
    .bind(rule.enabled)
    .bind(rule.log.as_str())
    .bind(rule.event_pattern.trim())
    .bind(rule.older_than_days)
    .bind(rule.keep_restorable)
    .fetch_optional(state.database.write())
    .await?
    .ok_or_else(|| not_found("rule"))?;

    finish_rule(&logger, "rule.update", map_rule(row)?).await
}

async fn delete_rule(
    state: GetState,
    logger: GetAdminActivityLogger,
    Path(uuid): Path<uuid::Uuid>,
) -> ApiResponseResult {
    let row = sqlx::query("DELETE FROM activity_manager_rules WHERE uuid = $1 RETURNING *")
        .bind(uuid)
        .fetch_optional(state.database.write())
        .await?
        .ok_or_else(|| not_found("rule"))?;

    finish_rule(&logger, "rule.delete", map_rule(row)?).await
}

async fn finish_rule(
    logger: &GetAdminActivityLogger,
    event: &str,
    rule: Value,
) -> ApiResponseResult {
    logger
        .log(format!("activity-manager:{event}"), rule.clone())
        .await;

    ApiResponse::new_serialized(json!({ "rule": rule })).ok()
}

async fn run_rule(
    state: GetState,
    user: GetUser,
    logger: GetAdminActivityLogger,
    Path(uuid): Path<uuid::Uuid>,
) -> ApiResponseResult {
    let affected = store::run_rule(state.database.write(), uuid, &actor(&user))
        .await?
        .ok_or_else(|| not_found("rule"))?;
    let outcome = Outcome {
        affected,
        skipped: 0,
    };

    log_history(&logger, "rule.run", json!({ "rule": uuid }), &outcome).await;
    ApiResponse::new_serialized(outcome).ok()
}
