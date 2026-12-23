//! Every change to an activity log, together with the history that makes it reviewable.
//!
//! Each action runs in one transaction and leaves one row in `activity_manager_batches`, plus one
//! row in `activity_manager_changes` for every entry it touched.

use crate::logs::{Log, Target, push_event};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use sqlx::{Postgres, QueryBuilder, Row, Transaction, types::ipnetwork::IpNetwork};

pub const REDACTED: &str = "[redacted]";

/// The person behind an action. Background work has a name but no account.
pub struct Actor {
    pub uuid: Option<uuid::Uuid>,
    pub name: String,
}

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Outcome {
    pub affected: u64,
    /// Entries that were in scope but deliberately left alone.
    pub skipped: u64,
}

struct Batch<'a> {
    action: &'a str,
    log: Option<Log>,
    actor: &'a Actor,
    reason: Option<&'a str>,
    details: Value,
}

async fn open_batch(
    transaction: &mut Transaction<'_, Postgres>,
    batch: Batch<'_>,
) -> Result<uuid::Uuid, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO activity_manager_batches (action, log, actor_uuid, actor_name, reason, details)
        VALUES ($1, $2, $3, $4, $5, $6)
        RETURNING uuid",
    )
    .bind(batch.action)
    .bind(batch.log.map(Log::as_str))
    .bind(batch.actor.uuid)
    .bind(&batch.actor.name)
    .bind(batch.reason)
    .bind(batch.details)
    .fetch_one(&mut **transaction)
    .await
}

/// Records how many entries a batch touched. A batch that touched none is not worth keeping, so
/// its transaction is rolled back.
async fn close_batch(
    mut transaction: Transaction<'_, Postgres>,
    batch: uuid::Uuid,
    affected: u64,
) -> Result<(), sqlx::Error> {
    if affected == 0 {
        return transaction.rollback().await;
    }

    sqlx::query("UPDATE activity_manager_batches SET entry_count = $2 WHERE uuid = $1")
        .bind(batch)
        .bind(affected as i64)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await
}

/// The columns an edit can replace. `None` leaves a column as it is.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Changes {
    pub event: Option<String>,
    /// `null` clears the address.
    #[serde(deserialize_with = "present")]
    pub ip: Option<Option<IpNetwork>>,
    pub data: Option<Value>,
    pub created: Option<DateTime<Utc>>,
}

fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

impl Changes {
    pub fn validate(&self, target: &Target) -> Result<(), &'static str> {
        if self.event.is_none()
            && self.ip.is_none()
            && self.data.is_none()
            && self.created.is_none()
        {
            return Err("Choose at least one thing to change.");
        }
        if let Some(event) = &self.event
            && (event.trim().is_empty() || event.chars().count() > 255 || event.contains('\0'))
        {
            return Err("The event must contain 1 to 255 characters.");
        }
        if (self.data.is_some() || self.created.is_some()) && !target.is_single() {
            return Err("Data and time can only be changed for one entry at a time.");
        }
        if self.data.as_ref().is_some_and(contains_nul) {
            return Err("The data must not contain null characters.");
        }

        Ok(())
    }
}

