//! Describes the panel's four activity tables and builds the SQL shared by every operation.
//!
//! Every query aliases the activity table as `a`.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{Postgres, QueryBuilder, types::ipnetwork::IpNetwork};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Log {
    Admin,
    Server,
    #[cfg(panel_1_3)]
    Team,
    User,
}

/// A foreign key of an activity table.
pub struct Reference {
    /// The key this reference has in a snapshot.
    pub key: &'static str,
    pub column: &'static str,
    pub table: &'static str,
    pub name_column: &'static str,
    /// The column is `NOT NULL`, so an entry cannot be restored once the referenced row is gone.
    pub required: bool,
}

const fn reference(
    key: &'static str,
    column: &'static str,
    table: &'static str,
    name_column: &'static str,
    required: bool,
) -> Reference {
    Reference {
        key,
        column,
        table,
        name_column,
        required,
    }
}

const USER: Reference = reference("user", "user_uuid", "users", "username", false);
const IMPERSONATOR: Reference = reference(
    "impersonator",
    "impersonator_uuid",
    "users",
    "username",
    false,
);
const API_KEY: Reference = reference("api_key", "api_key_uuid", "user_api_keys", "name", false);

const ADMIN_REFERENCES: &[Reference] = &[
    USER,
    IMPERSONATOR,
    API_KEY,
    #[cfg(panel_1_3)]
    reference(
        "admin_api_key",
        "admin_api_key_uuid",
        "admin_api_keys",
        "name",
        false,
    ),
];
const SERVER_REFERENCES: &[Reference] = &[
    USER,
    IMPERSONATOR,
    API_KEY,
    reference(
        "schedule",
        "schedule_uuid",
        "server_schedules",
        "name",
        false,
    ),
    reference("subject", "server_uuid", "servers", "name", true),
];
#[cfg(panel_1_3)]
const TEAM_REFERENCES: &[Reference] = &[
    USER,
    IMPERSONATOR,
    API_KEY,
    reference("subject", "team_uuid", "teams", "name", true),
];
const USER_REFERENCES: &[Reference] = &[
    reference("user", "user_uuid", "users", "username", true),
    IMPERSONATOR,
    API_KEY,
];

impl Log {
    /// Every log of the panel this is built into. Teams arrived in 1.3.0.
    pub const ALL: &[Self] = &[
        Self::Admin,
        Self::Server,
        #[cfg(panel_1_3)]
        Self::Team,
        Self::User,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::Server => "server",
            #[cfg(panel_1_3)]
            Self::Team => "team",
            Self::User => "user",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|log| log.as_str() == value)
    }

    pub const fn table(self) -> &'static str {
        match self {
            Self::Admin => "admin_activities",
            Self::Server => "server_activities",
            #[cfg(panel_1_3)]
            Self::Team => "team_activities",
            Self::User => "user_activities",
        }
    }

    pub const fn references(self) -> &'static [Reference] {
        match self {
            Self::Admin => ADMIN_REFERENCES,
            Self::Server => SERVER_REFERENCES,
            #[cfg(panel_1_3)]
            Self::Team => TEAM_REFERENCES,
            Self::User => USER_REFERENCES,
        }
    }

    /// A `jsonb` expression holding everything about the entry `a`, including the current names of
    /// what it refers to, so a copy stays readable after those are deleted.
    pub fn snapshot_sql(self) -> String {
        let mut sql = String::from(
            "jsonb_build_object('uuid', a.activity_manager_uuid, 'event', a.event, 'ip', a.ip, \
             'data', a.data, 'created', a.created AT TIME ZONE 'UTC'",
        );
        for Reference {
            key,
            column,
            table,
            name_column,
            ..
        } in self.references()
        {
            sql.push_str(&format!(
                ", '{key}', CASE WHEN a.{column} IS NOT NULL THEN jsonb_build_object('uuid', \
                 a.{column}, 'name', (SELECT r.{name_column} FROM {table} r WHERE r.uuid = \
                 a.{column})) END"
            ));
        }
        sql.push(')');

        sql
    }

    /// A condition that is true when the entry `a` is pinned.
    pub fn pinned_sql(self) -> String {
        format!(
            "EXISTS (SELECT 1 FROM activity_manager_pins p WHERE p.log = '{}' AND p.entry_uuid = \
             a.activity_manager_uuid)",
            self.as_str()
        )
    }
}

/// Narrows a log. Text filters match the whole value, ignoring case, and accept `*` wildcards.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Filter {
    /// Matches anywhere in the event or the data.
    pub search: Option<String>,
    pub event: Option<String>,
    /// The name or UUID of the user (or admin API key) that acted.
    pub actor: Option<String>,
    /// The name or UUID of the server or team the entry belongs to.
    pub subject: Option<String>,
    /// An address, or a network such as `10.0.0.0/8`.
    pub ip: Option<String>,
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
}

const MAX_FILTER_CHARS: usize = 255;

fn trimmed(value: &Option<String>) -> Option<&str> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

impl Filter {
    pub fn validate(&self) -> Result<(), &'static str> {
        for value in [
            &self.search,
            &self.event,
            &self.actor,
            &self.subject,
            &self.ip,
        ] {
            if trimmed(value).is_some_and(|value| {
                value.chars().count() > MAX_FILTER_CHARS || value.contains('\0')
            }) {
                return Err("Filters must be valid text of at most 255 characters.");
            }
        }
        if let Some(ip) = trimmed(&self.ip)
            && ip.parse::<IpNetwork>().is_err()
        {
            return Err("The IP filter must be an address or a network such as 10.0.0.0/8.");
        }

