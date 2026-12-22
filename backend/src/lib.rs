use shared::{
    State,
    extensions::{Extension, ExtensionRouteBuilder, background_tasks::BackgroundTaskBuilder},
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
            }
            Ok(_) => {}
            Err(error) => tracing::error!("activity cleanup rule `{name}` failed: {error:#}"),
        }
    }

    Ok(())
}