/// PostgreSQL cannot store a null character in `jsonb`.
fn contains_nul(value: &Value) -> bool {
    match value {
        Value::String(text) => text.contains('\0'),
        Value::Array(items) => items.iter().any(contains_nul),
        Value::Object(fields) => fields
            .iter()
            .any(|(key, value)| key.contains('\0') || contains_nul(value)),
        _ => false,
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Redaction {
    pub ip: bool,
    /// Fields of the data, with dots reaching into nested objects.
    pub fields: Vec<String>,
    pub all_data: bool,
    /// Keeps the original in the history. Otherwise every copy the extension holds is erased.
    pub keep_original: bool,
}

impl Redaction {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !self.ip && !self.all_data && self.fields.is_empty() {
            return Err("Choose at least one thing to redact.");
        }
        if self.fields.len() > 20 {
            return Err("At most 20 fields can be redacted at once.");
        }
        if self.fields.iter().any(|field| {
            field.len() > 255
                || field.contains('\0')
                || field.split('.').any(|part| part.trim().is_empty())
        }) {
            return Err("Field names must not be empty. Use dots for nested fields: server.name");
        }

        Ok(())
    }
}

enum Update<'a> {
    Edit(&'a Changes),
    Redact(&'a Redaction),
}

impl Update<'_> {
    fn push_assignments(&self, query: &mut QueryBuilder<Postgres>) {
        // Assigning a column to itself keeps the list valid whatever else is left out.
        query.push("event = ");
        match self {
            Self::Edit(changes) => {
                match &changes.event {
                    Some(event) => query.push_bind(event.trim().to_string()),
                    None => query.push("a.event"),
                };
                if let Some(ip) = changes.ip {
                    query.push(", ip = ").push_bind(ip);
                }
                if let Some(data) = &changes.data {
                    query.push(", data = ").push_bind(data.clone());
                }
                if let Some(created) = changes.created {
                    query.push(", created = ").push_bind(created.naive_utc());
                }
            }
            Self::Redact(redaction) => {
                query.push("a.event");
                if redaction.ip {
                    query.push(", ip = NULL");
                }
                if redaction.all_data {
                    query.push(", data = '{}'::jsonb");
                } else if !redaction.fields.is_empty() {
                    query.push(
                        ", data = CASE WHEN jsonb_typeof(a.data) IN ('object', 'array') THEN ",
                    );
                    for _ in &redaction.fields {
                        query.push("jsonb_set(");
                    }
                    query.push("a.data");
                    for field in &redaction.fields {
                        let path: Vec<String> =
                            field.split('.').map(|part| part.trim().into()).collect();
                        query
                            .push(", ")
                            .push_bind(path)
                            .push(", ")
                            .push_bind(json!(REDACTED))
                            .push(", false)");
                    }
                    query.push(" ELSE a.data END");
                }
            }
        }
    }
}

async fn update(
    pool: &sqlx::PgPool,
    log: Log,
    target: &Target,
    update: Update<'_>,
    batch: Batch<'_>,
) -> Result<Outcome, sqlx::Error> {
    let permanent = matches!(&update, Update::Redact(redaction) if !redaction.keep_original);
    let table = log.table();
    let snapshot = log.snapshot_sql();

    let mut transaction = pool.begin().await?;
    let batch = open_batch(&mut transaction, batch).await?;

    let mut query = QueryBuilder::new(format!(
        "WITH target AS MATERIALIZED (
            SELECT a.activity_manager_uuid AS entry_uuid, {snapshot} AS before
            FROM {table} a WHERE TRUE"
    ));
    target.push(log, &mut query);
    query.push(format!(
        " FOR UPDATE OF a), changed AS (UPDATE {table} a SET "
    ));
    update.push_assignments(&mut query);
    query
        .push(format!(
            " FROM target t WHERE a.activity_manager_uuid = t.entry_uuid
            RETURNING t.entry_uuid, t.before, {snapshot} AS after)
            INSERT INTO activity_manager_changes (batch_uuid, log, entry_uuid, before, after) SELECT "
        ))
        .push_bind(batch)
        .push(", ")
        .push_bind(log.as_str())
        .push(", c.entry_uuid, c.before, c.after FROM changed c WHERE c.before <> c.after OR ")
        .push_bind(permanent);
    let affected = query
        .build()
        .execute(&mut *transaction)
        .await?
        .rows_affected();

    sync_pins(&mut transaction, batch, "after").await?;

    if permanent {
        // Originals also live in the history of earlier actions, not only in this one.
        sqlx::query(
            "UPDATE activity_manager_changes c
            SET before = NULL, after = NULL, purged = COALESCE(c.purged, now())
            FROM activity_manager_changes b
            WHERE b.batch_uuid = $1 AND c.log = b.log AND c.entry_uuid = b.entry_uuid",
        )
        .bind(batch)
        .execute(&mut *transaction)
        .await?;
    }

    close_batch(transaction, batch, affected).await?;

    Ok(Outcome {
        affected,
        skipped: 0,
    })
}

