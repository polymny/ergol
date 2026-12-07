use crate::schema::ColumnType;

/// A Rust type that can be stored in a column.
///
/// Implement it to store your own types (along with `ToSql` and `FromSql`); enums can derive
/// `PgEnum` instead.
pub trait SqlType {
    /// The type of a column holding this type, nullable for an `Option`.
    fn column_type() -> ColumnType;
}

/// A value for an optional column of type `Option<T>`: a `T`, `None`, an `Option<T>`, a `&str`
/// for an `Option<String>`, or a `&User` for an `Option<ManyToOne<User>>`.
///
/// The setters of optional columns take it, so that `set_note("x")` works where
/// `impl Into<Option<String>>` would need `Some("x".into())`.
pub trait IntoOption<T> {
    /// Converts into an `Option<T>`.
    fn into_option(self) -> Option<T>;
}

impl<T> IntoOption<T> for T {
    fn into_option(self) -> Option<T> {
        Some(self)
    }
}

impl<T> IntoOption<T> for Option<T> {
    fn into_option(self) -> Option<T> {
        self
    }
}

impl IntoOption<String> for &str {
    fn into_option(self) -> Option<String> {
        Some(self.to_owned())
    }
}

impl<T: SqlType> SqlType for Option<T> {
    fn column_type() -> ColumnType {
        T::column_type().nullable()
    }
}

macro_rules! sql_types {
    ($($(#[$cfg:meta])* $ty:ty => $sql:literal,)*) => {
        $(
            $(#[$cfg])*
            impl SqlType for $ty {
                fn column_type() -> ColumnType {
                    ColumnType::new($sql)
                }
            }
        )*
    };
}

sql_types! {
    bool => "BOOLEAN",
    i16 => "SMALLINT",
    i32 => "INTEGER",
    i64 => "BIGINT",
    f32 => "REAL",
    f64 => "DOUBLE PRECISION",
    String => "TEXT",
    Vec<u8> => "BYTEA",
    std::time::SystemTime => "TIMESTAMP WITH TIME ZONE",
    std::net::IpAddr => "INET",
    #[cfg(feature = "json")] serde_json::Value => "JSONB",
    #[cfg(feature = "chrono")] chrono::NaiveDateTime => "TIMESTAMP",
    #[cfg(feature = "chrono")] chrono::DateTime<chrono::Utc> => "TIMESTAMP WITH TIME ZONE",
    #[cfg(feature = "chrono")] chrono::DateTime<chrono::Local> => "TIMESTAMP WITH TIME ZONE",
    #[cfg(feature = "chrono")] chrono::DateTime<chrono::FixedOffset> => "TIMESTAMP WITH TIME ZONE",
    #[cfg(feature = "chrono")] chrono::NaiveDate => "DATE",
    #[cfg(feature = "chrono")] chrono::NaiveTime => "TIME",
    #[cfg(feature = "time")] time::PrimitiveDateTime => "TIMESTAMP",
    #[cfg(feature = "time")] time::OffsetDateTime => "TIMESTAMP WITH TIME ZONE",
    #[cfg(feature = "time")] time::Date => "DATE",
    #[cfg(feature = "time")] time::Time => "TIME",
    #[cfg(feature = "uuid")] uuid::Uuid => "UUID",
}

#[cfg(feature = "json")]
impl<T> SqlType for tokio_postgres::types::Json<T> {
    fn column_type() -> ColumnType {
        ColumnType::new("JSONB")
    }
}
