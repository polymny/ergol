//! An async ORM for Postgres and SQLite.
//!
//! Annotate a struct with `#[ergol]` and get a table, typed queries and minimal updates:
//!
//! ```ignore
//! use ergol::prelude::*;
//!
//! #[ergol]
//! pub struct User {
//!     #[id] pub id: i32,
//!     #[unique] pub username: String,
//!     pub age: Option<i32>,
//! }
//!
//! let mut user = User::create("thomas", Some(28)).save(&db).await?;
//! user.age = Some(29);
//! user.save(&db).await?; // UPDATE "users" SET "age" = $1 WHERE "id" = $2
//!
//! let adults = User::select().filter(user::age.ge(18)).execute(&db).await?;
//! ```
//!
//! Queries return [`Tracked`] values, which remember what was loaded so that `save` only sends the
//! columns that changed.
//!
//! The queries run on any [`Executor`]: a [`Connection`] to the database of a URL (Postgres or
//! SQLite, chosen at runtime by [`connect`]), or directly a connection of one backend
//! (`tokio_postgres::Client`, `sqlite::Connection`), their transactions, and pooled connections.

#![warn(missing_docs)]

#[cfg(not(any(feature = "postgres", feature = "sqlite")))]
compile_error!("ergol needs a backend: enable the `postgres` feature, the `sqlite` one, or both");

pub mod schema;

mod connection;
mod entity;
mod error;
mod executor;
mod handles;
mod query;
mod relation;
mod tracked;
mod types;
mod value;

#[cfg(feature = "cli")]
pub mod cli;
#[cfg(feature = "postgres")]
pub mod postgres;
#[cfg(feature = "rocket-db-pools-0_2")]
pub mod rocket;
#[cfg(feature = "sqlite")]
pub mod sqlite;

pub use connection::{Connection, Transaction, connect};
pub use entity::{Entity, Key};
pub use error::Error;
pub use executor::{Dialect, Executor};
pub use query::{Column, Filter, Many, One, OrderBy, Rows, Update};
pub use relation::{ManyToOne, OneToOne, Ref};
pub use tracked::Tracked;
#[cfg(feature = "json")]
pub use types::Json;
pub use types::{IntoOption, SqlType};
pub use value::Value;

pub use ergol_macros::{DbEnum, ergol};
#[cfg(feature = "sqlite")]
pub use rusqlite;
#[cfg(feature = "postgres")]
pub use tokio_postgres;

/// The macros and the traits needed to use the `#[ergol]` structs: `use ergol::prelude::*;`.
pub mod prelude {
    pub use crate::{DbEnum, Entity, Executor, Tracked, ergol};
}

/// The chapters of the book: their examples are doctests, run against `DATABASE_URL` like the
/// other database tests.
#[cfg(doctest)]
mod book {
    macro_rules! chapters {
        ($($name:ident => $file:literal,)*) => {
            $(
                #[doc = include_str!(concat!("../../book/src/", $file))]
                struct $name;
            )*
        };
    }

    chapters! {
        GettingStarted => "getting-started.md",
        ErgolMacro => "ergol-macro.md",
        Queries => "queries.md",
        Saving => "saving.md",
        Enums => "enums.md",
        OneToOneAndManyToOne => "one-to-one-and-many-to-one.md",
        ManyToMany => "many-to-many.md",
        Transactions => "transactions.md",
        Backends => "backends.md",
        Rocket => "rocket.md",
        Migrations => "migrations.md",
    }
}

/// Used by the generated code, not part of the public API.
#[doc(hidden)]
pub mod __private {
    pub use crate::entity::insert;
    pub use crate::query::quote;
    pub use crate::relation::JoinTable;
    pub use inventory;

    /// Reads the next column of a row, for `Entity::from_row`.
    pub fn column<T: crate::SqlType>(
        row: &mut std::vec::IntoIter<crate::Value>,
    ) -> Result<T, crate::Error> {
        let value = row
            .next()
            .ok_or_else(|| crate::Error::Decode("the row has too few columns".into()))?;
        T::from_value(value)
    }
}
