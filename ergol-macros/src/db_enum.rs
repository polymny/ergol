use heck::ToSnakeCase;
use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Fields};

use crate::naming::snake;

/// Implements `SqlType` for a fieldless enum, stored as an enum type whose name and values are
/// the snake case names of the enum and its variants: a Postgres enum type, a `TEXT` column with a
/// `CHECK` constraint in SQLite.
pub fn expand(input: DeriveInput) -> syn::Result<TokenStream> {
    let Data::Enum(data) = &input.data else {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "DbEnum can only be derived on enums",
        ));
    };
    if let Some(variant) = data
        .variants
        .iter()
        .find(|v| !matches!(v.fields, Fields::Unit))
    {
        return Err(syn::Error::new_spanned(
            variant,
            "DbEnum variants cannot have fields",
        ));
    }

    let ident = &input.ident;
    let name = snake(ident);
    let variants = data.variants.iter().map(|v| &v.ident).collect::<Vec<_>>();
    let values = variants
        .iter()
        .map(|v| crate::naming::name(v).to_snake_case())
        .collect::<Vec<_>>();
    let ty = quote! {
        ergol::schema::Type::Enum {
            name: #name.into(),
            variants: ::std::vec![#(#values.into()),*],
        }
    };

    Ok(quote! {
        impl ergol::SqlType for #ident {
            fn column_type() -> ergol::schema::ColumnType {
                ergol::schema::ColumnType::new(#ty)
            }

            fn to_value(&self) -> ergol::Value {
                ergol::Value::Text(::std::string::String::from(match self {
                    #(Self::#variants => #values,)*
                }))
            }

            fn from_value(value: ergol::Value) -> ::core::result::Result<Self, ergol::Error> {
                match ergol::Value::into_string(value)?.as_str() {
                    #(#values => ::core::result::Result::Ok(Self::#variants),)*
                    other => ::core::result::Result::Err(ergol::Error::Decode(::std::format!(
                        "unknown value {:?} for the enum {}",
                        other,
                        #name,
                    ))),
                }
            }
        }

        ergol::__private::inventory::submit! {
            ergol::schema::Registration(|| ergol::schema::Element::Enum(ergol::schema::Enum {
                name: #name.into(),
                variants: ::std::vec![#(#values.into()),*],
            }))
        }
    })
}
