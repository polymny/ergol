use ergol::prelude::*;
use ergol::Error;
use ergol::tokio_postgres::Client;

#[ergol]
pub struct User {
    #[id]
    pub id: i32,
    pub name: String,
}

/// The connection ends with the function: the user cannot be returned tracked.
async fn f(url: &str) -> Result<Tracked<'static, User>, Error> {
    let (db, connection) = ergol::tokio_postgres::connect(url, ergol::tokio_postgres::NoTls).await?;
    drop(connection);
    Ok(User::by_id(1).fetch(&db).await?.unwrap())
}

fn main() {}
