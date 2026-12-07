//! A description of the database, built from the `#[ergol]` structs and `DbEnum` enums that are
//! linked in the binary. It is what migrations are computed from, for every backend.

use serde::{Deserialize, Serialize};

use crate::Dialect;
use crate::query::quote;

/// Everything the database should contain.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Schema {
    /// The `DbEnum` enums, sorted by name.
    pub enums: Vec<Enum>,
    /// Sorted so that a table comes after the tables it references.
    pub tables: Vec<Table>,
}

impl Schema {
    /// The schema of every `#[ergol]` struct and `DbEnum` enum linked in the current binary.
    pub fn current() -> Schema {
        let mut schema = Schema::default();
        for registration in inventory::iter::<Registration> {
            match (registration.0)() {
                Element::Enum(e) => schema.enums.push(e),
                Element::Table(t) => schema.tables.push(t),
            }
        }
        schema.enums.sort_by(|a, b| a.name.cmp(&b.name));
        schema.tables.sort_by(|a, b| a.name.cmp(&b.name));
        schema.tables = sort_by_dependencies(schema.tables);
        schema
    }

    /// The SQL that creates the whole schema in an empty database.
    pub fn create(&self, dialect: Dialect) -> String {
        let enums = self.enums.iter().filter_map(|e| e.create(dialect));
        let tables = self.tables.iter().map(|t| t.create(dialect));
        enums.chain(tables).collect::<Vec<_>>().join("\n")
    }

    /// The SQL that drops the whole schema, if it exists, with what depends on it.
    pub fn drop(&self, dialect: Dialect) -> String {
        let cascade = match dialect {
            Dialect::Postgres => " CASCADE",
            Dialect::Sqlite => "",
        };
        let tables = self
            .tables
            .iter()
            .rev()
            .map(|t| format!("DROP TABLE IF EXISTS {}{cascade};", quote(&t.name)));
        let enums = self
            .enums
            .iter()
            .filter(|_| dialect == Dialect::Postgres)
            .map(|e| format!("DROP TYPE IF EXISTS {} CASCADE;", quote(&e.name)));
        tables.chain(enums).collect::<Vec<_>>().join("\n")
    }
}

/// A table or an enum, as registered by the generated code.
pub enum Element {
    /// An enum type.
    Enum(Enum),
    /// A table.
    Table(Table),
}

/// Registers an element of the schema; the generated code submits one per table and enum.
pub struct Registration(pub fn() -> Element);

inventory::collect!(Registration);

/// An enum type, from a `DbEnum` enum: a Postgres enum type, a `TEXT` column with a `CHECK`
/// constraint in SQLite.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Enum {
    /// The name of the type: the enum in snake case.
    pub name: String,
    /// The values of the type: the variants in snake case.
    pub variants: Vec<String>,
}

impl Enum {
    /// The SQL that creates the type, if the backend has enum types.
    pub fn create(&self, dialect: Dialect) -> Option<String> {
        (dialect == Dialect::Postgres).then(|| {
            format!(
                "CREATE TYPE {} AS ENUM ({});",
                quote(&self.name),
                literals(&self.variants)
            )
        })
    }

    /// The SQL that drops the type, if the backend has enum types.
    pub fn drop(&self, dialect: Dialect) -> Option<String> {
        (dialect == Dialect::Postgres).then(|| format!("DROP TYPE {};", quote(&self.name)))
    }
}

/// `'a', 'b'`.
fn literals(values: &[String]) -> String {
    let values = values
        .iter()
        .map(|v| format!("'{}'", v.replace('\'', "''")));
    values.collect::<Vec<_>>().join(", ")
}

/// A table, from an `#[ergol]` struct or one of its many to many fields.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Table {
    /// The name of the table.
    pub name: String,
    /// The columns, in the order of the struct.
    pub columns: Vec<Column>,
    /// The columns of the primary key: the id, or both references of a join table.
    pub primary_key: Vec<String>,
}

