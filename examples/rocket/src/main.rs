#[macro_use]
extern crate rocket;

use rocket::fairing::AdHoc;
use rocket_db_pools::{Connection, Database, deadpool_postgres};

use ergol::prelude::*;
use ergol::schema::Schema;

/// The pool of `[default.databases.db]` in Rocket.toml, managed by rocket_db_pools.
#[derive(Database)]
#[database("db")]
struct Db(deadpool_postgres::Pool);

#[ergol]
pub struct Item {
    #[id]
    id: i32,
    name: String,
    count: i32,
}

#[get("/add-item/<name>/<count>")]
async fn add_item(name: String, count: i32, db: Connection<Db>) -> String {
    Item::create(name, count).save(&*db).await.unwrap();
    "Item added".into()
}

#[get("/")]
async fn list_items(db: Connection<Db>) -> String {
    let items = Item::select()
        .execute(&*db)
        .await
        .unwrap()
        .into_iter()
        .map(|x| format!("  - {}: {}", x.name, x.count))
        .collect::<Vec<_>>()
        .join("\n");

    format!("{}\n{}", "List of items:", items)
}

#[launch]
fn rocket() -> _ {
    rocket::build()
        .attach(Db::init())
        // Reset the Db at startup (you may not want to do this, but it's cool for an example).
        .attach(AdHoc::try_on_ignite("Reset database", |rocket| async {
            let db = Db::fetch(&rocket).unwrap().get().await.unwrap();
            let schema = Schema::current();
            db.batch_execute(&schema.drop(ergol::Dialect::Postgres))
                .await
                .unwrap();
            db.batch_execute(&schema.create(ergol::Dialect::Postgres))
                .await
                .unwrap();
            Ok(rocket)
        }))
        .mount("/", routes![list_items, add_item])
}
