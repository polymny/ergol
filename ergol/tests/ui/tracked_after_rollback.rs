use ergol::prelude::*;
use ergol::Error;
use ergol::tokio_postgres::Client;

#[ergol]
pub struct User {
    #[id]
    pub id: i32,
    pub name: String,
}

/// The transaction is rolled back: the user cannot think it is saved.
async fn f(db: &mut Client) -> Result<(), Error> {
    let tx = db.transaction().await?;
    let mut user = User::by_id(1).fetch(&tx).await?.unwrap();
    user.name = "x".into();
    user.save(&tx).await?;
    tx.rollback().await?;
    user.save(&*db).await?;
    Ok(())
}

fn main() {}