/// Keeps pinned copies in step with the entries a batch changed. `side` is `before` or `after`.
async fn sync_pins(
    transaction: &mut Transaction<'_, Postgres>,
    batch: uuid::Uuid,
    side: &'static str,
) -> Result<(), sqlx::Error> {
    let mut query = QueryBuilder::new(format!(
        "UPDATE activity_manager_pins p SET snapshot = c.{side}
        FROM activity_manager_changes c
        WHERE p.log = c.log AND p.entry_uuid = c.entry_uuid AND c.{side} IS NOT NULL
            AND c.batch_uuid = "
    ));
    query.push_bind(batch);
    if side == "before" {
        // now() is the same for the whole transaction, so this leaves out what an earlier undo of
        // the same batch put back: the entry may have changed again since.
        query.push(" AND c.undone = now()");
    }
    query.build().execute(&mut **transaction).await?;

    Ok(())
}

pub async fn edit(
    pool: &sqlx::PgPool,
    log: Log,
    target: &Target,
    changes: &Changes,
    actor: &Actor,
    reason: Option<&str>,
) -> Result<Outcome, sqlx::Error> {
    let batch = Batch {
        action: "edit",
        log: Some(log),
        actor,
        reason,
        details: json!({}),
    };

    update(pool, log, target, Update::Edit(changes), batch).await
}

pub async fn redact(
    pool: &sqlx::PgPool,
    log: Log,
    target: &Target,
    redaction: &Redaction,
    actor: &Actor,
    reason: Option<&str>,
) -> Result<Outcome, sqlx::Error> {
    let batch = Batch {
        action: "redact",
        log: Some(log),
        actor,
        reason,
        details: json!({
            "ip": redaction.ip,
            "all_data": redaction.all_data,
            "fields": redaction.fields,
            "permanent": !redaction.keep_original,
        }),
    };

    update(pool, log, target, Update::Redact(redaction), batch).await
}

/// Deletes entries, leaving pinned ones alone.
pub async fn delete(
    pool: &sqlx::PgPool,
    log: Log,
    target: &Target,
    actor: &Actor,
    reason: Option<&str>,
) -> Result<Outcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;

    let mut query = QueryBuilder::new(format!(
        "SELECT COUNT(*) FROM {} a WHERE {}",
        log.table(),
        log.pinned_sql()
    ));
    target.push(log, &mut query);
    let skipped: i64 = query
        .build_query_scalar()
        .fetch_one(&mut *transaction)
        .await?;

    let batch = open_batch(
        &mut transaction,
        Batch {
            action: "delete",
            log: Some(log),
            actor,
            reason,
            details: json!({}),
        },
    )
    .await?;
    let affected = remove(&mut transaction, batch, log, true, |query| {
        target.push(log, query);
    })
    .await?;
    close_batch(transaction, batch, affected).await?;

    Ok(Outcome {
        affected,
        skipped: skipped as u64,
    })
}

async fn remove(
    transaction: &mut Transaction<'_, Postgres>,
    batch: uuid::Uuid,
    log: Log,
    keep_restorable: bool,
    push_conditions: impl FnOnce(&mut QueryBuilder<Postgres>),
) -> Result<u64, sqlx::Error> {
    let table = log.table();
    let pinned = log.pinned_sql();

    if !keep_restorable {
        let mut query = QueryBuilder::new(format!("DELETE FROM {table} a WHERE NOT {pinned}"));
        push_conditions(&mut query);

        return Ok(query
            .build()
            .execute(&mut **transaction)
            .await?
            .rows_affected());
    }

    let mut query = QueryBuilder::new(format!(
        "WITH target AS MATERIALIZED (
            SELECT a.activity_manager_uuid AS entry_uuid, {} AS before
            FROM {table} a WHERE NOT {pinned}",
        log.snapshot_sql()
    ));
    push_conditions(&mut query);
    query
        .push(format!(
            " FOR UPDATE OF a), removed AS (
                DELETE FROM {table} a USING target t WHERE a.activity_manager_uuid = t.entry_uuid
                RETURNING t.entry_uuid, t.before
            ) INSERT INTO activity_manager_changes (batch_uuid, log, entry_uuid, before) SELECT "
        ))
        .push_bind(batch)
        .push(", ")
        .push_bind(log.as_str())
        .push(", r.entry_uuid, r.before FROM removed r");

    Ok(query
        .build()
        .execute(&mut **transaction)
        .await?
        .rows_affected())
}

