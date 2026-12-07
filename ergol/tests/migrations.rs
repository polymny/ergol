//! The schema described by ergol is the one the database creates, and migrations computed by
//! `diff` really migrate: applying `up` to the old schema gives the new one, and `down` gives the
//! old one back.

mod common;

use ergol::cli::diff;
use ergol::prelude::*;
use ergol::schema::{Column, ColumnType, Enum, Reference, Schema, Table, Type};
use ergol::{Dialect, Value};

#[derive(DbEnum, Debug, Clone, Copy, PartialEq)]
pub enum Color {
    Red,
    Green,
}

#[ergol]
#[derive(Debug)]
pub struct Owner {
    #[id]
    pub id: uuid::Uuid,
    #[unique]
    pub email: String,
    pub age: Option<i16>,
}

#[ergol]
#[derive(Debug)]
pub struct Thing {
    #[id]
    pub id: i64,
    pub color: Color,
    pub maybe_color: Option<Color>,
    #[many_to_one(things)]
    pub owner: Owner,
    #[one_to_one(favorite)]
    pub fan: Option<Owner>,
    #[many_to_many(tagged, Color)]
    pub tags: Owner,
}

/// The columns of `Schema::current()` have the types, nullability and constraints it says.
#[tokio::test]
async fn described_schema_is_created_schema() {
    let db = common::db("migrations_described").await;
    let dialect = common::dialect();
    let schema = Schema::current();
    let catalog = common::catalog(&db).await;

    let mut expected = vec![];
    for table in &schema.tables {
        for column in &table.columns {
            let ty = column.ty.ty.sql(dialect);
            let ty = match dialect {
                // Let Postgres canonicalize the type names (INTEGER → integer).
                Dialect::Postgres => {
                    let sql = "SELECT format_type(to_regtype($1), NULL)";
                    let rows = db.query(sql, vec![Value::Text(ty)]).await.unwrap();
                    rows[0][0].clone().into_string().unwrap()
                }
                Dialect::Sqlite => ty,
            };
            expected.push((
                table.name.clone(),
                column.name.clone(),
                ty,
                column.ty.nullable,
            ));
        }
    }
    expected.sort();
    let actual = catalog
        .columns
        .iter()
        .map(|(t, c, ty, n, _)| (t.clone(), c.clone(), ty.clone(), *n))
        .collect::<Vec<_>>();
    assert_eq!(actual, expected);

    let constraints = catalog
        .constraints
        .iter()
        .map(|(t, c)| format!("{t}: {c}"))
        .collect::<Vec<_>>();
    let expected = match dialect {
        Dialect::Postgres => [
            "owners: PRIMARY KEY (id)",
            "owners: UNIQUE (email)",
            "things: FOREIGN KEY (owner) REFERENCES owners(id) ON DELETE CASCADE",
            "things: FOREIGN KEY (fan) REFERENCES owners(id) ON DELETE SET NULL",
            "things: UNIQUE (fan)",
            "things_tags: PRIMARY KEY (thing_id, tag_id)",
            "things_tags: FOREIGN KEY (thing_id) REFERENCES things(id) ON DELETE CASCADE",
            "things_tags: FOREIGN KEY (tag_id) REFERENCES owners(id) ON DELETE CASCADE",
        ],
        // The SQL of the tables, which hold their constraints.
        Dialect::Sqlite => [
            r#""email" TEXT NOT NULL UNIQUE"#,
            r#"PRIMARY KEY ("id")"#,
            r#""owner" TEXT NOT NULL REFERENCES "owners" ("id") ON DELETE CASCADE"#,
            r#""fan" TEXT UNIQUE REFERENCES "owners" ("id") ON DELETE SET NULL"#,
            r#""color" TEXT CHECK ("color" IN ('red', 'green')) NOT NULL"#,
            r#""maybe_color" TEXT CHECK ("maybe_color" IN ('red', 'green')),"#,
            r#"PRIMARY KEY ("thing_id", "tag_id")"#,
            r#""tag_id" TEXT NOT NULL REFERENCES "owners" ("id") ON DELETE CASCADE"#,
        ],
    };
    for expected in expected {
        assert!(
            constraints.iter().any(|c| c.contains(expected)),
            "missing {expected} in {constraints:#?}"
        );
    }
    if dialect == Dialect::Postgres {
        assert_eq!(
            catalog.enums,
            [(
                "color".to_owned(),
                vec!["red".to_owned(), "green".to_owned()]
            )]
        );
    }

    // Drop removes everything.
    db.batch_execute(&schema.drop(dialect)).await.unwrap();
    let catalog = common::catalog(&db).await;
    assert!(catalog.columns.is_empty() && catalog.enums.is_empty());
}

