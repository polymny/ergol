//! Migration commands.
//!
//! The schema is read from the `#[ergol]` structs linked in the binary, so the commands run from a
//! binary of your crate:
//!
//! ```ignore
//! // src/bin/ergol.rs
//! use my_crate as _; // links the #[ergol] structs of the library
//!
//! fn main() {
//!     ergol::cli::main()
//! }
//! ```
//!
//! and `cargo run --bin ergol -- <command>`.
//!
//! Migrations are saved in `migrations/<number>/`, next to the `Cargo.toml` of the crate, as the
//! schema they lead to (`schema.json`) and, for each backend enabled in ergol's features, the SQL
//! to apply and revert them (`up.postgres.sql`, `down.postgres.sql`, `up.sqlite.sql`,
//! `down.sqlite.sql`). The database is the one of the `DATABASE_URL` variable, or the first
//! `[default.databases.<name>] url` of `Ergol.toml` or `Rocket.toml`: a Postgres URL, or
//! `sqlite:<path>` (see [`connect`](crate::connect)).

mod diff;

pub use diff::{Migration, diff};

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use crate::query::quote;
use crate::schema::Schema;
use crate::{Connection, Dialect, Executor, SqlType, Value};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str = "usage: ergol <command>

commands:
    hint       prints the SQL that `save` would write
    save       saves a migration from the last saved schema to the current one
    migrate    applies the saved migrations that the database does not have yet
    delete     drops every table and type of the database
    reset      delete, then migrate
    schema     prints the SQL that creates the current schema";

