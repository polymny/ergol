use ergol::prelude::*;
use ergol::Error;
use ergol::tokio_postgres::Client;

#[ergol]
pub struct User {
    #[id]
    pub id: i32,
    pub name: String,
}

/// A transaction dropped without commit is rolled back.
async fn f(db: &mut Client) -> Result<(), Error> {
    let mut user = {
        let tx = db.transaction().await?;
        User::by_id(1).fetch(&tx).await?.unwrap()
    };
    user.save(&*db).await?;
    Ok(())
}

fn main() {}
