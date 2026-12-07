//! Computes the SQL that migrates a database from one schema to another.

use crate::Dialect;
use crate::query::quote;
use crate::schema::{Column, ColumnType, Enum, Schema, Table, Type};

/// The SQL to apply a migration (`up`) and to revert it (`down`).
#[derive(Debug, Default, PartialEq)]
pub struct Migration {
    /// The statements that apply the migration, in order.
    pub up: Vec<String>,
    /// The statements that revert it, in order.
    pub down: Vec<String>,
}

impl Migration {
    /// Whether the schemas are the same.
    pub fn is_empty(&self) -> bool {
        self.up.is_empty()
    }

    /// Records a change and how to revert it. Reverts run in the opposite order.
    fn push(&mut self, up: String, down: String) {
        self.up.push(up);
        self.down.insert(0, down);
    }

    /// The SQL script that applies the migration.
    pub fn up_sql(&self) -> String {
        to_sql(&self.up)
    }

    /// The SQL script that reverts the migration.
    pub fn down_sql(&self) -> String {
        to_sql(&self.down)
    }

    /// The statements that need to be completed by hand.
    pub fn todos(&self) -> impl Iterator<Item = &String> {
        self.up
            .iter()
            .chain(&self.down)
            .filter(|s| s.contains("TODO"))
    }
}

