use std::fmt;
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};

use crate::query::quote;
use crate::{Entity, Error, Executor, SqlType};

/// An entity loaded from the database, that remembers its loaded state.
///
/// It dereferences to the entity, so fields are read and modified as usual; `save` then sends an
/// `UPDATE` of the modified columns only, and nothing at all if nothing changed.
///
/// The row is identified by the primary key it was loaded with: modifying the `#[id]` field has
/// no effect on the database.
///
/// It borrows the connection or transaction it was loaded from, since what it remembers is only
/// true for it: it cannot outlive a transaction (committed, rolled back, or rolled back to a
/// savepoint), and a transaction cannot be started on a connection while it lives. Keep the value
/// with [`into_inner`](Tracked::into_inner) before.
pub struct Tracked<'db, T: Entity> {
    current: T,
    original: T,
    _db: PhantomData<&'db ()>,
}

impl<'db, T: Entity> Tracked<'db, T> {
    /// Tracks `value`, as it is in `db`.
    pub fn new<X: ?Sized>(value: T, _db: &'db X) -> Tracked<'db, T> {
        Tracked {
            original: value.snapshot(),
            current: value,
            _db: PhantomData,
        }
    }

    /// The value, no longer tracked nor tied to the connection.
    pub fn into_inner(self) -> T {
        self.current
    }

    /// The columns modified since the entity was loaded or last saved.
    pub fn changed_columns(&self) -> Vec<&'static str> {
        self.current
            .changes(&self.original)
            .into_iter()
            .map(|(c, _)| c)
            .collect()
    }

    /// Updates the modified columns in the database.
    ///
    /// Returns [`Error::NotFound`] if the row no longer exists.
    pub async fn save(&mut self, db: &impl Executor) -> Result<(), Error> {
        {
            let changes = self.current.changes(&self.original);
            if changes.is_empty() {
                return Ok(());
            }

            let dialect = db.dialect();
            let set = changes
                .iter()
                .enumerate()
                .map(|(i, (column, _))| format!("{} = {}", quote(column), dialect.param(i + 1)));
            let query = format!(
                "UPDATE {} SET {} WHERE {} = {}",
                quote(T::TABLE),
                set.collect::<Vec<_>>().join(", "),
                quote(T::COLUMNS[0]),
                dialect.param(changes.len() + 1),
            );

            let mut params = changes
                .into_iter()
                .map(|(_, value)| value)
                .collect::<Vec<_>>();
            params.push(self.original.id().to_value());

            if db.execute(&query, params).await? == 0 {
                return Err(Error::NotFound);
            }
        }

        self.original = self.current.snapshot();
        Ok(())
    }

    /// Deletes the row from the database.
    pub async fn delete(self, db: &impl Executor) -> Result<(), Error> {
        crate::entity::delete::<T>(self.original.id(), db).await
    }
}

impl<T: Entity> Deref for Tracked<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.current
    }
}

impl<T: Entity> DerefMut for Tracked<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.current
    }
}

impl<T: Entity + fmt::Debug> fmt::Debug for Tracked<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.current.fmt(f)
    }
}

impl<T: Entity + serde::Serialize> serde::Serialize for Tracked<'_, T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.current.serialize(serializer)
    }
}
