use ergol::prelude::*;
use ergol::Error;
use ergol::tokio_postgres::Client;

#[ergol]
pub struct User {
    #[id]
    pub id: i32,
    pub name: String,
}

/// Rolled back to a savepoint.
async fn f(db: &mut Client) -> Result<(), Error> {
    let mut tx = db.transaction().await?;
    let savepoint = tx.savepoint("s").await?;
    let mut user = User::by_id(1).fetch(&savepoint).await?.unwrap();
    user.save(&savepoint).await?;
    savepoint.rollback().await?;
    user.save(&tx).await?;
    tx.commit().await?;
    Ok(())
}

fn main() {}
