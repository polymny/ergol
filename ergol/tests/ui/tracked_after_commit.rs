use ergol::prelude::*;
use ergol::Error;
use ergol::tokio_postgres::Client;

#[ergol]
pub struct User {
    #[id]
    pub id: i32,
    pub name: String,
}

/// Even after a commit, a Tracked does not outlive its transaction.
async fn f(db: &mut Client) -> Result<(), Error> {
    let tx = db.transaction().await?;
    let user = User::by_id(1).fetch(&tx).await?.unwrap();
    tx.commit().await?;
    println!("{}", user.name);
    Ok(())
}

fn main() {}
