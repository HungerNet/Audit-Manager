use shared::{
    State,
    extensions::{Extension, ExtensionRouteBuilder, background_tasks::BackgroundTaskBuilder},
    models::{
        CreatableModel,
        admin_activity::{AdminActivity, CreateAdminActivityOptions},
    },
};
use std::str::FromStr;

mod export;
mod logs;
mod routes;
mod store;

const PACKAGE_NAME: &str = "dev.hungernet.activitymanager";
/// Hourly, away from the panel's own cleanup on the hour and half hour.
const RULE_SCHEDULE: &str = "0 17 * * * *";

#[derive(Default)]
pub struct ExtensionStruct;

#[async_trait::async_trait]
impl Extension for ExtensionStruct {
    async fn initialize(&mut self, state: State) {
        // The panel reports a panic here as a failed extension and starts without it.
        add_missing_ids(state.database.write())
            .await
            .expect("the team activity log can be prepared");
    }

    async fn initialize_router(
        &mut self,
        _state: State,
        builder: ExtensionRouteBuilder,
    ) -> ExtensionRouteBuilder {
        builder.add_admin_api_router(routes::router)
    }

    async fn initialize_background_tasks(
        &mut self,
        _state: State,
        builder: BackgroundTaskBuilder,
    ) -> BackgroundTaskBuilder {
        builder
            .add_cron_task(
                "activity_manager_rules",
                croner::Cron::from_str(RULE_SCHEDULE).expect("the rule schedule is valid"),
                run_rules,
            )
            .await;

        builder
    }
}

/// Panels before 1.3.0 have no team log. After an upgrade it exists, but the migration that would
/// have given its entries an ID has already run, so that part is caught up on here.
async fn add_missing_ids(pool: &sqlx::PgPool) -> Result<(), sqlx::Error> {
    let missing: bool = sqlx::query_scalar(
        "SELECT to_regclass('team_activities') IS NOT NULL AND NOT EXISTS (
            SELECT 1 FROM pg_attribute
            WHERE attrelid = to_regclass('team_activities')
                AND attname = 'activity_manager_uuid' AND NOT attisdropped
        )",
    )
    .fetch_one(pool)
    .await?;
    if missing {
        sqlx::query(
            "ALTER TABLE team_activities ADD COLUMN IF NOT EXISTS activity_manager_uuid uuid
            DEFAULT gen_random_uuid() NOT NULL
            CONSTRAINT team_activities_activity_manager_uuid_idx UNIQUE",
        )
        .execute(pool)
        .await?;
        tracing::info!("prepared the team activity log for the activity manager");
    }

    Ok(())
}

async fn run_rules(state: State) -> Result<(), anyhow::Error> {
    let pool = state.database.write();
    let rules: Vec<(uuid::Uuid, String)> = sqlx::query_as(
        "SELECT uuid, name FROM activity_manager_rules WHERE enabled ORDER BY created",
    )
    .fetch_all(pool)
    .await?;

    let actor = store::Actor {
        uuid: None,
        name: "Auto-cleanup".into(),
    };
    for (uuid, name) in rules {
        // One failing rule must not keep the others from running.
        match store::run_rule(pool, uuid, &actor).await {
            Ok(Some(deleted)) if deleted > 0 => {
                tracing::info!("activity cleanup rule `{name}` deleted {deleted} entries");
                log_run(&state, uuid, deleted).await;
            }
            Ok(_) => {}
            Err(error) => tracing::error!("activity cleanup rule `{name}` failed: {error:#}"),
        }
    }

    Ok(())
}

/// Writes the same entry to the panel's admin log as a manual run, but without a person.
async fn log_run(state: &State, rule: uuid::Uuid, deleted: u64) {
    let options = CreateAdminActivityOptions {
        user_uuid: None,
        impersonator_uuid: None,
        api_key_uuid: None,
        #[cfg(panel_1_3)]
        admin_api_key_uuid: None,
        event: "activity-manager:rule.run".into(),
        ip: None,
        data: serde_json::json!({ "rule": rule, "count": deleted }),
        created: None,
    };
    if let Err(error) = AdminActivity::create(state, options).await {
        tracing::warn!("an automatic cleanup was not written to the admin log: {error:#?}");
    }
}