/// The backends enabled in ergol's features, whose SQL is saved.
fn dialects() -> Vec<Dialect> {
    [
        cfg!(feature = "postgres").then_some(Dialect::Postgres),
        cfg!(feature = "sqlite").then_some(Dialect::Sqlite),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The file of the SQL that applies (`up`) or reverts (`down`) a migration in `dialect`.
fn file(direction: &str, dialect: Dialect) -> String {
    let backend = match dialect {
        Dialect::Postgres => "postgres",
        Dialect::Sqlite => "sqlite",
    };
    format!("{direction}.{backend}.sql")
}

/// Runs the command given on the command line, and exits on error.
pub fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let runtime = tokio::runtime::Runtime::new().expect("cannot start the tokio runtime");
    if let Err(e) = runtime.block_on(run(&args)) {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

/// Runs a command in the directory of the crate (when run by cargo, the current directory
/// otherwise).
pub async fn run(args: &[String]) -> Result<()> {
    run_in(&project_dir(), None, args).await
}

/// Runs a command with the migrations of `dir`, on `database_url` if given (otherwise the one of
/// `DATABASE_URL`, `Ergol.toml` or `Rocket.toml`).
pub async fn run_in(dir: &Path, database_url: Option<&str>, args: &[String]) -> Result<()> {
    let migrations = dir.join("migrations");
    let url = || database_url.map_or_else(|| self::database_url(dir), |url| Ok(url.to_owned()));

    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["hint"] => {
            for dialect in dialects() {
                println!("-- {}", file("up", dialect));
                print!("{}", pending(&migrations, dialect)?.up_sql());
            }
        }
        ["save"] => save(&migrations)?,
        ["migrate"] => migrate(&mut connect(&url()?).await?, &migrations).await?,
        ["delete"] => delete(&connect(&url()?).await?).await?,
        ["reset"] => {
            let mut db = connect(&url()?).await?;
            delete(&db).await?;
            migrate(&mut db, &migrations).await?;
        }
        ["schema"] => {
            for dialect in dialects() {
                println!("-- {dialect:?}\n{}", Schema::current().create(dialect));
            }
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

/// The directory of the crate when run by cargo, the current directory otherwise.
fn project_dir() -> PathBuf {
    std::env::var_os("CARGO_MANIFEST_DIR").map_or_else(|| PathBuf::from("."), PathBuf::from)
}

/// The saved migrations, in order.
fn saved(migrations: &Path) -> Result<Vec<(u32, PathBuf)>> {
    if !migrations.is_dir() {
        return Ok(vec![]);
    }
    let mut saved = vec![];
    for entry in fs::read_dir(migrations)? {
        let path = entry?.path();
        if let Some(version) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.parse().ok())
        {
            saved.push((version, path));
        }
    }
    saved.sort();
    Ok(saved)
}

/// The migration from the last saved schema to the current one.
fn pending(migrations: &Path, dialect: Dialect) -> Result<Migration> {
    let last = match saved(migrations)?.last() {
        Some((_, path)) => serde_json::from_str(&fs::read_to_string(path.join("schema.json"))?)?,
        None => Schema::default(),
    };
    Ok(diff(&last, &Schema::current(), dialect))
}

fn save(migrations: &Path) -> Result<()> {
    let pending = dialects()
        .into_iter()
        .map(|d| Ok((d, pending(migrations, d)?)))
        .collect::<Result<Vec<_>>>()?;
    if pending.iter().all(|(_, m)| m.is_empty()) {
        println!("the schema has not changed since the last migration");
        return Ok(());
    }

    let version = saved(migrations)?.last().map_or(0, |(v, _)| v + 1);
    let dir = migrations.join(format!("{version:04}"));
    fs::create_dir_all(&dir)?;
    fs::write(
        dir.join("schema.json"),
        serde_json::to_string_pretty(&Schema::current())?,
    )?;
    for (dialect, migration) in &pending {
        fs::write(dir.join(file("up", *dialect)), migration.up_sql())?;
        fs::write(dir.join(file("down", *dialect)), migration.down_sql())?;
    }

    println!("saved {}", dir.display());
    for (dialect, migration) in &pending {
        for todo in migration.todos() {
            println!("needs editing in {}: {todo}", file("up/down", *dialect));
        }
    }
    Ok(())
}

async fn migrate(db: &mut Connection, migrations: &Path) -> Result<()> {
    let dialect = db.dialect();
    let applied_at = match dialect {
        Dialect::Postgres => "TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now()",
        Dialect::Sqlite => "TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP",
    };
    db.batch_execute(&format!(
        "CREATE TABLE IF NOT EXISTS ergol_migrations (
            version INTEGER PRIMARY KEY,
            applied_at {applied_at}
        )"
    ))
    .await?;
    let rows = db
        .query("SELECT MAX(version) FROM ergol_migrations", vec![])
        .await?;
    let current =
        Option::<i64>::from_value(rows.into_iter().flatten().next().unwrap_or(Value::Null))?;

    // SQLite rebuilds tables, which other tables may reference: foreign keys are checked at the
    // end of each migration instead (they cannot be disabled in a transaction).
    if dialect == Dialect::Sqlite {
        db.batch_execute("PRAGMA foreign_keys = OFF").await?;
    }
    let result = apply(db, migrations, current).await;
    if dialect == Dialect::Sqlite {
        db.batch_execute("PRAGMA foreign_keys = ON").await?;
    }
    result
}

async fn apply(db: &mut Connection, migrations: &Path, current: Option<i64>) -> Result<()> {
    let dialect = db.dialect();
    for (version, path) in saved(migrations)? {
        if current.is_some_and(|c| i64::from(version) <= c) {
            continue;
        }
        println!("applying {}", path.display());
        let up = path.join(file("up", dialect));
        let up = fs::read_to_string(&up).map_err(|e| {
            format!(
                "cannot read {}: {e} (was it saved with the {dialect:?} backend enabled?)",
                up.display()
            )
        })?;
        let transaction = db.transaction().await?;
        transaction.batch_execute(&up).await?;
        transaction
            .execute(
                &format!(
                    "INSERT INTO ergol_migrations (version) VALUES ({})",
                    dialect.param(1)
                ),
                vec![Value::I32(version as i32)],
            )
            .await?;
        if dialect == Dialect::Sqlite {
            let violations = transaction
                .query("PRAGMA foreign_key_check", vec![])
                .await?;
            if let Some(v) = violations.first() {
                return Err(format!(
                    "{} leaves rows referencing missing rows, the first one: {v:?}",
                    path.display()
                )
                .into());
            }
        }
        transaction.commit().await?;
    }
    Ok(())
}

async fn delete(db: &Connection) -> Result<()> {
    if db.dialect() == Dialect::Sqlite {
        let tables = db
            .query(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
                vec![],
            )
            .await?;
        let mut sql = "PRAGMA foreign_keys = OFF;\n".to_owned();
        for name in tables.into_iter().flatten() {
            sql.push_str(&format!(
                "DROP TABLE IF EXISTS {};\n",
                quote(&name.into_string()?)
            ));
        }
        sql.push_str("PRAGMA foreign_keys = ON;");
        return Ok(db.batch_execute(&sql).await?);
    }
    db.batch_execute(
        "DO $$ DECLARE r RECORD;
        BEGIN
            FOR r IN (SELECT tablename FROM pg_tables WHERE schemaname = current_schema()) LOOP
                EXECUTE 'DROP TABLE IF EXISTS ' || quote_ident(r.tablename) || ' CASCADE';
            END LOOP;
            FOR r IN (
                SELECT t.typname FROM pg_type t JOIN pg_namespace n ON n.oid = t.typnamespace
                WHERE t.typtype = 'e' AND n.nspname = current_schema()
            ) LOOP
                EXECUTE 'DROP TYPE IF EXISTS ' || quote_ident(r.typname) || ' CASCADE';
            END LOOP;
        END $$;",
    )
    .await?;
    Ok(())
}

async fn connect(url: &str) -> Result<Connection> {
    Ok(crate::connect(url).await?)
}

fn database_url(dir: &Path) -> Result<String> {
    if let Ok(url) = std::env::var("DATABASE_URL") {
        return Ok(url);
    }
    for file in ["Ergol.toml", "Rocket.toml"] {
        let Ok(content) = fs::read_to_string(dir.join(file)) else {
            continue;
        };
        let config: toml::Table = content.parse()?;
        let databases = config
            .get("default")
            .and_then(|d| d.get("databases"))
            .and_then(|d| d.as_table());
        if let Some(url) = databases
            .into_iter()
            .flat_map(|d| d.values())
            .find_map(|d| d.get("url")?.as_str())
        {
            return Ok(url.to_owned());
        }
    }
    Err("no database: set DATABASE_URL, or a [default.databases.<name>] url in Ergol.toml or Rocket.toml".into())
}
