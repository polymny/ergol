use ergol::prelude::*;
use ergol::Error;
use ergol::tokio_postgres::Client;

#[ergol]
pub struct User {
    #[id]
    pub id: i32,
    pub name: String,
}

/// Loaded outside, then saved in a transaction that could be rolled back.
async fn f(db: &mut Client) -> Result<(), Error> {
    let mut user = User::by_id(1).fetch(&*db).await?.unwrap();
    let tx = db.transaction().await?;
    user.save(&tx).await?;
    tx.rollback().await?;
    Ok(())
}

fn main() {}