fn column(name: &str, ty: Type) -> Column {
    Column::new(name, ColumnType::new(ty))
}

fn reference(name: &str, table: &str) -> Column {
    let reference = Reference {
        table: table.into(),
        column: "id".into(),
    };
    Column::new(
        name,
        ColumnType {
            references: Some(reference),
            ..ColumnType::new(Type::Integer)
        },
    )
}

fn table(name: &str, columns: Vec<Column>) -> Table {
    let id = Column::new("id", ColumnType::new(Type::Integer).generated());
    Table {
        name: name.into(),
        columns: std::iter::once(id).chain(columns).collect(),
        primary_key: vec!["id".into()],
    }
}

fn schema(enums: Vec<Enum>, tables: Vec<Table>) -> Schema {
    Schema {
        enums,
        tables: ergol::schema::sort_by_dependencies(tables),
    }
}

fn color(variants: &[&str]) -> Enum {
    Enum {
        name: "color".into(),
        variants: variants.iter().map(|v| v.to_string()).collect(),
    }
}

fn color_column(e: &Enum) -> Column {
    column(
        "color",
        Type::Enum {
            name: e.name.clone(),
            variants: e.variants.clone(),
        },
    )
}

/// Runs a migration as `migrate` does: SQLite rebuilds tables with its foreign keys disabled.
async fn run(db: &impl Executor, sql: &str) -> Result<(), ergol::Error> {
    match common::dialect() {
        Dialect::Postgres => db.batch_execute(sql).await,
        Dialect::Sqlite => {
            let sql = format!("PRAGMA foreign_keys = OFF;\n{sql}\nPRAGMA foreign_keys = ON;");
            db.batch_execute(&sql).await
        }
    }
}

/// Applies the migration from `old` to `new` on a database holding `old`, checks that it then
/// holds what creating `new` directly gives, then reverts it and checks that it holds `old` again.
async fn check(name: &str, old: &Schema, new: &Schema) {
    let dialect = common::dialect();
    let migrated = common::empty_db(&format!("{name}_migrated")).await;
    let direct = common::empty_db(&format!("{name}_direct")).await;
    migrated.batch_execute(&old.create(dialect)).await.unwrap();
    direct.batch_execute(&new.create(dialect)).await.unwrap();
    let old_catalog = common::catalog(&migrated).await;
    let new_catalog = common::catalog(&direct).await;

    let migration = diff(old, new, dialect);
    // The tables are empty: mandatory columns need no value for existing rows.
    let todo = |sql: String| {
        sql.replace(" DEFAULT /* TODO: value for the existing rows */", "")
            .replace("/* TODO: value for the existing rows */", "NULL")
    };
    let (up, down) = (todo(migration.up_sql()), todo(migration.down_sql()));

    run(&migrated, &up)
        .await
        .unwrap_or_else(|e| panic!("up failed: {e}\n{up}"));
    assert_eq!(
        common::catalog(&migrated).await,
        new_catalog,
        "after up:\n{up}"
    );
    run(&migrated, &down)
        .await
        .unwrap_or_else(|e| panic!("down failed: {e}\n{down}"));
    assert_eq!(
        common::catalog(&migrated).await,
        old_catalog,
        "after down:\n{down}"
    );

    // Migrating to the same schema does nothing.
    assert!(diff(new, new, dialect).is_empty());
}

#[tokio::test]
async fn from_nothing() {
    let red = color(&["red"]);
    let new = schema(
        vec![red.clone()],
        vec![
            table(
                "posts",
                vec![column("title", Type::Text), reference("author", "users")],
            ),
            table(
                "users",
                vec![
                    Column::new("name", ColumnType::new(Type::Text).unique()),
                    color_column(&red),
                ],
            ),
        ],
    );
    check("migrations_from_nothing", &Schema::default(), &new).await;
}

