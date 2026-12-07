//! Run the migrations first: `cargo run --bin rocket-api-ergol -- migrate`. The database is the
//! one of Rocket.toml, Postgres or SQLite.

use ergol::prelude::*;
use rocket::http::Status;
use rocket::serde::json::Json;
use rocket::{get, launch, patch, post, routes};
use rocket_api::{User, user};
use rocket_db_pools::{Connection, Database};
use serde::Deserialize;

/// The pool of `[default.databases.db]` in Rocket.toml: Postgres or SQLite, depending on its URL.
#[derive(Database)]
#[database("db")]
struct Db(ergol::rocket::Pool);

type Result<T> = std::result::Result<T, (Status, String)>;

fn error(e: ergol::Error) -> (Status, String) {
    match e {
        ergol::Error::NotFound => (Status::NotFound, e.to_string()),
        e => (Status::InternalServerError, e.to_string()),
    }
}

#[derive(Deserialize)]
struct NewUser {
    username: String,
    age: Option<i32>,
}

#[post("/users", data = "<new>")]
async fn create(db: Connection<Db>, new: Json<NewUser>) -> Result<Json<User>> {
    let user = User::create(&new.username, new.age)
        .save(&*db)
        .await
        .map_err(error)?;
    // A Tracked borrows the connection, which ends with the request: keep the value.
    Ok(Json(user.into_inner()))
}

#[get("/users?<min_age>")]
async fn list(db: Connection<Db>, min_age: Option<i32>) -> Result<Json<Vec<User>>> {
    let mut query = User::select().order_by(user::id.asc());
    if let Some(min_age) = min_age {
        query = query.filter(user::age.ge(min_age));
    }
    let users = query.execute(&*db).await.map_err(error)?;
    Ok(Json(users.into_iter().map(Tracked::into_inner).collect()))
}

/// Changes the age of a user, without loading it first: `UPDATE "users" SET "age" = $1 WHERE "id" = $2`.
#[patch("/users/<id>/age", data = "<age>")]
async fn set_age(db: Connection<Db>, id: i32, age: Json<Option<i32>>) -> Result<Status> {
    User::by_id(id)
        .set_age(age.into_inner())
        .execute(&*db)
        .await
        .map_err(error)?;
    Ok(Status::NoContent)
}

#[launch]
fn rocket() -> _ {
    rocket::build()
        .attach(Db::init())
        .mount("/", routes![create, list, set_age])
}
