# ergol 2

An async ORM for Postgres and SQLite: `#[ergol]` on a struct gives a table, typed queries, minimal
updates and migrations. The same code runs on both, the backend being chosen at runtime by the URL
(`ergol::connect`). A rewrite of ergol 0.1, whose API and bugs are described in the "What's new in
v2" section of the README.

v2 lives on the `v2` branch; v1 is still on `dev` (read it with `git show dev:<path>`, or in a
worktree), and is only read, never changed.

## Layout

- `ergol/src`: the runtime.
  - `entity.rs`: the `Entity` and `Key` traits implemented by the macro, `insert`, `delete`.
  - `query.rs`: `Column`, `Filter`, `OrderBy`, and the generic handles `Many` (was `Select`),
    `One`, `Update`, and the stream `Rows`.
  - `handles.rs`: the `__handles!` `macro_rules` that generates the per entity handles
    (`user::One`, `user::Many`, `user::Update`) and their `set_<column>` methods.
  - `tracked.rs`: `Tracked<'db, T>`, the loaded value whose `save` sends only what changed.
  - `relation.rs`: `Ref` (`ManyToOne`, `OneToOne`), `JoinTable` for many to many.
  - `schema.rs`: the schema description (`Schema::current()`, collected with `inventory`).
  - `value.rs`: `Value`, what every backend sends and reads, and the text forms SQLite stores.
  - `types.rs`: `SqlType` (column type, conversions to and from `Value`), `IntoOption`, `Json`.
  - `executor.rs`: `Dialect`, and `Executor` (`query`, `execute`, `batch_execute` with `Value`s),
    which every connection, transaction and pooled connection implements.
  - `postgres.rs`: `Value` as `ToSql`/`FromSql`, the tokio-postgres and deadpool executors.
  - `sqlite.rs`: `sqlite::Connection` (rusqlite in a thread per connection) and `Transaction`.
  - `connection.rs`: `connect(url)`, and `Connection`/`Transaction`, an enum of the backends.
  - `rocket.rs`: `rocket::Pool`, a deadpool pool of `Connection`s for rocket_db_pools.
  - `cli/`: the migration commands and `diff`, per dialect.
- `ergol-macros/src`: `model.rs` parses the struct, `entity.rs` generates the code,
  `db_enum.rs`, `naming.rs`.
- `examples/`: `tour` (end to end scenario), `basic`, the ported v1 examples, `rocket`,
  `rocket_api`. `ci/run-examples.sh` runs them all.
- `book/`: the user guide (mdbook, deployed to ergol-rs.github.io from `master`). Its chapters are
  doctests of the `ergol` crate (`mod book` in `lib.rs`): each runnable block hides a setup that
  connects to `DATABASE_URL` in its own schema `book_<name>`. Those blocks are marked
  `standalone_crate`: edition 2024 merges doctests into one binary, where `Schema::current()`
  would hold the structs of every chapter. Update the book with the API.

## Design rules

These were decided on purpose; keep them unless asked otherwise.

- The macro only generates metadata (column names, types, field access); the runtime builds the
  SQL. Boilerplate that does not depend on the struct goes in `handles.rs` or the runtime, not in
  the proc macro.
- Never `SELECT *`: rows are read by position, so queries list their columns. Every identifier
  goes through `quote()`, every value is a parameter.
- The schema comes from the types (`SqlType::column_type()`), resolved by the compiler, never from
  parsing type names. It holds logical types (`schema::Type`), which each dialect renders.
- Every value goes through `Value`, never through the traits of a driver: filters are built before
  the executor, hence the backend, is known, so a value must be sendable to any backend. The
  backends are features (`postgres`, `sqlite`), and stay additive.
- SQLite transactions are `BEGIN IMMEDIATE`: it has no row locks, so the locks of the queries are
  ignored there, and a transaction that loads, modifies and saves cannot fail on a concurrent one.
- SQLite migrations rebuild every changed table (create under another name, copy, drop, rename),
  and `migrate` disables the foreign keys meanwhile and checks them before committing.
- `Tracked<'db, T>` borrows the connection or transaction it was loaded from, so the compiler
  refuses to use it after a commit, rollback or `ROLLBACK TO`. This lifetime is the feature, not
  a problem to work around.
- Nothing touches the database before the final call (`fetch`, `execute`, `first`, `count`,
  `stream`, `delete`). Every query returns `Tracked` values. Setters are `set_<column>` (the prefix
  avoids reading them as filters).
- `stream` paginates by primary key (`WHERE id > last LIMIT n`). Not `query_raw`: a stream on a
  connection that other queries use deadlocks once the rows fill its buffers (measured from
  1000 rows, non deterministic).
- Optional references are `ON DELETE SET NULL`, mandatory ones `CASCADE`. `eq`/`ne` on optional
  columns use `IS [NOT] DISTINCT FROM`.
- Generated code must survive user code: fully qualified paths (`::core::…`, `ergol::…`, a user
  type may be named `Box`), `__`-prefixed parameters in `__handles!` (a column constant of the
  same name would turn a parameter into a pattern), raw identifiers through `naming::name` and
  `naming::ident` (`r#type`, a module named `box`).

## Tests

```sh
DATABASE_URL="host=localhost user=ergol password=ergol" cargo test --all-features
DATABASE_URL=sqlite: cargo test --all-features
cargo test -p ergol --test ui   # compile errors, without features
ci/run-examples.sh              # every example, wipes DATABASE_URL
```

- Database tests fail (not skip) without `DATABASE_URL`, and run on its backend: run them on both.
  Each one works in its own Postgres schema `test_<name>`, or its own SQLite file
  (`tests/common`), so they run in parallel; give a new test a unique name. What differs between
  the backends is tested with a `match common::dialect()`.
- `tests/migrations.rs` applies each migration for real and compares the catalog (the SQL of the
  tables with SQLite) with creating the target schema directly; extend it for any change to
  `cli/diff.rs`.
- `tests/ui` (trybuild) checks what must not compile, including every misuse of `Tracked`. The
  messages depend on the features, hence the run without them. After a change, regenerate with
  `TRYBUILD=overwrite` and read the diff of the `.stderr` files before accepting it. Avoid cases
  whose message quotes the standard library: it differs with or without `rust-src`.
- A new test should be seen failing: break the code it covers once, and check it catches it.
- The ported v1 examples must print exactly what they printed with v1.

## Conventions

- Code and comments in English; comments say why, not what. `cargo fmt`, and no clippy warnings
  (`cargo clippy --workspace --all-targets --all-features -- -D warnings`).
- Minimal Rust version 1.89 (let chains, and what uuid, rusqlite and rocket need), checked by the
  CI with every feature.
- `Cargo.lock` pins `pin-project-lite` to 0.2.16, a yanked version: every later one was yanked or
  younger than the 3 days minimum publish age of the maintainer's Cargo config. Update it when a
  newer one is old enough.
