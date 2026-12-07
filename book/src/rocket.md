# Using ergol with Rocket

Ergol works with [Rocket](https://rocket.rs) 0.5 and Postgres through
[rocket_db_pools](https://crates.io/crates/rocket_db_pools) and its deadpool-postgres pool. The
`deadpool-postgres-0_13` feature lets ergol run queries on the connections it hands out:

```toml
[dependencies]
ergol = { version = "0.2", features = ["deadpool-postgres-0_13"] }
rocket = "0.5"
rocket_db_pools = { version = "0.2", features = ["deadpool_postgres"] }
```

The pool is configured in `Rocket.toml`:

```toml
[default.databases.db]
url = "host=localhost user=ergol password=ergol"
```

A handler receives a `Connection<Db>`, and passes `&*db` to the queries:

```rust,ignore
{{#include ../../examples/rocket/src/main.rs}}
```

The values loaded from a connection borrow it, so they cannot be returned from a handler: return
the value itself, with `into_inner`. The `rocket_api` example is a JSON API built this way, with
migrations.
