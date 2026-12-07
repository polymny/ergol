# Backends: Postgres and SQLite

Ergol runs on Postgres and SQLite, each behind a feature: `postgres`, enabled by default, and
`sqlite`. Enable the ones you need:

```toml
[dependencies]
ergol = { version = "0.2", features = ["sqlite"] }                            # both
ergol = { version = "0.2", default-features = false, features = ["sqlite"] }  # SQLite only
```

## Choosing the database at runtime

`ergol::connect` opens the database of a URL, so changing the database is changing the
configuration, without recompiling:

| URL | Database |
|---|---|
| `host=localhost user=ergol`, `postgres://ergol@localhost/app` | Postgres, without TLS |
| `sqlite:app.sqlite`, `sqlite://app.sqlite` | the SQLite file, created if needed |
| `sqlite::memory:` | a new SQLite database in memory |

It gives an `ergol::Connection`, whose `transaction` gives an `ergol::Transaction`: the queries,
transactions and savepoints are the same whatever the backend.

A connection of one backend can also be used directly, to configure it as you need:
a `tokio_postgres::Client` (for TLS, for instance) or its transactions, a deadpool-postgres
connection, or an `ergol::sqlite::Connection`. With Rocket, `ergol::rocket::Pool` opens the
database of the URL of `Rocket.toml` (see [Rocket](./rocket.md)). They implement
`ergol::Executor`, which is what the queries take; `ergol::Connection::Postgres(client)` wraps a
client of your own.

## SQLite

SQLite is a synchronous library: a query is a blocking call. Each `ergol::sqlite::Connection` owns
a thread, where its queries run one after the other while the async code waits without blocking its
runtime. `call` runs code of your own on that thread, with the `rusqlite::Connection`.

Foreign keys are enforced, and a query waits up to 5 seconds for a database locked by another
connection. A transaction takes the write lock as it starts (`BEGIN IMMEDIATE`): SQLite has no row
locks, and a transaction that loads a value, modifies it and saves it would otherwise fail if
another one did the same. `for_update`, `skip_locked` and `nowait` are ignored.

SQLite has fewer types than Postgres. Ergol stores:

| Rust | Postgres | SQLite |
|---|---|---|
| `bool` | `BOOLEAN` | `0` or `1` |
| `i16`, `i32`, `i64` | `SMALLINT`, `INTEGER`, `BIGINT` | `INTEGER` |
| `f32`, `f64` | `REAL`, `DOUBLE PRECISION` | `REAL` |
| `Vec<u8>` | `BYTEA` | `BLOB` |
| dates and times | `TIMESTAMP`, `DATE`... | text: `2024-02-29 13:45:00.000000+00:00` |
| `uuid::Uuid` | `UUID` | text: `67e55044-10b1-426f-9247-bb680e5fe0c8` |
| JSON | `JSONB` | text |
| `std::net::IpAddr` | `INET` | text |
| enums | an enum type | text, with a `CHECK` constraint |

The dates and times have a fixed width, so sorting them as text sorts them in time, for the years
0 to 9999. What differs:

- Postgres sorts enums in the order of their variants, SQLite alphabetically;
- `ilike` only ignores the case of ASCII letters with SQLite;
- integer primary keys are the rowid: when the row with the greatest id is deleted, its id may be
  given again.

Ergol reads the types of the table above. A query of your own that returns another type (a
Postgres `NUMERIC`, such as the `SUM` of integers) gives an error: cast it in the query.

## Values and types of your own

Every backend sends and reads `ergol::Value`s: `Null`, `Bool`, `I32`, `Text`, `Timestamp`... A type
can be stored in a column by implementing `SqlType`: the type of its column, and its conversions
to and from a `Value`. The `Value::into_*` methods read a value as Postgres or SQLite returns it.

`Executor` also runs queries of your own, with the placeholders of its dialect (`$1` with Postgres,
`?1` with SQLite):

```rust,standalone_crate
use ergol::prelude::*;
use ergol::schema::{ColumnType, Type};
use ergol::{Dialect, Error, SqlType, Value};

/// An amount of money, stored in cents.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cents(i64);

impl SqlType for Cents {
    fn column_type() -> ColumnType {
        ColumnType::new(Type::BigInt)
    }

    fn to_value(&self) -> Value {
        Value::I64(self.0)
    }

    fn from_value(value: Value) -> Result<Cents, Error> {
        value.into_i64().map(Cents)
    }
}

#[ergol]
#[derive(Debug)]
pub struct Order {
    #[id] pub id: i32,
    pub total: Cents,
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL is not set");
# let sqlite = url.starts_with("sqlite:");
# let url = if sqlite { "sqlite::memory:".to_owned() } else { url };
    let db = ergol::connect(&url).await?;
# if !sqlite { db.batch_execute("DROP SCHEMA IF EXISTS book_backends CASCADE; CREATE SCHEMA book_backends; SET search_path TO book_backends").await?; }
    db.batch_execute(&ergol::schema::Schema::current().create(db.dialect())).await?;

    Order::create(Cents(1250)).save(&db).await?;
    Order::create(Cents(799)).save(&db).await?;
    let big = Order::select().filter(order::total.ge(Cents(1000))).execute(&db).await?;
    assert_eq!(big[0].total, Cents(1250));

    let sql = match db.dialect() {
        Dialect::Postgres => r#"SELECT COUNT(*) FROM "orders" WHERE "total" < $1"#,
        Dialect::Sqlite => r#"SELECT COUNT(*) FROM "orders" WHERE "total" < ?1"#,
    };
    let rows = db.query(sql, vec![Cents(1000).to_value()]).await?;
    assert_eq!(rows[0][0].clone().into_i64()?, 1);
    Ok(())
}
```
