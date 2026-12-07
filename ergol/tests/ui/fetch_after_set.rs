use ergol::prelude::*;

#[ergol]
pub struct User {
    #[id]
    pub id: i32,
    pub name: String,
}

async fn f(db: &ergol::tokio_postgres::Client) {
    let _ = User::by_id(1).set_name("x").fetch(db).await;
}

fn main() {}
