//! An async ORM for Postgres.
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

#![warn(missing_docs)]

pub mod schema;

mod entity;
mod error;
mod executor;
mod handles;
mod query;
mod relation;
mod tracked;
mod types;

#[cfg(feature = "cli")]
pub mod cli;

pub use entity::{Entity, Key};
pub use error::Error;
pub use executor::Executor;
pub use query::{Column, Filter, Many, One, OrderBy, Rows, Update};
pub use relation::{ManyToOne, OneToOne, Ref};
pub use tracked::Tracked;
pub use types::{IntoOption, SqlType};

pub use ergol_macros::{PgEnum, ergol};
pub use tokio_postgres;

/// The macros and the trait needed to use the `#[ergol]` structs: `use ergol::prelude::*;`.
pub mod prelude {
    pub use crate::{Entity, PgEnum, Tracked, ergol};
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
    pub use bytes;
    pub use inventory;
}
