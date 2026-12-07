use std::fmt;

/// The errors ergol can return.
#[derive(Debug)]
pub enum Error {
    /// The database returned an error.
    Postgres(tokio_postgres::Error),

    /// The row that was expected (by an update, a delete or a relation) does not exist.
    NotFound,

    /// The query cannot be built as asked.
    Unsupported(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Postgres(e) => e.fmt(f),
            Error::NotFound => f.write_str("row not found"),
            Error::Unsupported(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Postgres(e) => Some(e),
            Error::NotFound | Error::Unsupported(_) => None,
        }
    }
}

impl From<tokio_postgres::Error> for Error {
    fn from(e: tokio_postgres::Error) -> Error {
        Error::Postgres(e)
    }
}
