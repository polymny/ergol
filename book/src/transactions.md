# Transactions

Queries run on a transaction as on a connection: one started by `ergol::Connection`, or by a
connection of a backend (`tokio_postgres::Client`, `ergol::sqlite::Connection`). A transaction
dropped without `commit` is rolled back, so an error returned with `?` cancels it.

```rust
use ergol::prelude::*;

#[ergol]
pub struct Account {
    #[id] pub id: i32,
    pub balance: i64,
}
# fn main() {}
```

```rust,standalone_crate
# use ergol::prelude::*;
#
# #[ergol]
# pub struct Account {
#     #[id] pub id: i32,
#     pub balance: i64,
# }
# #[tokio::main]
# async fn main() -> Result<(), ergol::Error> {
# let url = std::env::var("DATABASE_URL").expect("the book examples need DATABASE_URL");
# let sqlite = url.starts_with("sqlite:");
# let mut db = ergol::connect(if sqlite { "sqlite::memory:" } else { &url }).await?;
# if !sqlite { db.batch_execute("DROP SCHEMA IF EXISTS book_transactions CASCADE; CREATE SCHEMA book_transactions; SET search_path TO book_transactions").await?; }
# db.batch_execute(&ergol::schema::Schema::current().create(db.dialect())).await?;
# let account = Account::create(100).save(&db).await?.into_inner();
# let amount = 30;
let tx = db.transaction().await?;

// Locks the row until the end of the transaction: a concurrent withdrawal waits.
let mut account = Account::by_id(account.id).for_update().fetch(&tx).await?.unwrap();
if account.balance >= amount {
    account.balance -= amount;
    account.save(&tx).await?;
}
let account = account.into_inner();

tx.commit().await?;
# assert_eq!(account.balance, 70);
# Ok(())
# }
```

Savepoints work the same way: `tx.savepoint("name")` or `tx.transaction()` start one, which is
rolled back if dropped without `commit`.

## Locks

`for_update()` locks the rows read (`FOR UPDATE`) until the end of the transaction: other
transactions wait to update, delete or lock them. Two variants do not wait:

- `skip_locked()` skips the rows locked by other transactions (`FOR UPDATE SKIP LOCKED`), to share
  a queue of rows between workers;
- `nowait()` fails if a row is locked (`FOR UPDATE NOWAIT`).

They work on `One` and `Many` queries, and on streams.

SQLite has no row locks, and ignores them: its transactions take the write lock of the whole
database as they start (`BEGIN IMMEDIATE`), so another transaction waits for them to end before
starting. The code above is then as safe with SQLite as with Postgres.

## Tracked values and transactions

A `Tracked` value remembers what it was loaded with, which is only true for the connection or
transaction it was loaded from. It borrows it, so the compiler refuses:

- to use it after its transaction was committed, rolled back, or dropped, or after a rollback to a
  savepoint;
- to start a transaction on a connection while a `Tracked` loaded from it lives.

```rust,compile_fail,E0505,standalone_crate
# use ergol::prelude::*;
#
# #[ergol]
# pub struct Account {
#     #[id] pub id: i32,
#     pub balance: i64,
# }
# #[tokio::main]
# async fn main() -> Result<(), ergol::Error> {
# let url = std::env::var("DATABASE_URL").expect("the book examples need DATABASE_URL");
# let sqlite = url.starts_with("sqlite:");
# let mut db = ergol::connect(if sqlite { "sqlite::memory:" } else { &url }).await?;
# if !sqlite { db.batch_execute("DROP SCHEMA IF EXISTS book_tracked CASCADE; CREATE SCHEMA book_tracked; SET search_path TO book_tracked").await?; }
# db.batch_execute(&ergol::schema::Schema::current().create(db.dialect())).await?;
let tx = db.transaction().await?;
let mut account = Account::by_id(1).fetch(&tx).await?.unwrap();
tx.rollback().await?; // error[E0505]: cannot move out of `tx` because it is borrowed
account.balance = 0;
# Ok(())
# }
```

Keep the value with `into_inner` before the end of the transaction, as above, or load it again.
