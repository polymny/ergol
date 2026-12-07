//! Procedural macros for ergol. See the `ergol` crate for documentation.

#![warn(missing_docs)]

mod db_enum;
mod entity;
mod model;
mod naming;

use proc_macro::TokenStream;
use syn::{DeriveInput, ItemStruct, LitStr, parse_macro_input};

/// Stores a struct in a table. See the `ergol` crate for documentation.
///
/// The table is named after the struct (`User` → `users`); `#[ergol(table = "people")]` overrides
/// it.
#[proc_macro_attribute]
pub fn ergol(attr: TokenStream, item: TokenStream) -> TokenStream {
    let mut table = None;
    let parser = syn::meta::parser(|meta| {
        if meta.path.is_ident("table") {
            table = Some(meta.value()?.parse::<LitStr>()?.value());
            Ok(())
        } else {
            Err(meta.error("expected `table = \"...\"`"))
        }
    });
    parse_macro_input!(attr with parser);

    let item = parse_macro_input!(item as ItemStruct);
    model::Model::parse(item, table)
        .map(|model| entity::expand(&model))
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Stores a fieldless enum: as an enum type in Postgres, as text in SQLite.
#[proc_macro_derive(DbEnum)]
pub fn db_enum(input: TokenStream) -> TokenStream {
    db_enum::expand(parse_macro_input!(input as DeriveInput))
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
