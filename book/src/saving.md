# Saving changes

```rust
use ergol::prelude::*;

#[ergol]
#[derive(Debug)]
pub struct User {
    #[id] pub id: i32,
    #[unique] pub username: String,
    pub age: Option<i32>,
}
# fn main() {}
```

## Minimal updates

Every query returns `Tracked<User>` values, `save` of a `NewUser` too. A `Tracked<User>`
dereferences to the `User`, and remembers the values it was loaded with: `save` only updates the
columns that changed, and does nothing if nothing changed. Two copies of the same row can then be
modified and saved without overwriting each other's changes.

```rust,standalone_crate
# use ergol::prelude::*;
#
# #[ergol]
# #[derive(Debug)]
# pub struct User {
#     #[id] pub id: i32,
#     #[unique] pub username: String,
#     pub age: Option<i32>,
# }
# #[tokio::main]
# async fn main() -> Result<(), ergol::Error> {
# let url = std::env::var("DATABASE_URL").expect("the book examples need DATABASE_URL");
# let sqlite = url.starts_with("sqlite:");
# let db = ergol::connect(if sqlite { "sqlite::memory:" } else { &url }).await?;
# if !sqlite { db.batch_execute("DROP SCHEMA IF EXISTS book_saving CASCADE; CREATE SCHEMA book_saving; SET search_path TO book_saving").await?; }
# db.batch_execute(&ergol::schema::Schema::current().create(db.dialect())).await?;
let thomas = User::create("thomas", 28).save(&db).await?;

let mut first = User::by_id(thomas.id).fetch(&db).await?.unwrap();
let mut second = User::by_id(thomas.id).fetch(&db).await?.unwrap();

first.username = "tforgione".into();
second.age = Some(29);
assert_eq!(first.changed_columns(), ["username"]);

first.save(&db).await?;  // UPDATE "users" SET "username" = $1 WHERE "id" = $2
second.save(&db).await?; // UPDATE "users" SET "age" = $1 WHERE "id" = $2

let thomas = User::by_id(thomas.id).fetch(&db).await?.unwrap();
assert_eq!((thomas.username.as_str(), thomas.age), ("tforgione", Some(29)));

// Deletes the row.
thomas.delete(&db).await?;
# Ok(())
# }
```

`save` and `delete` return `Error::NotFound` if the row no longer exists.

A `Tracked` borrows the connection or transaction it was loaded from, since what it remembers is
only true there: see [Transactions](./transactions.md). `into_inner` gives the `User` back, to keep
it longer (to return it from a web handler, for example).

## Updates and deletes without loading

The `One` and `Many` queries have a `set_<field>` method per column (except the primary key),
which turns them into an `UPDATE`: more setters can follow, and `execute` runs it.

```rust,standalone_crate
# use ergol::prelude::*;
#
# #[ergol]
# #[derive(Debug)]
# pub struct User {
#     #[id] pub id: i32,
#     #[unique] pub username: String,
#     pub age: Option<i32>,
# }
# #[tokio::main]
# async fn main() -> Result<(), ergol::Error> {
# let url = std::env::var("DATABASE_URL").expect("the book examples need DATABASE_URL");
# let sqlite = url.starts_with("sqlite:");
# let db = ergol::connect(if sqlite { "sqlite::memory:" } else { &url }).await?;
# if !sqlite { db.batch_execute("DROP SCHEMA IF EXISTS book_updates CASCADE; CREATE SCHEMA book_updates; SET search_path TO book_updates").await?; }
# db.batch_execute(&ergol::schema::Schema::current().create(db.dialect())).await?;
# User::create("thomas", 28).save(&db).await?;
# User::create("nicolas", None).save(&db).await?;
// UPDATE "users" SET "age" = $1 WHERE "users"."username" = $2
User::by_username("thomas").set_age(30).execute(&db).await?;

// Updates the matching rows, and returns how many were updated.
let updated = User::select()
    .filter(user::age.is_null())
    .set_age(18)
    .execute(&db)
    .await?;
assert_eq!(updated, 1);

// A missing row is an error on a `One`.
let missing = User::by_id(42).set_username("nobody").execute(&db).await;
assert!(matches!(missing, Err(ergol::Error::NotFound)));

// DELETE FROM "users" WHERE "users"."age" < $1
User::select().filter(user::age.lt(20)).delete(&db).await?;
# Ok(())
# }
```

The setters of an optional column take the value itself: `set_age(30)` and `set_age(None)` both
work.