/// Keeps a copy of entries, so they outlive the panel's own retention cleanup.
pub async fn pin(
    pool: &sqlx::PgPool,
    log: Log,
    uuids: &[uuid::Uuid],
    note: Option<&str>,
    actor: &Actor,
) -> Result<u64, sqlx::Error> {
    let mut query = QueryBuilder::new(
        "INSERT INTO activity_manager_pins (log, entry_uuid, snapshot, note, actor_uuid, actor_name) SELECT ",
    );
    query
        .push_bind(log.as_str())
        .push(format!(
            ", a.activity_manager_uuid, {}, ",
            log.snapshot_sql()
        ))
        .push_bind(note)
        .push(", ")
        .push_bind(actor.uuid)
        .push(", ")
        .push_bind(&actor.name)
        .push(format!(
            " FROM {} a WHERE a.activity_manager_uuid = ANY(",
            log.table()
        ))
        .push_bind(uuids)
        .push(") ON CONFLICT (log, entry_uuid) DO NOTHING");

    Ok(query.build().execute(pool).await?.rows_affected())
}

pub async fn unpin(
    pool: &sqlx::PgPool,
    log: Log,
    uuids: &[uuid::Uuid],
) -> Result<u64, sqlx::Error> {
    Ok(
        sqlx::query("DELETE FROM activity_manager_pins WHERE log = $1 AND entry_uuid = ANY($2)")
            .bind(log.as_str())
            .bind(uuids)
            .execute(pool)
            .await?
            .rows_affected(),
    )
}

/// The changes of one batch that can still be undone. Undoing anything but the latest change to an
/// entry would silently discard the later ones.
const UNDOABLE: &str = "c.batch_uuid = $1 AND c.undone IS NULL AND c.purged IS NULL
    AND NOT EXISTS (
        SELECT 1 FROM activity_manager_changes n
        WHERE n.log = c.log AND n.entry_uuid = c.entry_uuid AND n.id > c.id AND n.undone IS NULL
    )";

/// Puts back what a batch changed or deleted. Returns `None` if the batch cannot be undone at all.
pub async fn undo(
    pool: &sqlx::PgPool,
    batch: uuid::Uuid,
    actor: &Actor,
    reason: Option<&str>,
) -> Result<Option<Outcome>, sqlx::Error> {
    let mut transaction = pool.begin().await?;

    let Some(row) = sqlx::query("SELECT action, log FROM activity_manager_batches WHERE uuid = $1")
        .bind(batch)
        .fetch_optional(&mut *transaction)
        .await?
    else {
        return Ok(None);
    };
    let action: String = row.try_get("action")?;
    let log = row
        .try_get::<Option<String>, _>("log")?
        .and_then(|log| Log::parse(&log));
    let Some(log) = log else {
        return Ok(None);
    };
    let deleted = match action.as_str() {
        "delete" | "rule" => true,
        "edit" | "redact" => false,
        _ => return Ok(None),
    };

    let pending: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM activity_manager_changes WHERE batch_uuid = $1 AND undone IS NULL",
    )
    .bind(batch)
    .fetch_one(&mut *transaction)
    .await?;

    let restored = if deleted {
        restore_sql(log)
    } else {
        format!(
            "UPDATE {} a SET event = e.before->>'event', ip = (e.before->>'ip')::inet,
                data = e.before->'data',
                created = (e.before->>'created')::timestamptz AT TIME ZONE 'UTC'
            FROM eligible e WHERE a.activity_manager_uuid = e.entry_uuid
            RETURNING a.activity_manager_uuid AS entry_uuid",
            log.table()
        )
    };
    let affected = sqlx::query(sqlx::AssertSqlSafe(format!(
        "WITH eligible AS MATERIALIZED (
            SELECT c.entry_uuid, c.before FROM activity_manager_changes c WHERE {UNDOABLE} FOR UPDATE
        ), restored AS ({restored})
        UPDATE activity_manager_changes c SET undone = now() FROM restored r
        WHERE c.batch_uuid = $1 AND c.entry_uuid = r.entry_uuid"
    )))
    .bind(batch)
    .execute(&mut *transaction)
    .await?
    .rows_affected();

    if !deleted {
        sync_pins(&mut transaction, batch, "before").await?;
    }

    let undo_batch = open_batch(
        &mut transaction,
        Batch {
            action: "undo",
            log: Some(log),
            actor,
            reason,
            details: json!({ "batch": batch, "action": action }),
        },
    )
    .await?;
    close_batch(transaction, undo_batch, affected).await?;

    Ok(Some(Outcome {
        affected,
        skipped: (pending as u64).saturating_sub(affected),
    }))
}

