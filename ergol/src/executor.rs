use std::future::Future;

use crate::{Error, Value};

/// The SQL dialect of a backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dialect {
    /// Postgres.
    Postgres,
    /// SQLite.
    Sqlite,
}

impl Dialect {
    /// The placeholder of the parameter number `n`, counted from 1.
    pub(crate) fn param(self, n: usize) -> String {
        match self {
            Dialect::Postgres => format!("${n}"),
            Dialect::Sqlite => format!("?{n}"),
        }
    }
}

/// Anything that can run queries: a connection, a transaction, or a pooled connection, of any
/// backend.
///
/// The queries ergol builds go through it; it can also run yours, with the placeholders of its
/// [`dialect`](Executor::dialect) (`$1` for Postgres, `?1` for SQLite).
pub trait Executor: Sync {
    /// The dialect of the backend.
    fn dialect(&self) -> Dialect;

    /// Runs a query and returns its rows.
    fn query(
        &self,
        sql: &str,
        params: Vec<Value>,
    ) -> impl Future<Output = Result<Vec<Vec<Value>>, Error>> + Send;

    /// Runs a statement and returns how many rows it changed.
    fn execute(
        &self,
        sql: &str,
        params: Vec<Value>,
    ) -> impl Future<Output = Result<u64, Error>> + Send;

    /// Runs statements separated by semicolons, without parameters.
    fn batch_execute(&self, sql: &str) -> impl Future<Output = Result<(), Error>> + Send;
}
