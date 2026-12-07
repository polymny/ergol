# Enums

An enum whose variants have no fields can be stored in a column by deriving `DbEnum`. Like any
column type, it must also implement `Clone` and `PartialEq`:

```rust
use ergol::prelude::*;

#[derive(DbEnum, Debug, Clone, Copy, PartialEq)]
pub enum Role {
    Guest,
    Admin,
    SuperAdmin,
}

#[ergol]
pub struct User {
    #[id] pub id: i32,
    #[unique] pub username: String,
    pub role: Role,
}
# fn main() {}
```

With Postgres, the enum is an enum type, named after the enum in snake case, whose values are the
variants in snake case:

```sql
CREATE TYPE "role" AS ENUM ('guest', 'admin', 'super_admin');
```

SQLite has no enum types: the column holds the text of the value, and a constraint refuses the
others:

```sql
"role" TEXT CHECK ("role" IN ('guest', 'admin', 'super_admin')) NOT NULL
```

Postgres sorts the values of an enum in the order of the variants, SQLite in alphabetical order.

It is used like any other column:

```rust,standalone_crate
# use ergol::prelude::*;
#
# #[derive(DbEnum, Debug, Clone, Copy, PartialEq)]
# pub enum Role {
#     Guest,
#     Admin,
#     SuperAdmin,
# }
#
# #[ergol]
# pub struct User {
#     #[id] pub id: i32,
#     #[unique] pub username: String,
#     pub role: Role,
# }
# #[tokio::main]
# async fn main() -> Result<(), ergol::Error> {
# let url = std::env::var("DATABASE_URL").expect("the book examples need DATABASE_URL");
# let sqlite = url.starts_with("sqlite:");
# let db = ergol::connect(if sqlite { "sqlite::memory:" } else { &url }).await?;
# if !sqlite { db.batch_execute("DROP SCHEMA IF EXISTS book_enums CASCADE; CREATE SCHEMA book_enums; SET search_path TO book_enums").await?; }
# db.batch_execute(&ergol::schema::Schema::current().create(db.dialect())).await?;
User::create("thomas", Role::Admin).save(&db).await?;
User::create("nicolas", Role::Guest).save(&db).await?;

let admins = User::by_role(Role::Admin).execute(&db).await?;
assert_eq!(admins[0].username, "thomas");

User::by_username("nicolas").set_role(Role::SuperAdmin).execute(&db).await?;
# Ok(())
# }
```

A value of the database that the enum does not know (added by hand, or by a newer version of the
code) gives an error when reading the row, not a panic.
