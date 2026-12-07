# Queries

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

A query is built without the database, then run by its final method, which takes the connection.
There are two kinds of queries:

- a `user::One` is at most one row: `User::by_id(1)`, or `User::by_<field>` on a `#[unique]`
  field. `fetch` returns an `Option`, and `delete` deletes the row.
- a `user::Many` is the rows matching some filters: `User::select()` (every row), or
  `User::by_<field>` on another field. `execute` returns a `Vec`, `first` the first row, `count`
  how many rows match, `delete` deletes them, and `stream` reads them page by page.

## Filters

The `user` module has one constant per column: `user::age` is a `Column<User, Option<i32>>`. Its
methods build filters:

| Method | SQL |
|---|---|
| `eq(value)`, `ne(value)` | `=`, `<>` (`IS NOT DISTINCT FROM`, `IS DISTINCT FROM` on an optional column) |
| `lt`, `le`, `gt`, `ge` | `<`, `<=`, `>`, `>=` |
| `is_in(values)` | `IN ($1, $2, ...)` |
| `like(pattern)`, `ilike(pattern)` | `LIKE`, `ILIKE`, on strings (see below for SQLite) |
| `is_null()`, `is_not_null()` | `IS NULL`, `IS NOT NULL`, on optional columns |

Filters combine with `and`, `or` and `!`. They are typed: a filter on a `User` column can only be
used in a query on `User`, with values that convert into the type of the column.

On an optional column, `eq(None)` finds the rows without value, and `ne(x)` keeps them: unlike
`=` in SQL, `NULL` is a value like the others.

A pattern has the same meaning with both backends: `%` for any string, `_` for any character, `\`
before them to match them. SQLite's `LIKE` ignores the case, so `like` uses its `GLOB` with the
pattern translated, and `ilike` its `LIKE`, which only ignores the case of ASCII letters.

## Sorting and pages

`order_by` sorts by a column, `asc()` or `desc()`; several `order_by` sort by the first, then by
the next. `limit` and `offset` take a page of the results.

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
# if !sqlite { db.batch_execute("DROP SCHEMA IF EXISTS book_queries CASCADE; CREATE SCHEMA book_queries; SET search_path TO book_queries").await?; }
# db.batch_execute(&ergol::schema::Schema::current().create(db.dialect())).await?;
for (name, age) in [("alice", Some(30)), ("bob", Some(17)), ("carol", None), ("dave", Some(42))] {
    User::create(name, age).save(&db).await?;
}

// The adults, oldest first.
let adults = User::select()
    .filter(user::age.ge(18))
    .order_by(user::age.desc())
    .execute(&db)
    .await?;
let names = adults.iter().map(|u| u.username.as_str()).collect::<Vec<_>>();
assert_eq!(names, ["dave", "alice"]);

// Filters combine with `and`, `or` and `!`.
let filter = user::username.like("%a%").and(!user::age.is_null());
assert_eq!(User::select().filter(filter).count(&db).await?, 2);

// Several filters are combined with `and`.
let young_bob = User::select()
    .filter(user::username.is_in(["bob", "carol"]))
    .filter(user::age.lt(18))
    .first(&db)
    .await?;
assert_eq!(young_bob.unwrap().username, "bob");

// The second page of two users, by name.
let page = User::select()
    .order_by(user::username.asc())
    .limit(2)
    .offset(2)
    .execute(&db)
    .await?;
assert_eq!(page[0].username, "carol");

// Deletes the users without age.
assert_eq!(User::by_age(None).delete(&db).await?, 1);
# Ok(())
# }
```

## Streams

`execute` loads every row in memory. To go through a large table, `stream` reads it page by page,
in primary key order, 500 rows at a time by default (`page_size` changes it):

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
# if !sqlite { db.batch_execute("DROP SCHEMA IF EXISTS book_streams CASCADE; CREATE SCHEMA book_streams; SET search_path TO book_streams").await?; }
# db.batch_execute(&ergol::schema::Schema::current().create(db.dialect())).await?;
# User::create("alice", None).save(&db).await?;
let mut users = User::select().filter(user::age.is_null()).stream(&db)?;
while let Some(user) = users.next().await {
    let mut user = user?;
    user.age = Some(18);
    user.save(&db).await?;
}
# Ok(())
# }
```

Each page is its own query (`WHERE id > <last id read> ORDER BY id LIMIT 500`), so it needs no
transaction, and the connection is free between pages: saving rows or running other queries on the
same connection inside the loop is fine. Pages are not read from a single snapshot: rows inserted
after the last row read are seen, rows deleted before they are reached are not, and no row is read
twice. Stream inside a `REPEATABLE READ` transaction to read a single snapshot.

Since the order is the primary key, `order_by` and `offset` are refused on a stream.
