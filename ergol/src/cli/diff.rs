//! Computes the SQL that migrates a database from one schema to another.

use crate::query::quote;
use crate::schema::{Column, ColumnType, Enum, Schema, Table};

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

/// The migration from the `old` schema to the `new` one.
pub fn diff(old: &Schema, new: &Schema) -> Migration {
    let mut m = Migration::default();

    for e in &new.enums {
        match old.enums.iter().find(|o| o.name == e.name) {
            None => m.push(e.create(), e.drop()),
            Some(o) => diff_enum(&mut m, o, e),
        }
    }

    for t in &new.tables {
        match old.tables.iter().find(|o| o.name == t.name) {
            None => m.push(t.create(), t.drop()),
            Some(o) => diff_table(&mut m, o, t),
        }
    }

    for t in old
        .tables
        .iter()
        .rev()
        .filter(|t| !new.tables.iter().any(|n| n.name == t.name))
    {
        m.push(t.drop(), t.create());
    }

    for e in old
        .enums
        .iter()
        .filter(|e| !new.enums.iter().any(|n| n.name == e.name))
    {
        m.push(e.drop(), e.create());
    }

    m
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
    let needs_default =
        !c.ty.nullable && !c.ty.sql.contains("DEFAULT") && !c.ty.sql.contains("IDENTITY");
    let default = if needs_default {
        " DEFAULT /* TODO: value for the existing rows */"
    } else {
        ""
    };
    format!("ADD COLUMN {}{default}", c.definition())
}

fn diff_column(m: &mut Migration, table: &str, column: &str, old: &ColumnType, new: &ColumnType) {
    let alter = |change: String| format!("ALTER TABLE {} {change};", quote(table));
    let alter_column = |change: String| alter(format!("ALTER COLUMN {} {change}", quote(column)));
    let unique = quote(&format!("{table}_{column}_key"));
    let foreign_key = quote(&format!("{table}_{column}_fkey"));

    if base_type(&old.sql) != base_type(&new.sql) {
        let set_type = |sql: &str| {
            let ty = base_type(sql);
            alter_column(format!("TYPE {ty} USING {}::{ty}", quote(column)))
        };
        m.push(set_type(&new.sql), set_type(&old.sql));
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

/// The type without how it is generated: `BIGINT GENERATED BY DEFAULT AS IDENTITY` → `BIGINT`.
fn base_type(sql: &str) -> &str {
    [" GENERATED ", " DEFAULT "]
        .iter()
        .filter_map(|s| sql.find(s))
        .min()
        .map_or(sql, |i| &sql[..i])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(columns: Vec<Column>) -> Schema {
        let id = Column::new(
            "id",
            ColumnType::new("INTEGER GENERATED BY DEFAULT AS IDENTITY"),
        );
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
        let schema = table(vec![Column::new("name", ColumnType::new("TEXT"))]);
        assert!(diff(&schema, &schema).is_empty());
    }

    #[test]
    fn changed_column() {
        let old = table(vec![Column::new("name", ColumnType::new("TEXT"))]);
        let new = table(vec![Column::new(
            "name",
            ColumnType::new("BIGINT").nullable().unique(),
        )]);
        let m = diff(&old, &new);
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
    fn added_column_needs_default() {
        let old = table(vec![]);
        let new = table(vec![Column::new("age", ColumnType::new("INTEGER"))]);
        let m = diff(&old, &new);
        assert_eq!(m.todos().count(), 1);
        assert!(m.up[0].contains("DEFAULT /* TODO"));
    }

    #[test]
    fn removed_variant_is_a_todo() {
        let e = |variants: &[&str]| Schema {
            enums: vec![Enum {
                name: "gender".into(),
                variants: variants.iter().map(|v| v.to_string()).collect(),
            }],
            tables: vec![],
        };
        let m = diff(&e(&["a", "b"]), &e(&["a", "c"]));
        assert_eq!(m.up[0], r#"ALTER TYPE "gender" ADD VALUE 'c';"#);
        assert!(m.up[1].starts_with("-- TODO"));
    }
}
