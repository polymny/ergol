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
//! schema they lead to (`schema.json`) and the SQL to apply and revert them (`up.sql` and
//! `down.sql`). The database is the one of the `DATABASE_URL` variable, or the first
//! `[default.databases.<name>] url` of `Ergol.toml` or `Rocket.toml`.

mod diff;

pub use diff::{Migration, diff};

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use tokio_postgres::{Client, NoTls};

use crate::schema::Schema;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str = "usage: ergol <command>

commands:
    hint       prints the SQL that `save` would write
    save       saves a migration from the last saved schema to the current one
    migrate    applies the saved migrations that the database does not have yet
    delete     drops every table and type of the database
    reset      delete, then migrate
    schema     prints the SQL that creates the current schema";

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
        ["hint"] => print!("{}", pending(&migrations)?.up_sql()),
        ["save"] => save(&migrations)?,
        ["migrate"] => migrate(&mut connect(&url()?).await?, &migrations).await?,
        ["delete"] => delete(&connect(&url()?).await?).await?,
        ["reset"] => {
            let mut db = connect(&url()?).await?;
            delete(&db).await?;
            migrate(&mut db, &migrations).await?;
        }
        ["schema"] => println!("{}", Schema::current().create()),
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
fn pending(migrations: &Path) -> Result<Migration> {
    let last = match saved(migrations)?.last() {
        Some((_, path)) => serde_json::from_str(&fs::read_to_string(path.join("schema.json"))?)?,
        None => Schema::default(),
    };
    Ok(diff(&last, &Schema::current()))
}

fn save(migrations: &Path) -> Result<()> {
    let migration = pending(migrations)?;
    if migration.is_empty() {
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
    fs::write(dir.join("up.sql"), migration.up_sql())?;
    fs::write(dir.join("down.sql"), migration.down_sql())?;

    println!("saved {}", dir.display());
    for todo in migration.todos() {
        println!("needs editing: {todo}");
    }
    Ok(())
}

async fn migrate(db: &mut Client, migrations: &Path) -> Result<()> {
    db.batch_execute(
        "CREATE TABLE IF NOT EXISTS ergol_migrations (
            version INTEGER PRIMARY KEY,
            applied_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now()
        )",
    )
    .await?;
    let current: Option<i32> = db
        .query_one("SELECT MAX(version) FROM ergol_migrations", &[])
        .await?
        .get(0);

    for (version, path) in saved(migrations)? {
        let version = version as i32;
        if current.is_some_and(|c| version <= c) {
            continue;
        }
        println!("applying {}", path.display());
        let up = fs::read_to_string(path.join("up.sql"))?;
        let transaction = db.transaction().await?;
        transaction.batch_execute(&up).await?;
        transaction
            .execute(
                "INSERT INTO ergol_migrations (version) VALUES ($1)",
                &[&version],
            )
            .await?;
        transaction.commit().await?;
    }
    Ok(())
}

async fn delete(db: &Client) -> Result<()> {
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

async fn connect(url: &str) -> Result<Client> {
    let (client, connection) = tokio_postgres::connect(url, NoTls).await?;
    tokio::spawn(async move {
        if let Err(e) = connection.await {
            eprintln!("connection error: {e}");
        }
    });
    Ok(client)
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
