use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::storage::{begin_read, commit, map_sql_error};
use crate::{CoreError, ErrorCode, ForgeStore, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum RefreshStatus {
    Invalidated,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RefreshEvent {
    pub status: RefreshStatus,
    pub code: Option<ErrorCode>,
    pub message: Option<String>,
}

impl RefreshEvent {
    pub fn invalidated() -> Self {
        Self {
            status: RefreshStatus::Invalidated,
            code: None,
            message: None,
        }
    }

    pub fn failed(error: &CoreError) -> Self {
        Self {
            status: RefreshStatus::Failed,
            code: Some(error.code),
            message: Some(error.message.clone()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeState {
    FreshConnection,
    Unchanged,
    Changed,
}

pub struct DataVersionMonitor {
    store: ForgeStore,
    baseline: Option<(Connection, i64)>,
}

impl DataVersionMonitor {
    pub fn new(store: ForgeStore) -> Self {
        Self { store, baseline: None }
    }

    pub fn reconnect(&mut self) {
        self.baseline = None;
    }

    pub fn poll(&mut self) -> Result<ChangeState> {
        let (mut connection, previous) = match self.baseline.take() {
            Some((connection, version)) => (connection, Some(version)),
            None => (self.store.open_checked_connection()?, None),
        };
        let transaction = begin_read(&mut connection)?;
        let version = read_data_version(&transaction)?;
        commit(transaction)?;
        self.baseline = Some((connection, version));
        Ok(match previous {
            None => ChangeState::FreshConnection,
            Some(previous) if previous == version => ChangeState::Unchanged,
            Some(_) => ChangeState::Changed,
        })
    }
}

fn read_data_version(connection: &Connection) -> Result<i64> {
    connection
        .query_row("PRAGMA data_version", [], |row| row.get(0))
        .map_err(map_sql_error)
}
