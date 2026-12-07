//! The migration commands, run on a temporary directory and a schema of the test database.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use ergol::cli::run_in;
use ergol::prelude::*;
use ergol::schema::{Column, ColumnType, Schema, Table, Type};
use ergol::{Connection, Dialect};

#[derive(DbEnum, Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Small,
    Big,
}

#[ergol]
#[derive(Debug)]
pub struct Box {
    #[id]
    pub id: i32,
    pub kind: Kind,
    pub label: Option<String>,
}

#[ergol]
#[derive(Debug)]
pub struct Content {
    #[id]
    pub id: i32,
    pub name: String,
    #[many_to_one(contents)]
    pub r#in: Box,
}

/// A new empty directory for the migrations of the test `name`.
fn directory(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ergol-test-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

async fn run(name: &str, dir: &Path, command: &str) -> Result<(), String> {
    let url = common::url(name);
    run_in(dir, Some(&url), &[command.to_owned()])
        .await
        .map_err(|e| e.to_string())
}

/// The file of the SQL applying a migration on the backend of the tests.
fn up() -> &'static str {
    match common::dialect() {
        Dialect::Postgres => "up.postgres.sql",
        Dialect::Sqlite => "up.sqlite.sql",
    }
}

/// The catalog without the table in which ergol records the applied migrations.
async fn tables(db: &Connection) -> common::Catalog {
    let mut catalog = common::catalog(db).await;
    catalog.columns.retain(|c| c.0 != "ergol_migrations");
    catalog.constraints.retain(|c| c.0 != "ergol_migrations");
    catalog
}

async fn applied(db: &Connection) -> Vec<i32> {
    let rows = common::strings(db, "SELECT version FROM ergol_migrations ORDER BY version").await;
    rows.iter().map(|r| r[0].parse().unwrap()).collect()
}

/// What creating the current schema directly gives.
async fn expected(name: &str) -> common::Catalog {
    tables(&common::db(&format!("{name}_expected")).await).await
}

#[tokio::test]
async fn save_migrate_reset_delete() {
    let name = "cli_flow";
    let dir = directory(name);
    let db = common::empty_db(name).await;

    run(name, &dir, "save").await.unwrap();
    let saved = dir.join("migrations/0000");
    for file in [
        "schema.json",
        "up.postgres.sql",
        "down.postgres.sql",
        "up.sqlite.sql",
        "down.sqlite.sql",
    ] {
        assert!(saved.join(file).is_file(), "{file} was not saved");
    }
    let schema: Schema =
        serde_json::from_str(&fs::read_to_string(saved.join("schema.json")).unwrap()).unwrap();
    assert_eq!(schema, Schema::current());

    // Nothing changed since: nothing saved.
    run(name, &dir, "save").await.unwrap();
    assert!(!dir.join("migrations/0001").exists());

    run(name, &dir, "migrate").await.unwrap();
    assert_eq!(tables(&db).await, expected(name).await);
    assert_eq!(applied(&db).await, [0]);

    // Applied migrations are not applied again.
    run(name, &dir, "migrate").await.unwrap();
    assert_eq!(applied(&db).await, [0]);

    // The schema works.
    let b = Box::create(Kind::Big, None).save(&db).await.unwrap();
    Content::create("socks", &b).save(&db).await.unwrap();

    run(name, &dir, "reset").await.unwrap();
    assert_eq!(tables(&db).await, expected(name).await);
    assert_eq!(Box::select().count(&db).await.unwrap(), 0);

    run(name, &dir, "delete").await.unwrap();
    let catalog = common::catalog(&db).await;
    assert!(
        catalog.columns.is_empty() && catalog.enums.is_empty(),
        "{catalog:#?}"
    );

    assert!(
        run(name, &dir, "unknown")
            .await
            .unwrap_err()
            .contains("usage")
    );
}

/// A project whose first migration was saved from an older version of the structs.
#[tokio::test]
async fn migrate_from_an_older_schema() {
    let name = "cli_older";
    let dir = directory(name);
    let db = common::empty_db(name).await;

    // The older version: no `contents` table, no `label` column, and a table since removed.
    let mut old = Schema::current();
    old.tables.retain(|t| t.name == "boxes");
    old.tables[0].columns.retain(|c| c.name != "label");
    old.tables.push(Table {
        name: "removed".into(),
        columns: vec![Column::new("id", ColumnType::new(Type::Integer))],
        primary_key: vec!["id".into()],
    });
    let first = dir.join("migrations/0000");
    fs::create_dir_all(&first).unwrap();
    fs::write(
        first.join("schema.json"),
        serde_json::to_string(&old).unwrap(),
    )
    .unwrap();
    fs::write(first.join(up()), old.create(common::dialect())).unwrap();
    run(name, &dir, "migrate").await.unwrap();
    db.batch_execute(r#"INSERT INTO "boxes" ("kind") VALUES ('small')"#)
        .await
        .unwrap();

    run(name, &dir, "save").await.unwrap();
    let up = fs::read_to_string(dir.join("migrations/0001").join(up())).unwrap();
    let label = match common::dialect() {
        Dialect::Postgres => r#"ALTER TABLE "boxes" ADD COLUMN "label" TEXT;"#,
        Dialect::Sqlite => r#"ALTER TABLE "__ergol_new_boxes" RENAME TO "boxes";"#,
    };
    assert!(up.contains(label), "{up}");
    assert!(up.contains(r#"DROP TABLE "removed";"#), "{up}");

    run(name, &dir, "migrate").await.unwrap();
    assert_eq!(tables(&db).await, expected(name).await);
    assert_eq!(applied(&db).await, [0, 1]);
    // The existing row was kept.
    assert_eq!(Box::select().count(&db).await.unwrap(), 1);
}

/// A migration that fails is rolled back, and not recorded as applied.
#[tokio::test]
async fn failed_migrations_are_rolled_back() {
    let name = "cli_failure";
    let dir = directory(name);
    let db = common::empty_db(name).await;

    run(name, &dir, "save").await.unwrap();
    let broken = dir.join("migrations/0001");
    fs::create_dir_all(&broken).unwrap();
    fs::write(
        broken.join("schema.json"),
        serde_json::to_string(&Schema::current()).unwrap(),
    )
    .unwrap();
    fs::write(
        broken.join(up()),
        "CREATE TABLE half (id INTEGER);\nTHIS IS NOT SQL;",
    )
    .unwrap();

    assert!(run(name, &dir, "migrate").await.is_err());
    assert_eq!(applied(&db).await, [0]);
    let half = tables(&db).await.columns.iter().any(|c| c.0 == "half");
    assert!(!half, "the failed migration left a table");

    // Fixed, it applies.
    fs::write(broken.join(up()), "CREATE TABLE half (id INTEGER);").unwrap();
    run(name, &dir, "migrate").await.unwrap();
    assert_eq!(applied(&db).await, [0, 1]);
}