impl Table {
    /// The SQL that creates the table.
    pub fn create(&self, dialect: Dialect) -> String {
        let mut lines = self
            .columns
            .iter()
            .map(|c| c.definition(dialect))
            .collect::<Vec<_>>();
        let primary_key = self
            .primary_key
            .iter()
            .map(|c| quote(c))
            .collect::<Vec<_>>();
        lines.push(format!("PRIMARY KEY ({})", primary_key.join(", ")));
        format!(
            "CREATE TABLE {} (\n    {}\n);",
            quote(&self.name),
            lines.join(",\n    ")
        )
    }

    /// The SQL that drops the table.
    pub fn drop(&self) -> String {
        format!("DROP TABLE {};", quote(&self.name))
    }

    /// The tables this one references.
    pub fn dependencies(&self) -> impl Iterator<Item = &str> {
        self.columns
            .iter()
            .filter_map(|c| c.ty.references.as_ref())
            .map(|r| r.table.as_str())
            .filter(move |t| *t != self.name)
    }
}

/// A column of a table.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Column {
    /// The name of the column.
    pub name: String,
    /// Its type and constraints.
    #[serde(flatten)]
    pub ty: ColumnType,
}

impl Column {
    /// A column named `name`, of type `ty`.
    pub fn new(name: &str, ty: ColumnType) -> Column {
        Column {
            name: name.into(),
            ty,
        }
    }

    /// The column as it appears in a `CREATE TABLE` or an `ADD COLUMN`.
    pub fn definition(&self, dialect: Dialect) -> String {
        format!(
            "{} {}",
            quote(&self.name),
            self.ty.definition(dialect, &self.name)
        )
    }
}

/// The type of the values of a column, whatever the backend.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Type {
    /// `BOOLEAN`.
    Bool,
    /// `SMALLINT`.
    SmallInt,
    /// `INTEGER`.
    Integer,
    /// `BIGINT`.
    BigInt,
    /// `REAL`.
    Real,
    /// `DOUBLE PRECISION`.
    Double,
    /// `TEXT`.
    Text,
    /// `BYTEA`, `BLOB` in SQLite.
    Bytes,
    /// `TIMESTAMP`.
    Timestamp,
    /// `TIMESTAMP WITH TIME ZONE`.
    TimestampTz,
    /// `DATE`.
    Date,
    /// `TIME`.
    Time,
    /// `UUID`.
    Uuid,
    /// `JSONB`.
    Json,
    /// `INET`.
    Inet,
    /// An enum type, from a `DbEnum`.
    Enum {
        /// The name of the type.
        name: String,
        /// Its values.
        variants: Vec<String>,
    },
}

impl Type {
    /// The name of the type in `dialect`. SQLite only has a few storage classes: every integer is
    /// an `INTEGER` (so that an integer primary key is the rowid), and what it stores as text
    /// (see [`Value`](crate::Value)) is a `TEXT`, so that it never converts it to a number.
    pub fn sql(&self, dialect: Dialect) -> String {
        use Type::*;
        let name = match (dialect, self) {
            (_, Bool) => "BOOLEAN",
            (Dialect::Postgres, SmallInt) => "SMALLINT",
            (_, SmallInt | Integer) => "INTEGER",
            (Dialect::Postgres, BigInt) => "BIGINT",
            (Dialect::Sqlite, BigInt) => "INTEGER",
            (Dialect::Postgres, Double) => "DOUBLE PRECISION",
            (_, Real | Double) => "REAL",
            (Dialect::Postgres, Bytes) => "BYTEA",
            (Dialect::Sqlite, Bytes) => "BLOB",
            (Dialect::Sqlite, _) | (_, Text) => "TEXT",
            (Dialect::Postgres, Timestamp) => "TIMESTAMP",
            (Dialect::Postgres, TimestampTz) => "TIMESTAMP WITH TIME ZONE",
            (Dialect::Postgres, Date) => "DATE",
            (Dialect::Postgres, Time) => "TIME",
            (Dialect::Postgres, Uuid) => "UUID",
            (Dialect::Postgres, Json) => "JSONB",
            (Dialect::Postgres, Inet) => "INET",
            (Dialect::Postgres, Enum { name, .. }) => return quote(name),
        };
        name.to_owned()
    }