/// Inserts deleted entries again. References to rows that no longer exist become empty, and entries
/// whose server, team or account is gone are left out because the panel would reject them.
fn restore_sql(log: Log) -> String {
    let mut columns = String::new();
    let mut values = String::new();
    let mut required = String::new();
    for reference in log.references() {
        let id = format!("(e.before->'{}'->>'uuid')::uuid", reference.key);
        let table = reference.table;

        columns.push_str(&format!(", {}", reference.column));
        values.push_str(&format!(
            ", (SELECT r.uuid FROM {table} r WHERE r.uuid = {id})"
        ));
        if reference.required {
            required.push_str(&format!(
                " AND EXISTS (SELECT 1 FROM {table} r WHERE r.uuid = {id})"
            ));
        }
    }

    format!(
        "INSERT INTO {} (activity_manager_uuid, event, ip, data, created{columns})
        SELECT e.entry_uuid, e.before->>'event', (e.before->>'ip')::inet, e.before->'data',
            (e.before->>'created')::timestamptz AT TIME ZONE 'UTC'{values}
        FROM eligible e WHERE TRUE{required}
        ON CONFLICT (activity_manager_uuid) DO NOTHING
        RETURNING activity_manager_uuid AS entry_uuid",
        log.table()
    )
}

pub enum Purge {
    Batch(uuid::Uuid),
    OlderThanDays(i32),
}

/// Erases the stored originals of past actions for good. What was done, by whom and when stays.
pub async fn purge(
    pool: &sqlx::PgPool,
    purge: &Purge,
    actor: &Actor,
    reason: Option<&str>,
) -> Result<Outcome, sqlx::Error> {
    let mut transaction = pool.begin().await?;

    let (condition, details) = match purge {
        Purge::Batch(batch) => ("b.batch_uuid = $1", json!({ "batch": batch })),
        Purge::OlderThanDays(days) => (
            "b.batch_uuid IN (
                SELECT uuid FROM activity_manager_batches WHERE created < now() - make_interval(days => $1)
            )",
            json!({ "older_than_days": days }),
        ),
    };
    let batch = open_batch(
        &mut transaction,
        Batch {
            action: "purge",
            log: None,
            actor,
            reason,
            details,
        },
    )
    .await?;

    // Earlier actions on the same entry hold copies of the same content, so they go with it.
    let query = sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE activity_manager_changes c SET before = NULL, after = NULL, purged = now()
        WHERE c.purged IS NULL AND EXISTS (
            SELECT 1 FROM activity_manager_changes b
            WHERE {condition} AND b.log = c.log AND b.entry_uuid = c.entry_uuid AND b.id >= c.id
        )"
    )));
    let query = match purge {
        Purge::Batch(batch) => query.bind(batch),
        Purge::OlderThanDays(days) => query.bind(days),
    };
    let affected = query.execute(&mut *transaction).await?.rows_affected();
    close_batch(transaction, batch, affected).await?;

    Ok(Outcome {
        affected,
        skipped: 0,
    })
}

#[derive(Clone, Debug, Deserialize)]
pub struct RuleOptions {
    pub name: String,
    pub enabled: bool,
    pub log: Log,
    pub event_pattern: String,
    pub older_than_days: i32,
    pub keep_restorable: bool,
}

impl RuleOptions {
    pub fn validate(&self) -> Result<(), &'static str> {
        let valid = |value: &str, max: usize| {
            !value.trim().is_empty() && value.chars().count() <= max && !value.contains('\0')
        };
        if !valid(&self.name, 100) {
            return Err("The name must contain 1 to 100 characters.");
        }
        if !valid(&self.event_pattern, 255) {
            return Err("The event must contain 1 to 255 characters. Use * for every event.");
        }
        if !(1..=36_500).contains(&self.older_than_days) {
            return Err("The age must be between 1 and 36,500 days.");
        }

