//! Server picker icons of the Data tab (`DataSourceKind`, `ServerStatusDot`).

use std::fmt;

use molecp_core::models::{DatabaseEngine, ServerEntry};

/// What a Data tab entry is: a database (engine from the forward – the same that picks the client, so it is what the
/// app relies on anyway) or, prepared for later, an MCP server as data source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DataSourceKind {
    Mysql,
    Postgresql,
    Clickhouse,
    Sqlite,
    Mongodb,
    Redis,
    Elasticsearch,
    Sql,
    Mcp,
}

impl DataSourceKind {
    pub fn from_engine(engine: Option<DatabaseEngine>) -> Self {
        match engine {
            Some(DatabaseEngine::Mysql | DatabaseEngine::Mariadb) => Self::Mysql,
            Some(DatabaseEngine::Postgresql) => Self::Postgresql,
            Some(DatabaseEngine::Clickhouse) => Self::Clickhouse,
            Some(DatabaseEngine::Sqlite) => Self::Sqlite,
            Some(DatabaseEngine::Mongodb) => Self::Mongodb,
            Some(DatabaseEngine::Redis) => Self::Redis,
            Some(DatabaseEngine::Elasticsearch) => Self::Elasticsearch,
            None => Self::Sql,
        }
    }

    pub fn from_server(server: &ServerEntry) -> Self {
        Self::from_engine(
            server
                .forwards
                .iter()
                .find_map(molecp_core::models::ForwardEntry::engine),
        )
    }

    /// Short text of the badge
    pub fn badge(self) -> &'static str {
        match self {
            Self::Mysql => "MY",
            Self::Postgresql => "PG",
            Self::Clickhouse => "CH",
            Self::Sqlite => "SQ",
            Self::Mongodb => "MG",
            Self::Redis => "RD",
            Self::Elasticsearch => "ES",
            Self::Sql => "SQL",
            Self::Mcp => "MCP",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Mysql => "MySQL",
            Self::Postgresql => "PostgreSQL",
            Self::Clickhouse => "ClickHouse",
            Self::Sqlite => "SQLite",
            Self::Mongodb => "MongoDB",
            Self::Redis => "Redis",
            Self::Elasticsearch => "Elasticsearch",
            Self::Sql => "SQL database",
            Self::Mcp => "MCP server",
        }
    }
}

impl fmt::Display for DataSourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.badge())
    }
}

/// Tunnel state as the engine reports it (detail texts left out).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TunnelState {
    Connected,
    Connecting,
    Failed,
    Disconnected,
}

/// Tunnel state as shown in the picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServerStatusDot {
    Connected,
    Connecting,
    Failed,
    Off,
}

impl From<TunnelState> for ServerStatusDot {
    fn from(status: TunnelState) -> Self {
        match status {
            TunnelState::Connected => Self::Connected,
            TunnelState::Connecting => Self::Connecting,
            TunnelState::Failed => Self::Failed,
            TunnelState::Disconnected => Self::Off,
        }
    }
}

impl ServerStatusDot {
    pub fn title(self) -> &'static str {
        match self {
            Self::Connected => "connected",
            Self::Connecting => "connecting",
            Self::Failed => "failed",
            Self::Off => "not connected",
        }
    }
}

impl fmt::Display for ServerStatusDot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.title())
    }
}
