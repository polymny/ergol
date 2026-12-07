# Using ergol with Rocket

Ergol works with [Rocket](https://rocket.rs) 0.5 through
[rocket_db_pools](https://crates.io/crates/rocket_db_pools). The `rocket-db-pools-0_2` feature
gives `ergol::rocket::Pool`, a pool of connections to the database of any URL, Postgres or SQLite:

```toml
[dependencies]
ergol = { version = "0.2", features = ["sqlite", "rocket-db-pools-0_2"] }
rocket = "0.5"
rocket_db_pools = "0.2"
```

The pool is configured in `Rocket.toml`, and the database changes with its URL, without
recompiling:

```toml
[default.databases.db]
url = "sqlite://app.sqlite"   # or "host=localhost user=ergol password=ergol"
```

As any Rocket setting, the URL can also be given by the environment:
`ROCKET_DATABASES='{db={url="sqlite://app.sqlite"}}'`. Use an SQLite file, not `sqlite::memory:`,
which would be a different database for each connection of the pool. The migration commands read
the same URL (see [Migrations](./migrations.md)).

A handler receives a `Connection<Db>`, and passes `&*db` to the queries:

```rust,ignore
{{#include ../../examples/rocket/src/main.rs}}
```

The values loaded from a connection borrow it, so they cannot be returned from a handler: return
the value itself, with `into_inner`. The `rocket_api` example is a JSON API built this way, with
migrations.

With Postgres only, the deadpool-postgres pool of rocket_db_pools works too: enable its
`deadpool_postgres` feature and ergol's `deadpool-postgres-0_13`, and use
`rocket_db_pools::deadpool_postgres::Pool` instead.
