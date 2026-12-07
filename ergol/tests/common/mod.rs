//! Shared by the database tests, which run on the backend of `DATABASE_URL`:
//!
//! - a Postgres URL: each test works in its own schema `test_<name>` of the database;
//! - `sqlite:` (whatever follows): each test works in its own file `ergol-test-<name>.sqlite`
//!   of the temporary directory.
//!
//! Either way the tests can run in parallel and do not touch anything else.

#![allow(dead_code)]

use ergol::schema::Schema;
use ergol::{Connection, Dialect, Executor, Value};

fn database_url() -> String {
    std::env::var("DATABASE_URL").expect(
        "these tests need DATABASE_URL: a Postgres database in which they can create schemas, \
         or `sqlite:` to run them on SQLite files",
    )
}

/// The backend the tests run on.
pub fn dialect() -> Dialect {
    match database_url().starts_with("sqlite:") {
        true => Dialect::Sqlite,
        false => Dialect::Postgres,
    }
}

/// The URL of the test database `name`.
pub fn url(name: &str) -> String {
    let url = database_url();
    if dialect() == Dialect::Sqlite {
        let path = std::env::temp_dir().join(format!("ergol-test-{name}.sqlite"));
        return format!("sqlite:{}", path.display());
    }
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

/// Another connection to the test database `name`.
pub async fn connect(name: &str) -> Connection {
    ergol::connect(&url(name)).await.unwrap()
}

/// A connection to a new empty test database `name` (emptied first if it exists).
pub async fn empty_db(name: &str) -> Connection {
    if dialect() == Dialect::Sqlite {
        let path = url(name)["sqlite:".len()..].to_owned();
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let _ = std::fs::remove_file(format!("{path}{suffix}"));
        }
        return connect(name).await;
    }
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

/// A connection to a new test database `name` holding the tables of the test binary.
pub async fn db(name: &str) -> Connection {
    let client = empty_db(name).await;
    client
        .batch_execute(&Schema::current().create(dialect()))
        .await
        .unwrap();
    client
}

/// Runs a query whose values are all text or numbers, returned as strings.
pub async fn strings(db: &impl Executor, sql: &str) -> Vec<Vec<String>> {
    let rows = db.query(sql, vec![]).await.unwrap();
    rows.into_iter()
        .map(|row| {
            row.into_iter()
                .map(|v| match v {
                    Value::Text(s) => s,
                    Value::Bool(b) => b.to_string(),
                    Value::Null => String::new(),
                    v => v.into_i64().unwrap().to_string(),
                })
                .collect()
        })
        .collect()
}

/// What the current schema of the database contains, in a form that can be compared: whether
/// two schemas were built the same way, or whether a migration gives what was expected.
#[derive(Debug, PartialEq)]
pub struct Catalog {
    /// Table, column, type, nullable, default (with identity), sorted.
    pub columns: Vec<(String, String, String, bool, String)>,
    /// Table, definition of the constraint (without its name), sorted. With SQLite, which only
    /// gives the constraints in the SQL of the table, the SQL of the table.
    pub constraints: Vec<(String, String)>,
    /// Name, values in order (Postgres only).
    pub enums: Vec<(String, Vec<String>)>,
}

pub async fn catalog(db: &impl Executor) -> Catalog {
    let (columns, constraints, enums) = match db.dialect() {
        Dialect::Postgres => (
            "SELECT c.relname::text, a.attname::text, format_type(a.atttypid, a.atttypmod),
                    (NOT a.attnotnull)::text,
                    COALESCE(pg_get_expr(d.adbin, d.adrelid), '') || a.attidentity::text
             FROM pg_attribute a
             JOIN pg_class c ON c.oid = a.attrelid
             LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum
             WHERE c.relnamespace = current_schema()::regnamespace AND c.relkind = 'r'
               AND a.attnum > 0 AND NOT a.attisdropped
             ORDER BY 1, 2",
            "SELECT conrelid::regclass::text, pg_get_constraintdef(oid) FROM pg_constraint
             WHERE connamespace = current_schema()::regnamespace ORDER BY 1, 2",
            "SELECT t.typname::text, string_agg(e.enumlabel::text, ',' ORDER BY e.enumsortorder)
             FROM pg_type t JOIN pg_enum e ON e.enumtypid = t.oid
             WHERE t.typnamespace = current_schema()::regnamespace GROUP BY 1 ORDER BY 1",
        ),
        Dialect::Sqlite => (
            "SELECT m.name, p.name, p.type, CASE WHEN p.\"notnull\" THEN 'false' ELSE 'true' END,
                    COALESCE(p.dflt_value, '')
             FROM sqlite_master m JOIN pragma_table_info(m.name) p
             WHERE m.type = 'table' AND m.name NOT LIKE 'sqlite_%'
             ORDER BY 1, 2",
            "SELECT name, sql FROM sqlite_master
             WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY 1",
            "SELECT 1 WHERE FALSE",
        ),
    };
    let columns = strings(db, columns).await.into_iter().map(|r| {
        let [t, c, ty, nullable, default] = <[String; 5]>::try_from(r).unwrap();
        (t, c, ty, nullable == "true", default)
    });
    let constraints = strings(db, constraints).await.into_iter().map(|r| {
        let [t, c] = <[String; 2]>::try_from(r).unwrap();
        (t, c)
    });
    let enums = strings(db, enums).await.into_iter().map(|r| {
        let [name, values] = <[String; 2]>::try_from(r).unwrap();
        (name, values.split(',').map(str::to_owned).collect())
    });
    Catalog {
        columns: columns.collect(),
        constraints: constraints.collect(),
        enums: enums.collect(),
    }
}

/// Whether `result` is an error of the database (a constraint violation, a lock...).
pub fn database_error<T>(result: &Result<T, ergol::Error>) -> bool {
    match result {
        #[cfg(feature = "postgres")]
        Err(ergol::Error::Postgres(_)) => true,
        #[cfg(feature = "sqlite")]
        Err(ergol::Error::Sqlite(_)) => true,
        _ => false,
    }
}
