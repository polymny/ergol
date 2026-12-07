use std::fmt::Debug;

use crate::query::quote;
use crate::schema::{ColumnType, Table};
use crate::{Error, Executor, SqlType, Tracked, Value};

/// A type that can be used as a primary key.
pub trait Key: SqlType + Clone + PartialEq + Debug + Send + Sync + 'static {
    /// The type of the primary key column, including whether the database generates it.
    fn primary_key() -> ColumnType {
        Self::column_type().generated()
    }
}

impl Key for i32 {}

impl Key for i64 {}

#[cfg(feature = "uuid")]
impl Key for uuid::Uuid {}

/// A struct stored in a table. Implemented by `#[ergol]`, not by hand.
pub trait Entity: Sized + Send + Sync + 'static {
    /// The type of the primary key.
    type Id: Key;

    /// The name of the table.
    const TABLE: &'static str;

    /// Every column, primary key first, in the order `from_row` reads them.
    const COLUMNS: &'static [&'static str];

    /// The primary key of the row.
    fn id(&self) -> &Self::Id;

    /// Reads the entity from the next columns of `row`.
    fn from_row(row: &mut std::vec::IntoIter<Value>) -> Result<Self, Error>;

    /// The columns (other than the primary key) whose value differs from `old`, with their new
    /// value.
    fn changes(&self, old: &Self) -> Vec<(&'static str, Value)>;

    /// A copy of the entity, used by [`Tracked`] to remember what was loaded.
    fn snapshot(&self) -> Self;

    /// The table as it should be in the database.
    fn table() -> Table;

    /// The handle generated for one row of the entity (`user::One`), that wraps the generic
    /// [`One`](crate::One) to add a setter per column.
    type One: From<crate::One<Self>>;
    /// The handle generated for the rows of the entity (`user::Many`), that wraps the generic
    /// [`Many`](crate::Many) to add a setter per column.
    type Many: From<crate::Many<Self>>;

    /// Every row.
    fn select() -> Self::Many {
        crate::Many::new().into()
    }
}

/// The columns of `E`, qualified by its table, as they appear after a `SELECT`.
pub(crate) fn select_list<E: Entity>() -> String {
    let columns = E::COLUMNS
        .iter()
        .map(|c| format!("{}.{}", quote(E::TABLE), quote(c)));
    columns.collect::<Vec<_>>().join(", ")
}

pub(crate) fn primary_key<E: Entity>() -> &'static str {
    E::COLUMNS[0]
}

/// Reads the rows of a query as entities.
pub(crate) fn read<'db, E: Entity, X: ?Sized>(
    rows: Vec<Vec<Value>>,
    db: &'db X,
) -> Result<Vec<Tracked<'db, E>>, Error> {
    rows.into_iter()
        .map(|row| Ok(Tracked::new(E::from_row(&mut row.into_iter())?, db)))
        .collect()
}

/// Inserts a row, letting the database fill the columns that are not given (the primary key).
pub async fn insert<'db, E: Entity>(
    columns: &[&str],
    values: Vec<Value>,
    db: &'db impl Executor,
) -> Result<Tracked<'db, E>, Error> {
    let dialect = db.dialect();
    let query = if columns.is_empty() {
        format!(
            "INSERT INTO {} DEFAULT VALUES RETURNING {}",
            quote(E::TABLE),
            select_list::<E>()
        )
    } else {
        let names = columns.iter().map(|c| quote(c)).collect::<Vec<_>>();
        let placeholders = (1..=values.len())
            .map(|i| dialect.param(i))
            .collect::<Vec<_>>();
        format!(
            "INSERT INTO {} ({}) VALUES ({}) RETURNING {}",
            quote(E::TABLE),
            names.join(", "),
            placeholders.join(", "),
            select_list::<E>(),
        )
    };
    read(db.query(&query, values).await?, db)?
        .pop()
        .ok_or(Error::NotFound)
}

/// Deletes the row with primary key `id`.
pub async fn delete<E: Entity>(id: &E::Id, db: &impl Executor) -> Result<(), Error> {
    let query = format!(
        "DELETE FROM {} WHERE {} = {}",
        quote(E::TABLE),
        quote(primary_key::<E>()),
        db.dialect().param(1),
    );
    match db.execute(&query, vec![id.to_value()]).await? {
        0 => Err(Error::NotFound),
        _ => Ok(()),
    }
}
