//! The SQLite backend, on rusqlite.
//!
//! SQLite is a synchronous C library: a query is a blocking call that reads the file. Each
//! [`Connection`] therefore owns a thread, where its queries run one after the other while the
//! async code that sent them waits without blocking its runtime.

use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use rusqlite::types::{ToSqlOutput, ValueRef};
use tokio::sync::oneshot;

use crate::{Dialect, Error, Executor, Value};

type Job = Box<dyn FnOnce(&mut rusqlite::Connection) + Send>;

/// A connection to an SQLite database.
///
/// Foreign keys are enforced, and a query waits up to 5 seconds for a database locked by another
/// connection.
pub struct Connection {
    jobs: mpsc::Sender<Job>,
}

fn closed() -> Error {
    Error::Connection("the SQLite connection is closed".into())
}

impl Connection {
    /// Opens the database file `path`, creating it if needed.
    pub async fn open(path: impl AsRef<Path>) -> Result<Connection, Error> {
        let path = path.as_ref().to_owned();
        Connection::spawn(move || rusqlite::Connection::open(path)).await
    }

    /// Opens a new database in memory, that disappears with the connection.
    pub async fn open_in_memory() -> Result<Connection, Error> {
        Connection::spawn(rusqlite::Connection::open_in_memory).await
    }

    async fn spawn(
        open: impl FnOnce() -> rusqlite::Result<rusqlite::Connection> + Send + 'static,
    ) -> Result<Connection, Error> {
        let (jobs, receiver) = mpsc::channel::<Job>();
        let (ready, opened) = oneshot::channel();
        std::thread::Builder::new()
            .name("ergol-sqlite".into())
            .spawn(move || {
                let connection = open().and_then(|c| {
                    c.busy_timeout(Duration::from_secs(5))?;
                    c.execute_batch("PRAGMA foreign_keys = ON;")?;
                    Ok(c)
                });
                let mut connection = match connection {
                    Ok(c) => c,
                    Err(e) => return drop(ready.send(Err(e))),
                };
                let _ = ready.send(Ok(()));
                // Until every sender, the connection and its transactions, is dropped.
                for job in receiver {
                    job(&mut connection);
                }
            })
            .map_err(|e| Error::Connection(e.to_string()))?;
        opened.await.map_err(|_| closed())??;
        Ok(Connection { jobs })
    }

    /// Whether the thread of the connection stopped (a function given to `call` panicked).
    pub fn is_closed(&self) -> bool {
        self.send(|_| ()).is_err()
    }

    /// Runs `f` on the thread of the connection.
    pub async fn call<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut rusqlite::Connection) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        let (reply, result) = oneshot::channel();
        self.send(move |c| drop(reply.send(f(c))))?;
        result.await.map_err(|_| closed())?
    }

    fn send(
        &self,
        job: impl FnOnce(&mut rusqlite::Connection) + Send + 'static,
    ) -> Result<(), Error> {
        self.jobs.send(Box::new(job)).map_err(|_| closed())
    }

    /// Starts a transaction, rolled back unless it is committed.
    ///
    /// It takes the write lock of the database at once (`BEGIN IMMEDIATE`): another transaction
    /// waits for it to end before starting. SQLite has no row locks, and a transaction that only
    /// took the lock when writing could fail if another one wrote what it read: this is what
    /// makes loading, modifying and saving a value in a transaction safe, as `for_update` does
    /// with Postgres.
    pub async fn transaction(&mut self) -> Result<Transaction<'_>, Error> {
        self.batch_execute("BEGIN IMMEDIATE").await?;
        Ok(Transaction {
            connection: self,
            savepoint: None,
            depth: 0,
            done: false,
        })
    }
}

/// A transaction, or a savepoint in a transaction.
///
/// It is rolled back when dropped, unless it was committed.
pub struct Transaction<'a> {
    connection: &'a mut Connection,
    /// The name of the savepoint, for a nested transaction.
    savepoint: Option<String>,
    depth: u32,
    done: bool,
}

