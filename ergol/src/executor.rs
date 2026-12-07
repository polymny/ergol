use tokio_postgres::{Client, GenericClient, Transaction};

/// Anything that can run queries: a client, a transaction, or a pooled connection.
///
/// `GenericClient` is sealed by tokio-postgres, so connection wrappers from pools cannot implement
/// it; they implement this trait instead.
pub trait Executor: Sync {
    /// The tokio-postgres client the queries are sent to.
    type Client: GenericClient + Sync;

    /// The client to send the queries to.
    fn client(&self) -> &Self::Client;
}

impl Executor for Client {
    type Client = Client;

    fn client(&self) -> &Client {
        self
    }
}

impl Executor for Transaction<'_> {
    type Client = Self;

    fn client(&self) -> &Self {
        self
    }
}

#[cfg(feature = "deadpool-postgres-0_13")]
impl Executor for deadpool_postgres_0_13::Object {
    type Client = Client;

    fn client(&self) -> &Client {
        self
    }
}

#[cfg(feature = "deadpool-postgres-0_13")]
impl<'a> Executor for deadpool_postgres_0_13::Transaction<'a> {
    type Client = Transaction<'a>;

    fn client(&self) -> &Transaction<'a> {
        self
    }
}