    /// The default of a primary key of this type that the database generates.
    fn generated(&self, dialect: Dialect) -> &'static str {
        match (dialect, self) {
            (Dialect::Postgres, Type::SmallInt | Type::Integer | Type::BigInt) => {
                " GENERATED BY DEFAULT AS IDENTITY"
            }
            (Dialect::Postgres, Type::Uuid) => " DEFAULT gen_random_uuid()",
            // A version 4 UUID, with its version and variant bits.
            (Dialect::Sqlite, Type::Uuid) => {
                " DEFAULT (lower(hex(randomblob(4)) || '-' || hex(randomblob(2)) || '-4' || \
                 substr(hex(randomblob(2)), 2) || '-' || substr('89ab', 1 + abs(random()) % 4, 1) || \
                 substr(hex(randomblob(2)), 2) || '-' || hex(randomblob(6))))"
            }
            // An `INTEGER` primary key is the rowid, generated by SQLite.
            _ => "",
        }
    }
}

/// The type of a column, with its constraints.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColumnType {
    /// The type of the values.
    #[serde(rename = "type")]
    pub ty: Type,
    /// Whether the database generates the value when inserting (a primary key).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub generated: bool,
    /// Whether the column accepts `NULL`.
    pub nullable: bool,
    /// Whether the column has a `UNIQUE` constraint.
    pub unique: bool,
    /// The column it references, if it is a foreign key.
    pub references: Option<Reference>,
}

impl ColumnType {
    /// A `NOT NULL` column of type `ty`, without other constraint.
    pub fn new(ty: Type) -> ColumnType {
        ColumnType {
            ty,
            generated: false,
            nullable: false,
            unique: false,
            references: None,
        }
    }

    /// The same type, accepting `NULL`.
    pub fn nullable(self) -> ColumnType {
        ColumnType {
            nullable: true,
            ..self
        }
    }

    /// The same type, generated by the database when inserting.
    pub fn generated(self) -> ColumnType {
        ColumnType {
            generated: true,
            ..self
        }
    }

    /// The same type, with a `UNIQUE` constraint.
    pub fn unique(self) -> ColumnType {
        ColumnType {
            unique: true,
            ..self
        }
    }

    /// What a reference does when the referenced row is deleted: an optional reference is
    /// cleared, a mandatory one deletes its row.
    pub fn on_delete(&self) -> &'static str {
        if self.nullable { "SET NULL" } else { "CASCADE" }
    }

    /// The type with its constraints, as it appears after the name of the column `column`.
    pub fn definition(&self, dialect: Dialect, column: &str) -> String {
        let mut out = self.ty.sql(dialect);
        if self.generated {
            out.push_str(self.ty.generated(dialect));
        }
        if let (Dialect::Sqlite, Type::Enum { variants, .. }) = (dialect, &self.ty) {
            out.push_str(&format!(
                " CHECK ({} IN ({}))",
                quote(column),
                literals(variants)
            ));
        }
        if !self.nullable {
            out.push_str(" NOT NULL");
        }
        if self.unique {
            out.push_str(" UNIQUE");
        }
        if let Some(r) = &self.references {
            out.push_str(&format!(
                " REFERENCES {} ({}) ON DELETE {}",
                quote(&r.table),
                quote(&r.column),
                self.on_delete()
            ));
        }
        out
    }
}

/// The target of a foreign key.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reference {
    /// The referenced table.
    pub table: String,
    /// The referenced column, the primary key of the table.
    pub column: String,
}

/// Puts every table after the tables it references. Cycles are left in their original order.
pub fn sort_by_dependencies(mut tables: Vec<Table>) -> Vec<Table> {
    let mut sorted: Vec<Table> = Vec::with_capacity(tables.len());
    while !tables.is_empty() {
        let ready = tables.iter().position(|t| {
            t.dependencies()
                .all(|d| sorted.iter().any(|s| s.name == d) || !tables.iter().any(|o| o.name == d))
        });
        sorted.push(tables.remove(ready.unwrap_or(0)));
    }
    sorted
}
