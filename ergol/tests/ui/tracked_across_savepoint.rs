use ergol::prelude::*;
use ergol::Error;
use ergol::tokio_postgres::Client;

#[ergol]
pub struct User {
    #[id]
    pub id: i32,
    pub name: String,
}

/// Loaded in the transaction, then saved in a savepoint that could be rolled back.
async fn f(db: &mut Client) -> Result<(), Error> {
    let mut tx = db.transaction().await?;
    let mut user = User::by_id(1).fetch(&tx).await?.unwrap();
    let savepoint = tx.savepoint("s").await?;
    user.save(&savepoint).await?;
    savepoint.rollback().await?;
    user.save(&tx).await?;
    Ok(())
}

fn main() {}