        Ok(())
    }

    fn push(&self, query: &mut QueryBuilder<Postgres>) {
        push_event(self.event_pattern.trim(), query);
        query
            .push(" AND a.created < (now() AT TIME ZONE 'UTC') - make_interval(days => ")
            .push_bind(self.older_than_days)
            .push(")");
    }

    /// How many entries the rule would delete right now.
    pub async fn count(&self, pool: &sqlx::PgPool) -> Result<i64, sqlx::Error> {
        let mut query = QueryBuilder::new(format!(
            "SELECT COUNT(*) FROM {} a WHERE NOT {}",
            self.log.table(),
            self.log.pinned_sql()
        ));
        self.push(&mut query);

        query.build_query_scalar().fetch_one(pool).await
    }
}

/// Deletes what a rule matches. Returns `None` if the rule does not exist.
pub async fn run_rule(
    pool: &sqlx::PgPool,
    uuid: uuid::Uuid,
    actor: &Actor,
) -> Result<Option<u64>, sqlx::Error> {
    let mut transaction = pool.begin().await?;

    // Locking the rule keeps a manual run and the schedule from overlapping.
    let Some(row) = sqlx::query("SELECT * FROM activity_manager_rules WHERE uuid = $1 FOR UPDATE")
        .bind(uuid)
        .fetch_optional(&mut *transaction)
        .await?
    else {
        return Ok(None);
    };
    let log: String = row.try_get("log")?;
    let rule = RuleOptions {
        name: row.try_get("name")?,
        enabled: row.try_get("enabled")?,
        log: Log::parse(&log)
            .ok_or_else(|| sqlx::Error::Decode(format!("unknown activity log {log}").into()))?,
        event_pattern: row.try_get("event_pattern")?,
        older_than_days: row.try_get("older_than_days")?,
        keep_restorable: row.try_get("keep_restorable")?,
    };

    let batch = open_batch(
        &mut transaction,
        Batch {
            action: "rule",
            log: Some(rule.log),
            actor,
            reason: None,
            details: json!({
                "rule": uuid,
                "name": rule.name,
                "event_pattern": rule.event_pattern,
                "older_than_days": rule.older_than_days,
                "restorable": rule.keep_restorable,
            }),
        },
    )
    .await?;
    let affected = remove(
        &mut transaction,
        batch,
        rule.log,
        rule.keep_restorable,
        |query| rule.push(query),
    )
    .await?;

    sqlx::query(
        "UPDATE activity_manager_rules SET last_run = now(), last_deleted = $2 WHERE uuid = $1",
    )
    .bind(uuid)
    .bind(affected as i64)
    .execute(&mut *transaction)
    .await?;
    if affected == 0 {
        // Still commit, so the rule shows that it ran.
        sqlx::query("DELETE FROM activity_manager_batches WHERE uuid = $1")
            .bind(batch)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
    } else {
        close_batch(transaction, batch, affected).await?;
    }

    Ok(Some(affected))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selected(count: usize) -> Target {
        Target::Selected {
            uuids: vec![uuid::Uuid::nil(); count],
        }
    }

    #[test]
    fn a_missing_ip_and_a_null_ip_mean_different_things() {
        let changes: Changes = serde_json::from_str(r#"{"event": "a"}"#).unwrap();
        assert_eq!(changes.ip, None);
        let changes: Changes = serde_json::from_str(r#"{"ip": null}"#).unwrap();
        assert_eq!(changes.ip, Some(None));
    }

    #[test]
    fn data_and_time_are_limited_to_single_entries() {
        let changes = Changes {
            data: Some(json!({})),
            ..Default::default()
        };
        assert!(changes.validate(&selected(1)).is_ok());
        assert!(changes.validate(&selected(2)).is_err());
    }

    #[test]
    fn edits_and_redactions_must_change_something() {
        assert!(Changes::default().validate(&selected(1)).is_err());
        assert!(Redaction::default().validate().is_err());
    }

    #[test]
    fn redaction_rejects_empty_path_segments() {
        let redaction = |field: &str| Redaction {
            fields: vec![field.into()],
            ..Default::default()
        };
        assert!(redaction("server.name").validate().is_ok());
        assert!(redaction("server..name").validate().is_err());
        assert!(redaction("").validate().is_err());
    }
}
