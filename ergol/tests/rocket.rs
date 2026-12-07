//! The pool for rocket_db_pools opens connections to the database of its URL.

mod common;

use ergol::Error;
use ergol::prelude::*;
use ergol::rocket::Pool;
use rocket_db_pools_0_2::figment::Figment;
use rocket_db_pools_0_2::figment::providers::Serialized;

#[ergol]
#[derive(Debug)]
pub struct Visit {
    #[id]
    pub id: i32,
    pub page: String,
}

/// The configuration rocket_db_pools gives to the pool of a database whose URL is `url`.
async fn pool(url: &str) -> Result<Pool, String> {
    let figment = Figment::from(Serialized::default("url", url))
        .join(Serialized::default("max_connections", 2))
        .join(Serialized::default("connect_timeout", 5));
    <Pool as rocket_db_pools_0_2::Pool>::init(&figment)
        .await
        .map_err(|e| e.to_string())
}

#[tokio::test]
async fn connections_of_the_pool() -> Result<(), Error> {
    let name = "rocket_pool";
    let _db = common::db(name).await;
    let pool = pool(&common::url(name)).await.unwrap();

    let (a, b) = (pool.get().await.unwrap(), pool.get().await.unwrap());
    Visit::create("/").save(&*a).await?;
    assert_eq!(Visit::select().count(&*b).await?, 1);
    drop((a, b));

    // A connection of the pool starts transactions.
    let mut c = pool.get().await.unwrap();
    let tx = c.transaction().await?;
    Visit::create("/about").save(&tx).await?;
    tx.rollback().await?;
    assert_eq!(Visit::select().count(&*c).await?, 1);
    Ok(())
}

#[tokio::test]
async fn wrong_urls_fail_at_once() {
    let error = pool("sqlite:///no/such/directory/db.sqlite")
        .await
        .err()
        .unwrap();
    assert!(error.contains("unable to open database file"), "{error}");
}