#[tokio::test]
async fn added_and_dropped_columns() {
    let old = schema(
        vec![],
        vec![table(
            "users",
            vec![column("name", Type::Text), column("old", Type::Text)],
        )],
    );
    let new = schema(
        vec![],
        vec![table(
            "users",
            vec![
                column("name", Type::Text),
                Column::new("nickname", ColumnType::new(Type::Text).nullable()),
                column("age", Type::Integer),
            ],
        )],
    );
    check("migrations_columns", &old, &new).await;
}

#[tokio::test]
async fn changed_columns() {
    let old = schema(
        vec![],
        vec![table(
            "users",
            vec![
                column("count", Type::Integer),
                column("code", Type::Text),
                Column::new("email", ColumnType::new(Type::Text).unique()),
                column("note", Type::Text),
            ],
        )],
    );
    let new = schema(
        vec![],
        vec![table(
            "users",
            vec![
                column("count", Type::BigInt),
                Column::new("code", ColumnType::new(Type::Integer).nullable().unique()),
                column("email", Type::Text),
                Column::new("note", ColumnType::new(Type::Text).nullable()),
            ],
        )],
    );
    check("migrations_changed", &old, &new).await;
}

#[tokio::test]
async fn changed_references() {
    let teams = || table("teams", vec![]);
    let groups = || table("groups", vec![]);
    let old = schema(
        vec![],
        vec![
            teams(),
            groups(),
            table(
                "users",
                vec![
                    reference("team", "teams"),
                    column("group", Type::Integer),
                    reference("boss", "teams"),
                ],
            ),
        ],
    );
    let optional_boss = {
        let mut boss = reference("boss", "teams");
        boss.ty = boss.ty.nullable();
        boss
    };
    let new = schema(
        vec![],
        vec![
            teams(),
            groups(),
            table(
                "users",
                vec![
                    reference("team", "groups"),
                    reference("group", "groups"),
                    optional_boss,
                ],
            ),
        ],
    );
    check("migrations_references", &old, &new).await;
}

#[tokio::test]
async fn added_and_dropped_tables() {
    let users = || table("users", vec![column("name", Type::Text)]);
    let old = schema(
        vec![],
        vec![
            users(),
            table("posts", vec![reference("author", "users")]),
            table("old", vec![]),
        ],
    );
    let new = schema(
        vec![],
        vec![
            users(),
            table(
                "comments",
                vec![
                    reference("author", "users"),
                    reference("reply_to", "comments"),
                ],
            ),
            table(
                "likes",
                vec![reference("comment", "comments"), reference("user", "users")],
            ),
        ],
    );
    check("migrations_tables", &old, &new).await;
}

#[tokio::test]
async fn enums() {
    let colors = color(&["red", "green"]);
    let old = schema(vec![], vec![table("users", vec![])]);
    let new = schema(
        vec![colors.clone()],
        vec![table("users", vec![color_column(&colors)])],
    );
    check("migrations_enums", &old, &new).await;

    let (red, blue) = (color(&["red"]), color(&["red", "blue"]));
    let users = |e: &Enum| schema(vec![e.clone()], vec![table("users", vec![color_column(e)])]);
    match common::dialect() {
        // A new value can be added; it cannot be removed, so `down` only says so.
        Dialect::Postgres => {
            let db = common::empty_db("migrations_enum_values").await;
            let (old, new) = (users(&red), users(&blue));
            db.batch_execute(&old.create(Dialect::Postgres))
                .await
                .unwrap();
            let migration = diff(&old, &new, Dialect::Postgres);
            db.batch_execute(&migration.up_sql()).await.unwrap();
            assert_eq!(common::catalog(&db).await.enums[0].1, ["red", "blue"]);
            assert_eq!(migration.todos().count(), 1);
            db.batch_execute(&migration.down_sql()).await.unwrap();
        }
        // The tables using the enum are rebuilt with their new check.
        Dialect::Sqlite => check("migrations_enum_values", &users(&red), &users(&blue)).await,
    }
}
