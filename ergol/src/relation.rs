use std::error::Error as StdError;
use std::fmt;

use bytes::BytesMut;
use tokio_postgres::GenericClient;
use tokio_postgres::types::{FromSql, IsNull, ToSql, Type, to_sql_checked};

use crate::query::quote;
use crate::schema::{ColumnType, Reference};
use crate::{Entity, Error, Executor, SqlType, Tracked};

/// A foreign key to a `T`. Fields marked `#[many_to_one]` or `#[one_to_one]` get this type.
pub struct Ref<T: Entity, const UNIQUE: bool> {
    id: T::Id,
}

/// A foreign key to a `T`, that many rows can share.
pub type ManyToOne<T> = Ref<T, false>;

/// A foreign key to a `T`, that is unique in its table.
pub type OneToOne<T> = Ref<T, true>;

impl<T: Entity, const UNIQUE: bool> Ref<T, UNIQUE> {
    /// A reference to the row of `T` with primary key `id`.
    pub fn new(id: T::Id) -> Self {
        Ref { id }
    }

    /// The primary key of the referenced row.
    pub fn id(&self) -> &T::Id {
        &self.id
    }

    /// The referenced row, to fetch or update it.
    pub fn row(&self) -> T::One {
        crate::One::with_id(self.id.clone()).into()
    }

    /// Fetches the referenced row; `None` if it was deleted.
    pub async fn fetch<'db>(
        &self,
        db: &'db impl Executor,
    ) -> Result<Option<Tracked<'db, T>>, Error> {
        crate::One::with_id(self.id.clone()).fetch(db).await
    }
}

impl<T: Entity, const UNIQUE: bool> From<&T> for Ref<T, UNIQUE> {
    fn from(target: &T) -> Self {
        Ref::new(target.id().clone())
    }
}

impl<T: Entity, const UNIQUE: bool> From<&Tracked<'_, T>> for Ref<T, UNIQUE> {
    fn from(target: &Tracked<'_, T>) -> Self {
        Ref::new(target.id().clone())
    }
}

impl<T: Entity, const UNIQUE: bool> crate::IntoOption<Ref<T, UNIQUE>> for &T {
    fn into_option(self) -> Option<Ref<T, UNIQUE>> {
        Some(self.into())
    }
}

impl<T: Entity, const UNIQUE: bool> crate::IntoOption<Ref<T, UNIQUE>> for &Tracked<'_, T> {
    fn into_option(self) -> Option<Ref<T, UNIQUE>> {
        Some(self.into())
    }
}

impl<T: Entity, const UNIQUE: bool> Clone for Ref<T, UNIQUE> {
    fn clone(&self) -> Self {
        Ref::new(self.id.clone())
    }
}

impl<T: Entity, const UNIQUE: bool> PartialEq for Ref<T, UNIQUE> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl<T: Entity, const UNIQUE: bool> fmt::Debug for Ref<T, UNIQUE> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Ref<{}>({:?})", T::TABLE, self.id)
    }
}

impl<T: Entity, const UNIQUE: bool> SqlType for Ref<T, UNIQUE> {
    fn column_type() -> ColumnType {
        let ty = ColumnType {
            references: Some(Reference {
                table: T::TABLE.into(),
                column: T::COLUMNS[0].into(),
            }),
            ..T::Id::column_type()
        };
        if UNIQUE { ty.unique() } else { ty }
    }
}

impl<T: Entity, const UNIQUE: bool> ToSql for Ref<T, UNIQUE> {
    fn to_sql(
        &self,
        ty: &Type,
        out: &mut BytesMut,
    ) -> Result<IsNull, Box<dyn StdError + Sync + Send>> {
        self.id.to_sql(ty, out)
    }

    fn accepts(ty: &Type) -> bool {
        <T::Id as ToSql>::accepts(ty)
    }

    to_sql_checked!();
}

impl<'a, T: Entity, const UNIQUE: bool> FromSql<'a> for Ref<T, UNIQUE> {
    fn from_sql(ty: &Type, raw: &'a [u8]) -> Result<Self, Box<dyn StdError + Sync + Send>> {
        T::Id::from_sql(ty, raw).map(Ref::new)
    }