impl Transaction<'_> {
    /// Commits the transaction, or releases the savepoint.
    pub async fn commit(mut self) -> Result<(), Error> {
        self.done = true;
        let sql = match &self.savepoint {
            Some(name) => format!("RELEASE {name}"),
            None => "COMMIT".to_owned(),
        };
        self.connection.batch_execute(&sql).await
    }

    /// Rolls back the transaction, or to the savepoint.
    pub async fn rollback(mut self) -> Result<(), Error> {
        self.done = true;
        let sql = self.rollback_sql();
        self.connection.batch_execute(&sql).await
    }

    fn rollback_sql(&self) -> String {
        match &self.savepoint {
            Some(name) => format!("ROLLBACK TO {name}; RELEASE {name}"),
            None => "ROLLBACK".to_owned(),
        }
    }

    /// Starts a savepoint named `name`: a nested transaction.
    pub async fn savepoint(&mut self, name: impl Into<String>) -> Result<Transaction<'_>, Error> {
        let name = crate::query::quote(&name.into());
        self.connection
            .batch_execute(&format!("SAVEPOINT {name}"))
            .await?;
        Ok(Transaction {
            connection: self.connection,
            savepoint: Some(name),
            depth: self.depth + 1,
            done: false,
        })
    }

    /// Starts an anonymous savepoint: a nested transaction.
    pub async fn transaction(&mut self) -> Result<Transaction<'_>, Error> {
        let name = format!("sp_{}", self.depth + 1);
        self.savepoint(name).await
    }
}

impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        if !self.done {
            // Not awaited: the jobs of a connection run in order, so it is rolled back before
            // anything else runs on the connection.
            let sql = self.rollback_sql();
            let _ = self.connection.send(move |c| drop(c.execute_batch(&sql)));
        }
    }
}

impl rusqlite::ToSql for Value {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        use rusqlite::types::Value as V;
        Ok(ToSqlOutput::Owned(match self {
            Value::Null => V::Null,
            Value::Bool(b) => V::Integer((*b).into()),
            Value::I16(n) => V::Integer((*n).into()),
            Value::I32(n) => V::Integer((*n).into()),
            Value::I64(n) => V::Integer(*n),
            Value::F32(f) => V::Real((*f).into()),
            Value::F64(f) => V::Real(*f),
            Value::Bytes(b) => return Ok(ToSqlOutput::Borrowed(ValueRef::Blob(b))),
            Value::Text(s) => return Ok(ToSqlOutput::Borrowed(ValueRef::Text(s.as_bytes()))),
            v => V::Text(v.to_text().expect("stored as text")),
        }))
    }
}

fn read(value: ValueRef<'_>) -> Result<Value, Error> {
    Ok(match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(n) => Value::I64(n),
        ValueRef::Real(f) => Value::F64(f),
        ValueRef::Text(s) => Value::Text(
            std::str::from_utf8(s)
                .map_err(|e| Error::Decode(e.to_string()))?
                .to_owned(),
        ),
        ValueRef::Blob(b) => Value::Bytes(b.to_vec()),
    })
}

fn query(
    c: &rusqlite::Connection,
    sql: &str,
    params: Vec<Value>,
) -> Result<Vec<Vec<Value>>, Error> {
    let mut statement = c.prepare_cached(sql)?;
    let columns = statement.column_count();
    let mut rows = statement.query(rusqlite::params_from_iter(params))?;
    let mut out = vec![];
    while let Some(row) = rows.next()? {
        out.push(
            (0..columns)
                .map(|i| read(row.get_ref(i)?))
                .collect::<Result<_, _>>()?,
        );
    }
    Ok(out)
}

/// Implements [`Executor`] for types that give a [`Connection`] with `$connection`.
macro_rules! executors {
    ($(<$($lt:lifetime)?> $ty:ty => |$self:ident| $connection:expr;)*) => {
        $(
            impl<$($lt)?> Executor for $ty {
                fn dialect(&self) -> Dialect {
                    Dialect::Sqlite
                }

                async fn query(&self, sql: &str, params: Vec<Value>) -> Result<Vec<Vec<Value>>, Error> {
                    let ($self, sql) = (self, sql.to_owned());
                    $connection.call(move |c| query(c, &sql, params)).await
                }

                async fn execute(&self, sql: &str, params: Vec<Value>) -> Result<u64, Error> {
                    let ($self, sql) = (self, sql.to_owned());
                    $connection
                        .call(move |c| {
                            let changed = c.prepare_cached(&sql)?.execute(rusqlite::params_from_iter(params))?;
                            Ok(changed as u64)
                        })
                        .await
                }

                async fn batch_execute(&self, sql: &str) -> Result<(), Error> {
                    let ($self, sql) = (self, sql.to_owned());
                    $connection.call(move |c| Ok(c.execute_batch(&sql)?)).await
                }
            }
        )*
    };
}

executors! {
    <> Connection => |c| c;
    <'a> Transaction<'a> => |t| t.connection;
}
