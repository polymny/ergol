use std::fmt;

/// The errors ergol can return.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// Postgres returned an error.
    #[cfg(feature = "postgres")]
    Postgres(tokio_postgres::Error),

    /// SQLite returned an error.
    #[cfg(feature = "sqlite")]
    Sqlite(rusqlite::Error),

    /// A value read from the database cannot be converted to the type of its field.
    Decode(String),

    /// The row that was expected (by an update, a delete or a relation) does not exist.
    NotFound,

    /// The query cannot be built as asked, or the backend does not support it.
    Unsupported(&'static str),

    /// The connection cannot be used: its URL is invalid, or it was closed.
    Connection(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            #[cfg(feature = "postgres")]
            Error::Postgres(e) => e.fmt(f),
            #[cfg(feature = "sqlite")]
            Error::Sqlite(e) => e.fmt(f),
            Error::Decode(reason) | Error::Connection(reason) => f.write_str(reason),
            Error::NotFound => f.write_str("row not found"),
            Error::Unsupported(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            #[cfg(feature = "postgres")]
            Error::Postgres(e) => Some(e),
            #[cfg(feature = "sqlite")]
            Error::Sqlite(e) => Some(e),
            _ => None,
        }
    }
}

#[cfg(feature = "postgres")]
impl From<tokio_postgres::Error> for Error {
    fn from(e: tokio_postgres::Error) -> Error {
        Error::Postgres(e)
    }
}

#[cfg(feature = "sqlite")]
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Error {
        Error::Sqlite(e)
    }
}