    fn accepts(ty: &Type) -> bool {
        <T::Id as FromSql>::accepts(ty)
    }
}

impl<T: Entity, const UNIQUE: bool> serde::Serialize for Ref<T, UNIQUE>
where
    T::Id: serde::Serialize,
{
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.id.serialize(serializer)
    }
}

impl<'de, T: Entity, const UNIQUE: bool> serde::Deserialize<'de> for Ref<T, UNIQUE>
where
    T::Id: serde::Deserialize<'de>,
{
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::Id::deserialize(deserializer).map(Ref::new)
    }
}

/// The join table of a `#[many_to_many]` field: `source` rows linked to `target` rows, with
/// optional extra columns.
pub struct JoinTable {
    /// The name of the join table.
    pub name: &'static str,
    /// The column referencing the source.
    pub source: &'static str,
    /// The column referencing the target.
    pub target: &'static str,
    /// The extra columns, in the order of the `#[many_to_many]` attribute.
    pub extras: &'static [&'static str],
}

impl JoinTable {
    /// Links `source` to `target`; if they already are linked, updates the extra columns.
    pub async fn link(
        &self,
        values: &[&(dyn ToSql + Sync)],
        db: &impl Executor,
    ) -> Result<(), Error> {
        let columns = [self.source, self.target]
            .into_iter()
            .chain(self.extras.iter().copied());
        let columns = columns.map(quote).collect::<Vec<_>>();
        let placeholders = (1..=columns.len())
            .map(|i| format!("${i}"))
            .collect::<Vec<_>>();
        let on_conflict = match self.extras {
            [] => "DO NOTHING".to_owned(),
            extras => {
                let set = extras
                    .iter()
                    .map(|c| format!("{0} = EXCLUDED.{0}", quote(c)));
                format!("DO UPDATE SET {}", set.collect::<Vec<_>>().join(", "))
            }
        };
        let query = format!(
            "INSERT INTO {} ({}) VALUES ({}) ON CONFLICT ({}, {}) {on_conflict}",
            quote(self.name),
            columns.join(", "),
            placeholders.join(", "),
            quote(self.source),
            quote(self.target),
        );
        db.client().execute(query.as_str(), values).await?;
        Ok(())
    }

    /// Unlinks `source` from `target`. Returns whether they were linked.
    pub async fn unlink(
        &self,
        source: &(dyn ToSql + Sync),
        target: &(dyn ToSql + Sync),
        db: &impl Executor,
    ) -> Result<bool, Error> {
        let query = format!(
            "DELETE FROM {} WHERE {} = $1 AND {} = $2",
            quote(self.name),
            quote(self.source),
            quote(self.target)
        );
        Ok(db
            .client()
            .execute(query.as_str(), &[source, target])
            .await?
            > 0)
    }

    /// The rows of `E` linked to `id` through the column `from`, reached through the column `to`.
    /// Each row holds the extra columns first, then the columns of `E`.
    pub async fn linked<E: Entity>(
        &self,
        from: &str,
        to: &str,
        id: &(dyn ToSql + Sync),
        db: &impl Executor,
    ) -> Result<Vec<tokio_postgres::Row>, Error> {
        let extras = self
            .extras
            .iter()
            .map(|c| format!("{}.{}, ", quote(self.name), quote(c)));
        let query = format!(
            "SELECT {}{} FROM {} JOIN {} ON {}.{} = {}.{} WHERE {}.{} = $1 ORDER BY {}.{}",
            extras.collect::<String>(),
            crate::entity::select_list::<E>(),
            quote(E::TABLE),
            quote(self.name),
            quote(E::TABLE),
            quote(E::COLUMNS[0]),
            quote(self.name),
            quote(to),
            quote(self.name),
            quote(from),
            quote(E::TABLE),
            quote(E::COLUMNS[0]),
        );
        Ok(db.client().query(query.as_str(), &[id]).await?)
    }
}
