# Getting started

Ergol is an async ORM for Postgres and SQLite: annotate a struct with `#[ergol]`, and you get a
table, typed queries, minimal updates and migrations. The same code runs on both databases, chosen
by the URL you connect to.

Add it to your dependencies, with tokio:

```toml
[dependencies]
ergol = "0.2"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

The `postgres` feature is enabled by default; add `features = ["sqlite"]` for SQLite (see
[Backends](./backends.md)).

Then describe your table with a struct:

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

This struct is stored in the `users` table. The `#[ergol]` macro generates what you need to use
it: `User::create` to insert a user, `User::by_username` to find one by its unique username, and a
`user` module whose constants (`user::age`, `user::username`…) build typed queries.

Queries run on a connection, a transaction, or a pooled connection. `ergol::connect` opens the
database of a URL: a Postgres one, or `sqlite:<path>` for an SQLite file.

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
use ergol::schema::Schema;

#[tokio::main]
async fn main() -> Result<(), ergol::Error> {
    // `host=localhost user=ergol`, `postgres://...`, or `sqlite:app.sqlite`.
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL is not set");
# let sqlite = url.starts_with("sqlite:");
# let url = if sqlite { "sqlite::memory:".to_owned() } else { url };
    let db = ergol::connect(&url).await?;
# if !sqlite { db.batch_execute("DROP SCHEMA IF EXISTS book_getting_started CASCADE; CREATE SCHEMA book_getting_started; SET search_path TO book_getting_started").await?; }

    // Creates the tables, in the SQL of the database. Fine to start with: the migrations chapter
    // shows how to manage the schema of a real application.
    db.batch_execute(&Schema::current().create(db.dialect())).await?;

    // Inserts a user. `create` takes the columns in the order of the struct, without the id,
    // which the database generates.
    let mut thomas = User::create("thomas", Some(28)).save(&db).await?;
    println!("{thomas:?}"); // User { id: 1, username: "thomas", age: Some(28) }

    // Changes a field, and saves it: only the age is sent to the database.
    thomas.age = Some(29);
    thomas.save(&db).await?;

    // Finds a user by its username.
    let found = User::by_username("thomas").fetch(&db).await?;
    assert_eq!(found.unwrap().age, Some(29));

    // Every user of 18 or older, youngest first.
    let adults = User::select()
        .filter(user::age.ge(18))
        .order_by(user::age.asc())
        .execute(&db)
        .await?;
    assert_eq!(adults.len(), 1);
    Ok(())
}
```

The next chapters describe what the macro generates, how to query and save rows, the relations
between tables, transactions, and migrations.

If you used ergol 0.1, the README lists what changed in 0.2: the structs are written the same way,
but most of the methods changed.
