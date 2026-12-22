//! Streams a log as a file, so its size is not limited by memory.

use crate::logs::{Filter, Log};
use axum::body::{Body, Bytes};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use shared::{
    State,
    response::{ApiResponse, ApiResponseResult},
};
use sqlx::{QueryBuilder, Row};
use tokio::sync::mpsc;

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Csv,
    Json,
}

const CSV_HEADER: &str = "uuid,created,event,ip,user,impersonator,api_key,admin_api_key,schedule,\
                          server_or_team,server_or_team_uuid,data\r\n";
const CHUNK_BYTES: usize = 64 * 1024;

type Chunk = Result<Bytes, std::io::Error>;

pub fn export(state: &State, log: Log, filter: Filter, format: Format) -> ApiResponseResult {
    let pool = state.database.read().clone();
    let (sender, receiver) = mpsc::channel::<Chunk>(4);

    tokio::spawn(async move {
        if let Err(error) = write(&pool, log, &filter, format, &sender).await {
            tracing::error!("failed to export activity log: {error:#}");
            // Aborts the download, so a partial file is not mistaken for a complete one.
            let _ = sender
                .send(Err(std::io::Error::other("the export failed")))
                .await;
        }
    });

    let stream = futures_util::stream::unfold(receiver, |mut receiver| async move {
        receiver.recv().await.map(|chunk| (chunk, receiver))
    });
    let (content_type, extension) = match format {
        Format::Csv => ("text/csv; charset=utf-8", "csv"),
        Format::Json => ("application/json", "json"),
    };

    ApiResponse::new(Body::from_stream(stream))
        .with_header("Content-Type", content_type)
        .with_header("X-Content-Type-Options", "nosniff")
        .with_header("Cache-Control", "no-store")
        .with_header(
            "Content-Disposition",
            format!(
                "attachment; filename=\"{}-activity-{}.{extension}\"",
                log.as_str(),
                chrono::Utc::now().format("%Y%m%d-%H%M%S")
            ),
        )
        .ok()
}

async fn write(
    pool: &sqlx::PgPool,
    log: Log,
    filter: &Filter,
    format: Format,
    sender: &mpsc::Sender<Chunk>,
) -> Result<(), anyhow::Error> {
    let mut query = QueryBuilder::new(format!(
        "SELECT {} AS entry FROM {} a WHERE TRUE",
        log.snapshot_sql(),
        log.table()
    ));
    filter.push(log, &mut query);
    query.push(" ORDER BY a.created DESC, a.activity_manager_uuid DESC");
    let mut rows = query.build().fetch(pool);

    let mut buffer = String::from(match format {
        Format::Csv => CSV_HEADER,
        Format::Json => "[",
    });
    let mut first = true;
    while let Some(row) = rows.next().await {
        let entry: Value = row?.try_get("entry")?;
        match format {
            Format::Csv => buffer.push_str(&csv_row(&entry)),
            Format::Json => {
                buffer.push_str(if first { "\n" } else { ",\n" });
                buffer.push_str(&entry.to_string());
            }
        }
        first = false;

        if buffer.len() >= CHUNK_BYTES
            && sender
                .send(Ok(std::mem::take(&mut buffer).into()))
                .await
                .is_err()
        {
            // The download was cancelled.
            return Ok(());
        }
    }
    if matches!(format, Format::Json) {
        buffer.push_str("\n]\n");
    }
    let _ = sender.send(Ok(buffer.into())).await;

    Ok(())
}

fn csv_row(entry: &Value) -> String {
    let text = |key: &str| entry[key].as_str().unwrap_or_default();
    let name = |key: &str| {
        let reference = &entry[key];
        reference["name"]
            .as_str()
            .or_else(|| reference["uuid"].as_str())
            .unwrap_or_default()
    };
    let data = entry["data"].to_string();

    let mut row = [
        text("uuid"),
        text("created"),
        text("event"),
        text("ip"),
        name("user"),
        name("impersonator"),
        name("api_key"),
        name("admin_api_key"),
        name("schedule"),
        name("subject"),
        entry["subject"]["uuid"].as_str().unwrap_or_default(),
        &data,
    ]
    .map(csv_field)
    .join(",");
    row.push_str("\r\n");

    row
}

/// Quotes a field and stops spreadsheets from running it as a formula. Names in the log are chosen
/// by users.
fn csv_field(value: &str) -> String {
    let guard = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        "'"
    } else {
        ""
    };

    format!("\"{guard}{}\"", value.replace('"', "\"\""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn csv_fields_are_quoted_and_formulas_are_disarmed() {
        assert_eq!(csv_field(r#"say "hi""#), r#""say ""hi""""#);
        assert_eq!(csv_field("=1+1"), "\"'=1+1\"");
    }

    #[test]
    fn csv_rows_match_the_header_and_fall_back_to_uuids() {
        let row = csv_row(&json!({
            "uuid": "u", "created": "c", "event": "e", "ip": null, "data": {},
            "user": { "uuid": "gone", "name": null },
        }));
        assert_eq!(
            row.matches("\",\"").count() + 1,
            CSV_HEADER.split(',').count()
        );
        assert!(row.contains("\"gone\""));
    }
}