fn to_sql(statements: &[String]) -> String {
    statements
        .iter()
        .map(|s| format!("{s}\n"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The migration from the `old` schema to the `new` one, in `dialect`.
///
/// SQLite can barely alter a table: a table that changed is rebuilt (created under another name,
/// filled from the old one, which is dropped, then renamed), with its foreign keys disabled, as
/// `migrate` does.
pub fn diff(old: &Schema, new: &Schema, dialect: Dialect) -> Migration {
    let mut m = Migration::default();

    if dialect == Dialect::Postgres {
        for e in &new.enums {
            match old.enums.iter().find(|o| o.name == e.name) {
                None => m.push(create(e, dialect), drop(e, dialect)),
                Some(o) => diff_enum(&mut m, o, e),
            }
        }
    }

    for t in &new.tables {
        match old.tables.iter().find(|o| o.name == t.name) {
            None => m.push(t.create(dialect), t.drop()),
            Some(o) if dialect == Dialect::Postgres => diff_table(&mut m, o, t),
            Some(o) if o != t => m.push(rebuild(o, t), rebuild(t, o)),
            Some(_) => (),
        }
    }

    for t in old
        .tables
        .iter()
        .rev()
        .filter(|t| !new.tables.iter().any(|n| n.name == t.name))
    {
        m.push(t.drop(), t.create(dialect));
    }

    if dialect == Dialect::Postgres {
        for e in old
            .enums
            .iter()
            .filter(|e| !new.enums.iter().any(|n| n.name == e.name))
        {
            m.push(drop(e, dialect), create(e, dialect));
        }
    }

    m
}

fn create(e: &Enum, dialect: Dialect) -> String {
    e.create(dialect).expect("an enum type")
}

fn drop(e: &Enum, dialect: Dialect) -> String {
    e.drop(dialect).expect("an enum type")
}

/// Rebuilds the SQLite table `old` as `new`, keeping the values of the columns they share.
fn rebuild(old: &Table, new: &Table) -> String {
    let temporary = Table {
        name: format!("__ergol_new_{}", new.name),
        ..new.clone()
    };
    let (mut columns, mut values) = (vec![], vec![]);
    for c in &new.columns {
        let value = match old.columns.iter().any(|o| o.name == c.name) {
            true => quote(&c.name),
            false if c.ty.nullable || c.ty.generated => continue,
            false => "/* TODO: value for the existing rows */".to_owned(),
        };
        columns.push(quote(&c.name));
        values.push(value);
    }
    [
        temporary.create(Dialect::Sqlite),
        format!(
            "INSERT INTO {} ({}) SELECT {} FROM {};",
            quote(&temporary.name),
            columns.join(", "),
            values.join(", "),
            quote(&old.name)
        ),
        old.drop(),
        format!(
            "ALTER TABLE {} RENAME TO {};",
            quote(&temporary.name),
            quote(&new.name)
        ),
    ]
    .join("\n")
}

fn diff_enum(m: &mut Migration, old: &Enum, new: &Enum) {
    let name = quote(&new.name);
    let cannot_remove = |v: &str| {
        format!(
            "-- TODO: Postgres cannot remove the value '{v}' from the enum {name}, recreate the type by hand."
        )
    };
    for v in new.variants.iter().filter(|v| !old.variants.contains(v)) {
        m.push(
            format!("ALTER TYPE {name} ADD VALUE '{v}';"),
            cannot_remove(v),
        );
    }
    for v in old.variants.iter().filter(|v| !new.variants.contains(v)) {
        m.push(
            cannot_remove(v),
            format!("ALTER TYPE {name} ADD VALUE '{v}';"),
        );
    }
}

fn diff_table(m: &mut Migration, old: &Table, new: &Table) {
    let table = quote(&new.name);
    let alter = |change: String| format!("ALTER TABLE {table} {change};");

    for c in &new.columns {
        match old.columns.iter().find(|o| o.name == c.name) {
            None => m.push(
                alter(add_column(c)),
                alter(format!("DROP COLUMN {}", quote(&c.name))),
            ),
            Some(o) if o.ty != c.ty => diff_column(m, &new.name, &c.name, &o.ty, &c.ty),
            Some(_) => (),
        }
    }

    for c in old
        .columns
        .iter()
        .filter(|c| !new.columns.iter().any(|n| n.name == c.name))
    {
        m.push(
            alter(format!("DROP COLUMN {}", quote(&c.name))),
            alter(add_column(c)),
        );
    }

    if old.primary_key != new.primary_key {
        let todo = |from: &[String], to: &[String]| {
            format!("-- TODO: change the primary key of {table} from {from:?} to {to:?} by hand.")
        };
        m.push(
            todo(&old.primary_key, &new.primary_key),
            todo(&new.primary_key, &old.primary_key),
        );
    }
}

/// `ADD COLUMN`; a mandatory column needs a value for the rows that already exist.
fn add_column(c: &Column) -> String {
    let default = if !c.ty.nullable && !c.ty.generated {
        " DEFAULT /* TODO: value for the existing rows */"
    } else {
        ""
    };
    format!("ADD COLUMN {}{default}", c.definition(Dialect::Postgres))
}

/// Whether two columns have the same Postgres type: the values of an enum type are migrated with
/// the type, not with its columns.
fn same_type(old: &Type, new: &Type) -> bool {
    match (old, new) {
        (Type::Enum { name: a, .. }, Type::Enum { name: b, .. }) => a == b,
        (a, b) => a == b,
    }
}

fn diff_column(m: &mut Migration, table: &str, column: &str, old: &ColumnType, new: &ColumnType) {
    let alter = |change: String| format!("ALTER TABLE {} {change};", quote(table));
    let alter_column = |change: String| alter(format!("ALTER COLUMN {} {change}", quote(column)));
    let unique = quote(&format!("{table}_{column}_key"));
    let foreign_key = quote(&format!("{table}_{column}_fkey"));

    if !same_type(&old.ty, &new.ty) {
        let set_type = |ty: &Type| {
            let ty = ty.sql(Dialect::Postgres);
            alter_column(format!("TYPE {ty} USING {}::{ty}", quote(column)))
        };
        m.push(set_type(&new.ty), set_type(&old.ty));
    }

    if old.nullable != new.nullable {
        let (drop, set) = (
            alter_column("DROP NOT NULL".into()),
            alter_column("SET NOT NULL".into()),
        );
        if new.nullable {
            m.push(drop, set)
        } else {
            m.push(set, drop)
        }
    }

    if old.unique != new.unique {
        let add = alter(format!(
            "ADD CONSTRAINT {unique} UNIQUE ({})",
            quote(column)
        ));
        let drop = alter(format!("DROP CONSTRAINT {unique}"));
        if new.unique {
            m.push(add, drop)
        } else {
            m.push(drop, add)
        }
    }

    // The action on delete depends on the nullability, see `ColumnType::on_delete`.
    if old.references != new.references || old.references.is_some() && old.nullable != new.nullable
    {
        let add = |ty: &ColumnType| {
            ty.references.as_ref().map(|r| {
                alter(format!(
                    "ADD CONSTRAINT {foreign_key} FOREIGN KEY ({}) REFERENCES {} ({}) ON DELETE {}",
                    quote(column),
                    quote(&r.table),
                    quote(&r.column),
                    ty.on_delete(),
                ))
            })
        };
        let drop = |ty: &ColumnType| {
            ty.references
                .as_ref()
                .map(|_| alter(format!("DROP CONSTRAINT {foreign_key}")))
        };
        let up = [drop(old), add(new)]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("\n");
        let down = [drop(new), add(old)]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("\n");
        m.push(up, down);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(columns: Vec<Column>) -> Schema {
        let id = Column::new("id", ColumnType::new(Type::Integer).generated());
        let columns = std::iter::once(id).chain(columns).collect();
        Schema {
            enums: vec![],
            tables: vec![Table {
                name: "users".into(),
                columns,
                primary_key: vec!["id".into()],
            }],
        }
    }

    #[test]
    fn empty_diff() {
        let schema = table(vec![Column::new("name", ColumnType::new(Type::Text))]);
        for dialect in [Dialect::Postgres, Dialect::Sqlite] {
            assert!(diff(&schema, &schema, dialect).is_empty());
        }
    }

    #[test]
    fn changed_column() {
        let old = table(vec![Column::new("name", ColumnType::new(Type::Text))]);
        let new = table(vec![Column::new(
            "name",
            ColumnType::new(Type::BigInt).nullable().unique(),
        )]);
        let m = diff(&old, &new, Dialect::Postgres);
        assert_eq!(
            m.up,
            [
                r#"ALTER TABLE "users" ALTER COLUMN "name" TYPE BIGINT USING "name"::BIGINT;"#,
                r#"ALTER TABLE "users" ALTER COLUMN "name" DROP NOT NULL;"#,
                r#"ALTER TABLE "users" ADD CONSTRAINT "users_name_key" UNIQUE ("name");"#,
            ]
        );
        assert_eq!(
            m.down,
            [
                r#"ALTER TABLE "users" DROP CONSTRAINT "users_name_key";"#,
                r#"ALTER TABLE "users" ALTER COLUMN "name" SET NOT NULL;"#,
                r#"ALTER TABLE "users" ALTER COLUMN "name" TYPE TEXT USING "name"::TEXT;"#,
            ]
        );
    }

    #[test]
    fn sqlite_rebuilds_the_table() {
        let old = table(vec![Column::new("name", ColumnType::new(Type::Text))]);
        let new = table(vec![
            Column::new("age", ColumnType::new(Type::Integer)),
            Column::new("note", ColumnType::new(Type::Text).nullable()),
        ]);
        let m = diff(&old, &new, Dialect::Sqlite);
        assert_eq!(
            m.up_sql(),
            r#"CREATE TABLE "__ergol_new_users" (
    "id" INTEGER NOT NULL,
    "age" INTEGER NOT NULL,
    "note" TEXT,
    PRIMARY KEY ("id")
);
INSERT INTO "__ergol_new_users" ("id", "age") SELECT "id", /* TODO: value for the existing rows */ FROM "users";
DROP TABLE "users";
ALTER TABLE "__ergol_new_users" RENAME TO "users";
"#
        );
        // Adding `age`, and adding `name` back.
        assert_eq!(m.todos().count(), 2);
        assert!(m.down[0].contains(r#"("id", "name") SELECT "id", /* TODO"#));
    }

    #[test]
    fn added_column_needs_default() {
        let old = table(vec![]);
        let new = table(vec![Column::new("age", ColumnType::new(Type::Integer))]);
        let m = diff(&old, &new, Dialect::Postgres);
        assert_eq!(m.todos().count(), 1);
        assert!(m.up[0].contains("DEFAULT /* TODO"));
    }

    #[test]
    fn enums() {
        let gender = |variants: &[&str]| Enum {
            name: "gender".into(),
            variants: variants.iter().map(|v| v.to_string()).collect(),
        };
        let schema = |e: Enum| {
            let mut s = table(vec![Column::new(
                "gender",
                ColumnType::new(Type::Enum {
                    name: e.name.clone(),
                    variants: e.variants.clone(),
                }),
            )]);
            s.enums.push(e);
            s
        };
        let (old, new) = (schema(gender(&["a", "b"])), schema(gender(&["a", "c"])));

        // Postgres alters the type, not its columns.
        let m = diff(&old, &new, Dialect::Postgres);
        assert_eq!(m.up[0], r#"ALTER TYPE "gender" ADD VALUE 'c';"#);
        assert!(m.up[1].starts_with("-- TODO"));
        assert_eq!(m.up.len(), 2);

        // SQLite rebuilds the tables, whose check lists the values.
        let m = diff(&old, &new, Dialect::Sqlite);
        assert_eq!(m.up.len(), 1);
        assert!(m.up[0].contains(r#""gender" TEXT CHECK ("gender" IN ('a', 'c')) NOT NULL"#));
    }
}
