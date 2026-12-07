//! Shared by the database tests. Each test works in its own Postgres schema of the database of
//! `DATABASE_URL`, so they can run in parallel and do not touch anything else.

#![allow(dead_code)]

use ergol::schema::Schema;
use ergol::tokio_postgres::{Client, NoTls};

/// The URL of the test database, connecting to the schema `test_<name>`.
pub fn url(name: &str) -> String {
    let url = std::env::var("DATABASE_URL").expect(
        "these tests need DATABASE_URL, a Postgres database in which they can create schemas",
    );
    let options = format!("-c search_path=test_{name}");
    if url.contains("://") {
        let separator = if url.contains('?') { '&' } else { '?' };
        format!(
            "{url}{separator}options={}",
            options.replace(' ', "%20").replace('=', "%3D")
        )
    } else {
        format!("{url} options='{options}'")
    }
}

/// Another connection to the schema `test_<name>`.
pub async fn connect(name: &str) -> Client {
    let (client, connection) = ergol::tokio_postgres::connect(&url(name), NoTls)
        .await
        .unwrap();
    tokio::spawn(connection);
    client
}

/// A connection to a new empty schema `test_<name>` (dropped first if it exists).
pub async fn empty_db(name: &str) -> Client {
    let client = connect(name).await;
    let schema = format!("test_{name}");
    client
        .batch_execute(&format!(
            r#"DROP SCHEMA IF EXISTS "{schema}" CASCADE; CREATE SCHEMA "{schema}";"#
        ))
        .await
        .unwrap();
    client
}

/// A connection to a new schema `test_<name>` holding the tables of the test binary.
pub async fn db(name: &str) -> Client {
    let client = empty_db(name).await;
    client
        .batch_execute(&Schema::current().create())
        .await
        .unwrap();
    client
}

/// What the current schema of the database contains, in a form that can be compared: whether
/// two schemas were built the same way, or whether a migration gives what was expected.
#[derive(Debug, PartialEq)]
pub struct Catalog {
    /// Table, column, type, nullable, default (with identity), sorted.
    pub columns: Vec<(String, String, String, bool, String)>,
    /// Table, definition of the constraint (without its name), sorted.
    pub constraints: Vec<(String, String)>,
    /// Name, values in order.
    pub enums: Vec<(String, Vec<String>)>,
}

pub async fn catalog(db: &Client) -> Catalog {
    let columns = db
        .query(
            "SELECT c.relname::text, a.attname::text, format_type(a.atttypid, a.atttypmod), NOT a.attnotnull,
                    COALESCE(pg_get_expr(d.adbin, d.adrelid), '') || a.attidentity::text
             FROM pg_attribute a
             JOIN pg_class c ON c.oid = a.attrelid
             LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum
             WHERE c.relnamespace = current_schema()::regnamespace AND c.relkind = 'r'
               AND a.attnum > 0 AND NOT a.attisdropped
             ORDER BY 1, 2",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4)))
        .collect();
    let constraints = db
        .query(
            "SELECT conrelid::regclass::text, pg_get_constraintdef(oid) FROM pg_constraint
             WHERE connamespace = current_schema()::regnamespace ORDER BY 1, 2",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    let enums = db
        .query(
            "SELECT t.typname::text, array_agg(e.enumlabel::text ORDER BY e.enumsortorder)
             FROM pg_type t JOIN pg_enum e ON e.enumtypid = t.oid
             WHERE t.typnamespace = current_schema()::regnamespace GROUP BY 1 ORDER BY 1",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    Catalog {
        columns,
        constraints,
        enums,
    }
}