        Ok(())
    }

    /// Appends the conditions, each starting with ` AND `.
    pub fn push(&self, log: Log, query: &mut QueryBuilder<Postgres>) {
        if let Some(search) = trimmed(&self.search) {
            let pattern = format!("%{}%", escape_like(search));
            query
                .push(" AND (a.event ILIKE ")
                .push_bind(pattern.clone())
                .push(" OR a.data::text ILIKE ")
                .push_bind(pattern)
                .push(")");
        }
        if let Some(event) = trimmed(&self.event) {
            push_event(event, query);
        }
        if let Some(actor) = trimmed(&self.actor) {
            query.push(" AND (FALSE");
            for reference in log
                .references()
                .iter()
                .filter(|reference| matches!(reference.key, "user" | "admin_api_key"))
            {
                push_reference(reference, actor, query);
            }
            query.push(")");
        }
        if let Some(subject) = trimmed(&self.subject) {
            query.push(" AND (FALSE");
            for reference in log
                .references()
                .iter()
                .filter(|reference| reference.key == "subject")
            {
                push_reference(reference, subject, query);
            }
            query.push(")");
        }
        if let Some(ip) = trimmed(&self.ip).and_then(|ip| ip.parse::<IpNetwork>().ok()) {
            query.push(" AND a.ip <<= ").push_bind(ip);
        }
        if let Some(from) = self.from {
            query.push(" AND a.created >= ").push_bind(from.naive_utc());
        }
        if let Some(to) = self.to {
            query.push(" AND a.created <= ").push_bind(to.naive_utc());
        }
    }
}

pub fn push_event(pattern: &str, query: &mut QueryBuilder<Postgres>) {
    query
        .push(" AND a.event ILIKE ")
        .push_bind(wildcard_to_like(pattern));
}

fn push_reference(reference: &Reference, value: &str, query: &mut QueryBuilder<Postgres>) {
    let Reference {
        column,
        table,
        name_column,
        ..
    } = reference;

    if let Ok(uuid) = value.parse::<uuid::Uuid>() {
        query.push(format!(" OR a.{column} = ")).push_bind(uuid);
    }
    query
        .push(format!(
            " OR EXISTS (SELECT 1 FROM {table} r WHERE r.uuid = a.{column} AND r.{name_column} ILIKE "
        ))
        .push_bind(wildcard_to_like(value))
        .push(")");
}

fn escape_like(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn wildcard_to_like(value: &str) -> String {
    escape_like(value).replace('*', "%")
}

/// The entries an action applies to.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Target {
    Selected {
        uuids: Vec<uuid::Uuid>,
    },
    /// Everything matching a filter that already existed at `as_of`, the moment the superuser was
    /// shown the count. Entries logged since then are left alone.
    Matching {
        filter: Filter,
        as_of: DateTime<Utc>,
    },
}

impl Target {
    pub fn validate(&self) -> Result<(), &'static str> {
        match self {
            Self::Selected { uuids } if uuids.is_empty() => Err("Select at least one entry."),
            Self::Selected { uuids } if uuids.len() > 1_000 => {
                Err("At most 1,000 entries can be selected at once.")
            }
            Self::Selected { .. } => Ok(()),
            Self::Matching { filter, .. } => filter.validate(),
        }
    }

    pub fn is_single(&self) -> bool {
        matches!(self, Self::Selected { uuids } if uuids.len() == 1)
    }

    /// Appends the conditions, each starting with ` AND `.
    pub fn push(&self, log: Log, query: &mut QueryBuilder<Postgres>) {
        match self {
            Self::Selected { uuids } => {
                query
                    .push(" AND a.activity_manager_uuid = ANY(")
                    .push_bind(uuids.clone())
                    .push(")");
            }
            Self::Matching { filter, as_of } => {
                filter.push(log, query);
                query
                    .push(" AND a.created <= ")
                    .push_bind(as_of.naive_utc());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sql(filter: &Filter, log: Log) -> String {
        let mut query = QueryBuilder::new("");
        filter.push(log, &mut query);
        query.sql().as_str().to_string()
    }

    #[test]
    fn wildcards_become_like_patterns_and_the_rest_is_literal() {
        assert_eq!(wildcard_to_like("server:file.*"), "server:file.%");
        assert_eq!(wildcard_to_like("100%_a\\b"), "100\\%\\_a\\\\b");
    }

    #[test]
    fn an_empty_filter_adds_no_conditions() {
        let filter = Filter {
            event: Some("  ".into()),
            ..Default::default()
        };
        assert_eq!(sql(&filter, Log::Server), "");
    }

    #[test]
    fn a_subject_filter_matches_nothing_in_logs_without_a_subject() {
        let filter = Filter {
            subject: Some("lobby".into()),
            ..Default::default()
        };
        assert_eq!(sql(&filter, Log::Admin), " AND (FALSE)");
        assert!(sql(&filter, Log::Server).contains("FROM servers r"));
    }

    #[test]
    fn ip_filters_accept_addresses_and_networks_only() {
        let filter = |ip: &str| Filter {
            ip: Some(ip.into()),
            ..Default::default()
        };
        assert!(filter("10.0.0.0/8").validate().is_ok());
        assert!(filter("2001:db8::1").validate().is_ok());
        assert!(filter("10.0.0").validate().is_err());
    }

    #[test]
    fn unknown_filter_keys_are_rejected() {
        // A misspelled key would otherwise widen a bulk deletion to the whole log.
        assert!(serde_json::from_str::<Filter>(r#"{"evnt": "server:file.*"}"#).is_err());
    }
}
