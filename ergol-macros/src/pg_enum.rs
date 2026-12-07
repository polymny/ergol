use heck::ToSnakeCase;
use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Fields};

use crate::naming::snake;

/// Implements `SqlType`, `ToSql` and `FromSql` for a fieldless enum, stored as a Postgres enum
/// type whose name and values are the snake case names of the enum and its variants.
pub fn expand(input: DeriveInput) -> syn::Result<TokenStream> {
    let Data::Enum(data) = &input.data else {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "PgEnum can only be derived on enums",
        ));
    };
    if let Some(variant) = data
        .variants
        .iter()
        .find(|v| !matches!(v.fields, Fields::Unit))
    {
        return Err(syn::Error::new_spanned(
            variant,
            "PgEnum variants cannot have fields",
        ));
    }

    let ident = &input.ident;
    let name = snake(ident);
    let sql = format!("\"{name}\"");
    let variants = data.variants.iter().map(|v| &v.ident).collect::<Vec<_>>();
    let values = variants
        .iter()
        .map(|v| crate::naming::name(v).to_snake_case())
        .collect::<Vec<_>>();
    let bytes = values
        .iter()
        .map(|v| syn::LitByteStr::new(v.as_bytes(), ident.span()));
    let pg = quote!(ergol::tokio_postgres::types);
    let error = quote!(
        ::std::boxed::Box<dyn ::std::error::Error + ::core::marker::Sync + ::core::marker::Send>
    );

    Ok(quote! {
        impl ergol::SqlType for #ident {
            fn column_type() -> ergol::schema::ColumnType {
                ergol::schema::ColumnType::new(#sql)
            }
        }

        impl #pg::ToSql for #ident {
            fn to_sql(
                &self,
                _: &#pg::Type,
                out: &mut ergol::__private::bytes::BytesMut,
            ) -> ::core::result::Result<#pg::IsNull, #error> {
                let value: &str = match self {
                    #(Self::#variants => #values,)*
                };
                out.extend_from_slice(value.as_bytes());
                ::core::result::Result::Ok(#pg::IsNull::No)
            }

            fn accepts(ty: &#pg::Type) -> bool {
                ty.name() == #name
            }

            // Not `to_sql_checked!`, whose `Box` would be the user's type if they named one so.
            fn to_sql_checked(
                &self,
                ty: &#pg::Type,
                out: &mut ergol::__private::bytes::BytesMut,
            ) -> ::core::result::Result<#pg::IsNull, #error> {
                if !<Self as #pg::ToSql>::accepts(ty) {
                    return ::core::result::Result::Err(::std::boxed::Box::new(#pg::WrongType::new::<Self>(ty.clone())));
                }
                <Self as #pg::ToSql>::to_sql(self, ty, out)
            }
        }

        impl<'a> #pg::FromSql<'a> for #ident {
            fn from_sql(_: &#pg::Type, raw: &'a [u8]) -> ::core::result::Result<Self, #error> {
                match raw {
                    #(#bytes => ::core::result::Result::Ok(Self::#variants),)*
                    other => ::core::result::Result::Err(::std::format!(
                        "unknown value {:?} for the enum {}",
                        ::std::string::String::from_utf8_lossy(other),
                        #name,
                    ).into()),
                }
            }

            fn accepts(ty: &#pg::Type) -> bool {
                ty.name() == #name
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
