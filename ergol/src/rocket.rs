//! A pool of [`Connection`]s for [Rocket](https://rocket.rs), through rocket_db_pools 0.2: the
//! database is the one of the `url` of the pool in `Rocket.toml`, Postgres or SQLite (see
//! [`connect`](crate::connect)).
//!
//! ```ignore
//! use rocket_db_pools::{Connection, Database};
//!
//! #[derive(Database)]
//! #[database("db")]
//! struct Db(ergol::rocket::Pool);
//!
//! #[get("/users/<id>")]
//! async fn user(db: Connection<Db>, id: i32) -> Option<String> {
//!     let user = User::by_id(id).fetch(&*db).await.ok()??;
//!     Some(user.username.clone())
//! }
//! ```
//!
//! ```toml
//! [default.databases.db]
//! url = "sqlite://app.sqlite"   # or "postgres://ergol@localhost/app"
//! ```
//!
//! Each connection to an SQLite file has its own thread. An in-memory SQLite database
//! (`sqlite::memory:`) is a different database for each connection of the pool: use a file.

use std::time::Duration;

use deadpool::Runtime;
use deadpool::managed::{self, Metrics, PoolError, RecycleError, RecycleResult};
use rocket_db_pools_0_2 as rdp;

use crate::{Connection, Dialect, Error, Executor, Value};

/// Opens the connections of a [`Pool`].
pub struct Manager {
    url: String,
}

impl managed::Manager for Manager {
    type Type = Connection;
    type Error = Error;

    async fn create(&self) -> Result<Connection, Error> {
        crate::connect(&self.url).await
    }

    async fn recycle(&self, connection: &mut Connection, _: &Metrics) -> RecycleResult<Error> {
        match connection.is_closed() {
            true => Err(RecycleError::message("the connection is closed")),
            false => Ok(()),
        }
    }
}

/// A connection of a [`Pool`]: it dereferences to a [`Connection`], and runs queries.
pub type Pooled = managed::Object<Manager>;

/// A pool of connections to the database of a URL, for rocket_db_pools.
pub struct Pool(managed::Pool<Manager>);

impl Pool {
    /// A connection of the pool, outside of a request: when Rocket starts, for instance.
    pub async fn get(&self) -> Result<Pooled, PoolError<Error>> {
        self.0.get().await
    }
}

#[rdp::rocket::async_trait]
impl rdp::Pool for Pool {
    type Connection = Pooled;
    type Error = rdp::Error<Error, PoolError<Error>>;

    async fn init(figment: &rdp::figment::Figment) -> Result<Pool, Self::Error> {
        let config: rdp::Config = figment.extract()?;
        let timeout = Some(Duration::from_secs(config.connect_timeout));
        let pool = managed::Pool::builder(Manager { url: config.url })
            .max_size(config.max_connections)
            .wait_timeout(timeout)
            .create_timeout(timeout)
            .recycle_timeout(config.idle_timeout.map(Duration::from_secs))
            .runtime(Runtime::Tokio1)
            .build()
            .map_err(|e| rdp::Error::Init(Error::Connection(e.to_string())))?;
        // Connects once, so that a wrong URL stops Rocket from starting. The connection goes back
        // to the pool.
        let _ = pool.get().await.map_err(|e| match e {
            PoolError::Backend(e) => rdp::Error::Init(e),
            e => rdp::Error::Get(e),
        })?;
        Ok(Pool(pool))
    }

    async fn get(&self) -> Result<Pooled, Self::Error> {
        self.0.get().await.map_err(rdp::Error::Get)
    }

    async fn close(&self) {
        self.0.close()
    }
}

impl Executor for Pooled {
    fn dialect(&self) -> Dialect {
        (**self).dialect()
    }

    async fn query(&self, sql: &str, params: Vec<Value>) -> Result<Vec<Vec<Value>>, Error> {
        (**self).query(sql, params).await
    }

    async fn execute(&self, sql: &str, params: Vec<Value>) -> Result<u64, Error> {
        (**self).execute(sql, params).await
    }

    async fn batch_execute(&self, sql: &str) -> Result<(), Error> {
        (**self).batch_execute(sql).await
    }
}
