//! A connection to any backend, chosen by the URL: the code is the same whatever the database.

use crate::{Dialect, Error, Executor, Value};

/// A connection to a Postgres or SQLite database, opened by [`connect`].
pub enum Connection {
    /// A Postgres connection.
    #[cfg(feature = "postgres")]
    Postgres(tokio_postgres::Client),
    /// An SQLite connection.
    #[cfg(feature = "sqlite")]
    Sqlite(crate::sqlite::Connection),
}

/// A transaction, or a savepoint in a transaction, on a [`Connection`].
///
/// It is rolled back when dropped, unless it was committed.
pub enum Transaction<'a> {
    /// A Postgres transaction.
    #[cfg(feature = "postgres")]
    Postgres(tokio_postgres::Transaction<'a>),
    /// An SQLite transaction.
    #[cfg(feature = "sqlite")]
    Sqlite(crate::sqlite::Transaction<'a>),
}

/// Connects to the database of `url`:
///
/// - `sqlite:<path>` or `sqlite://<path>` opens (or creates) an SQLite file, `sqlite::memory:` a
///   new database in memory;
/// - anything else is a Postgres URL (`postgres://...`, or `host=... user=...`), connected to
///   without TLS on the current tokio runtime.
///
/// Only the backends whose feature is enabled are available.
pub async fn connect(url: &str) -> Result<Connection, Error> {
    if let Some(path) = url.strip_prefix("sqlite:") {
        #[cfg(feature = "sqlite")]
        return Ok(Connection::Sqlite(match path {
            ":memory:" => crate::sqlite::Connection::open_in_memory().await?,
            path => {
                crate::sqlite::Connection::open(path.strip_prefix("//").unwrap_or(path)).await?
            }
        }));
        #[cfg(not(feature = "sqlite"))]
        return Err(Error::Connection(format!(
            "cannot open {path}: the sqlite feature of ergol is disabled"
        )));
    }
    #[cfg(feature = "postgres")]
    return Ok(Connection::Postgres(crate::postgres::connect(url).await?));
    #[cfg(not(feature = "postgres"))]
    Err(Error::Connection(
        "not an SQLite URL (sqlite:<path>), and the postgres feature of ergol is disabled".into(),
    ))
}

impl Connection {
    /// Whether the connection was closed, by the server or after an error.
    pub fn is_closed(&self) -> bool {
        match self {
            #[cfg(feature = "postgres")]
            Connection::Postgres(c) => c.is_closed(),
            #[cfg(feature = "sqlite")]
            Connection::Sqlite(c) => c.is_closed(),
        }
    }

    /// Starts a transaction, rolled back unless it is committed.
    pub async fn transaction(&mut self) -> Result<Transaction<'_>, Error> {
        Ok(match self {
            #[cfg(feature = "postgres")]
            Connection::Postgres(c) => Transaction::Postgres(c.transaction().await?),
            #[cfg(feature = "sqlite")]
            Connection::Sqlite(c) => Transaction::Sqlite(c.transaction().await?),
        })
    }
}

impl Transaction<'_> {
    /// Commits the transaction, or releases the savepoint.
    pub async fn commit(self) -> Result<(), Error> {
        match self {
            #[cfg(feature = "postgres")]
            Transaction::Postgres(t) => Ok(t.commit().await?),
            #[cfg(feature = "sqlite")]
            Transaction::Sqlite(t) => t.commit().await,
        }
    }

    /// Rolls back the transaction, or to the savepoint.
    pub async fn rollback(self) -> Result<(), Error> {
        match self {
            #[cfg(feature = "postgres")]
            Transaction::Postgres(t) => Ok(t.rollback().await?),
            #[cfg(feature = "sqlite")]
            Transaction::Sqlite(t) => t.rollback().await,
        }
    }

    /// Starts a savepoint named `name`: a nested transaction.
    pub async fn savepoint(&mut self, name: impl Into<String>) -> Result<Transaction<'_>, Error> {
        Ok(match self {
            #[cfg(feature = "postgres")]
            Transaction::Postgres(t) => Transaction::Postgres(t.savepoint(name).await?),
            #[cfg(feature = "sqlite")]
            Transaction::Sqlite(t) => Transaction::Sqlite(t.savepoint(name).await?),
        })
    }

    /// Starts an anonymous savepoint: a nested transaction.
    pub async fn transaction(&mut self) -> Result<Transaction<'_>, Error> {
        Ok(match self {
            #[cfg(feature = "postgres")]
            Transaction::Postgres(t) => Transaction::Postgres(t.transaction().await?),
            #[cfg(feature = "sqlite")]
            Transaction::Sqlite(t) => Transaction::Sqlite(t.transaction().await?),
        })
    }
}

/// Implements [`Executor`] for an enum whose every variant holds an executor.
macro_rules! dispatch {
    ($($ty:ty),*) => {
        $(
            impl Executor for $ty {
                fn dialect(&self) -> Dialect {
                    match self {
                        #[cfg(feature = "postgres")]
                        Self::Postgres(c) => c.dialect(),
                        #[cfg(feature = "sqlite")]
                        Self::Sqlite(c) => c.dialect(),
                    }
                }

                async fn query(&self, sql: &str, params: Vec<Value>) -> Result<Vec<Vec<Value>>, Error> {
                    match self {
                        #[cfg(feature = "postgres")]
                        Self::Postgres(c) => Executor::query(c, sql, params).await,
                        #[cfg(feature = "sqlite")]
                        Self::Sqlite(c) => Executor::query(c, sql, params).await,
                    }
                }

                async fn execute(&self, sql: &str, params: Vec<Value>) -> Result<u64, Error> {
                    match self {
                        #[cfg(feature = "postgres")]
                        Self::Postgres(c) => Executor::execute(c, sql, params).await,
                        #[cfg(feature = "sqlite")]
                        Self::Sqlite(c) => Executor::execute(c, sql, params).await,
                    }
                }

                async fn batch_execute(&self, sql: &str) -> Result<(), Error> {
                    match self {
                        #[cfg(feature = "postgres")]
                        Self::Postgres(c) => Executor::batch_execute(c, sql).await,
                        #[cfg(feature = "sqlite")]
                        Self::Sqlite(c) => Executor::batch_execute(c, sql).await,
                    }
                }
            }
        )*
    };
}

dispatch!(Connection, Transaction<'_>);
