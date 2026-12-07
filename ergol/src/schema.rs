//! A description of the database, built from the `#[ergol]` structs and `PgEnum` enums that are
//! linked in the binary. It is what migrations are computed from.

use serde::{Deserialize, Serialize};

use crate::query::quote;

/// Everything the database should contain.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Schema {
    /// The `PgEnum` enums, sorted by name.
    pub enums: Vec<Enum>,
    /// Sorted so that a table comes after the tables it references.
    pub tables: Vec<Table>,
}

impl Schema {
    /// The schema of every `#[ergol]` struct and `PgEnum` enum linked in the current binary.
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
    pub fn create(&self) -> String {
        let enums = self.enums.iter().map(Enum::create);
        let tables = self.tables.iter().map(Table::create);
        enums.chain(tables).collect::<Vec<_>>().join("\n")
    }

    /// The SQL that drops the whole schema, if it exists, with what depends on it.
    pub fn drop(&self) -> String {
        let tables = self
            .tables
            .iter()
            .rev()
            .map(|t| format!("DROP TABLE IF EXISTS {} CASCADE;", quote(&t.name)));
        let enums = self
            .enums
            .iter()
            .map(|e| format!("DROP TYPE IF EXISTS {} CASCADE;", quote(&e.name)));
        tables.chain(enums).collect::<Vec<_>>().join("\n")
    }
}

/// A table or an enum, as registered by the generated code.
pub enum Element {
    /// A Postgres enum type.
    Enum(Enum),
    /// A table.
    Table(Table),
}

/// Registers an element of the schema; the generated code submits one per table and enum.
pub struct Registration(pub fn() -> Element);

inventory::collect!(Registration);

/// A Postgres enum type, from a `PgEnum` enum.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Enum {
    /// The name of the type: the enum in snake case.
    pub name: String,
    /// The values of the type: the variants in snake case.
    pub variants: Vec<String>,
}

impl Enum {
    /// The SQL that creates the type.
    pub fn create(&self) -> String {
        let variants = self.variants.iter().map(|v| format!("'{v}'"));
        let variants = variants.collect::<Vec<_>>().join(", ");
        format!("CREATE TYPE {} AS ENUM ({variants});", quote(&self.name))
    }

    /// The SQL that drops the type.
    pub fn drop(&self) -> String {
        format!("DROP TYPE {};", quote(&self.name))
    }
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
    pub fn create(&self) -> String {
        let mut lines = self
            .columns
            .iter()
            .map(Column::definition)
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
    pub fn definition(&self) -> String {
        format!("{} {}", quote(&self.name), self.ty.definition())
    }
}

/// The type of a column, with its constraints.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColumnType {
    /// The SQL type, with its default if it has one (`INTEGER GENERATED BY DEFAULT AS IDENTITY`).
    pub sql: String,
    /// Whether the column accepts `NULL`.
    pub nullable: bool,
    /// Whether the column has a `UNIQUE` constraint.
    pub unique: bool,
    /// The column it references, if it is a foreign key.
    pub references: Option<Reference>,
}

impl ColumnType {
    /// A `NOT NULL` column of type `sql`, without other constraint.
    pub fn new(sql: impl Into<String>) -> ColumnType {
        ColumnType {
            sql: sql.into(),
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

    /// The type with its constraints, as it appears after the name of the column.
    pub fn definition(&self) -> String {
        let mut out = self.sql.clone();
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
