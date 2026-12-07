//! Generates the code of an `#[ergol]` struct from its [`Model`].

use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};
use syn::spanned::Spanned;

use crate::model::{Field, ManyToMany, Model, option_inner};
use crate::naming::{name, singular};

fn result<T: quote::ToTokens>(ty: T) -> TokenStream {
    quote!(::core::result::Result<#ty, ergol::Error>)
}

/// The parameter that sets a column of type `ty`, and the function converting it: an optional
/// column takes an `IntoOption`, so that `set_note("x")` works.
fn param(ty: &syn::Type) -> (TokenStream, TokenStream) {
    match option_inner(ty) {
        Some(inner) => (
            quote!(impl ergol::IntoOption<#inner>),
            quote!(ergol::IntoOption::into_option),
        ),
        None => (
            quote!(impl ::core::convert::Into<#ty>),
            quote!(::core::convert::Into::into),
        ),
    }
}

pub fn expand(model: &Model) -> TokenStream {
    let parts = [
        struct_definition(model),
        entity_impl(model),
        register_table(model),
        columns_module(model),
        constructors_and_getters(model),
        new_struct(model),
        reverse_relations(model),
    ];
    let many_to_many = model
        .many_to_many
        .iter()
        .map(|m2m| many_to_many(model, m2m));
    parts.into_iter().chain(many_to_many).collect()
}

/// The struct itself, without ergol's attributes and many to many fields.
fn struct_definition(model: &Model) -> TokenStream {
    let Model {
        attrs, vis, ident, ..
    } = model;
    let fields = std::iter::once(&model.id).chain(&model.columns).map(
        |Field {
             attrs,
             vis,
             ident,
             ty,
             ..
         }| { quote!(#(#attrs)* #vis #ident: #ty) },
    );
    quote! {
        #(#attrs)*
        #vis struct #ident {
            #(#fields,)*
        }
    }
}

fn entity_impl(model: &Model) -> TokenStream {
    let Model {
        ident,
        table,
        id,
        columns,
        ..
    } = model;
    let module = model.snake();
    let id_ident = &id.ident;
    let id_ty = &id.ty;
    let id_name = name(id_ident);

    let idents = columns.iter().map(|c| &c.ident).collect::<Vec<_>>();
    let names = idents.iter().map(|i| name(i)).collect::<Vec<_>>();

    // Spanned on the field type, so that a missing trait is reported on the field.
    let changes = columns.iter().map(|Field { ident, ty, .. }| {
        let name = name(ident);
        quote_spanned! {ty.span()=>
            if self.#ident != old.#ident {
                changes.push((#name, ergol::SqlType::to_value(&self.#ident)));
            }
        }
    });
    let column_types = columns.iter().map(
        |Field {
             ident, ty, unique, ..
         }| {
            let name = name(ident);
            let unique = unique.then(|| quote!(.unique()));
            quote_spanned! {ty.span()=>
                ergol::schema::Column::new(#name, <#ty as ergol::SqlType>::column_type() #unique)
            }
        },
    );

    quote! {
        impl ergol::Entity for #ident {
            type Id = #id_ty;
            type One = #module::One;
            type Many = #module::Many;

            const TABLE: &'static str = #table;
            const COLUMNS: &'static [&'static str] = &[#id_name, #(#names),*];

            fn id(&self) -> &#id_ty {
                &self.#id_ident
            }

            fn from_row(
                row: &mut ::std::vec::IntoIter<ergol::Value>,
            ) -> ::core::result::Result<Self, ergol::Error> {
                // The fields are read in the order of the struct literal, that of the columns.
                ::core::result::Result::Ok(Self {
                    #id_ident: ergol::__private::column(row)?,
                    #(#idents: ergol::__private::column(row)?,)*
                })
            }

            fn changes(&self, old: &Self) -> ::std::vec::Vec<(&'static str, ergol::Value)> {
                let mut changes = ::std::vec::Vec::new();
                #(#changes)*
                changes
            }

            fn snapshot(&self) -> Self {
                Self {
                    #id_ident: ::core::clone::Clone::clone(&self.#id_ident),
                    #(#idents: ::core::clone::Clone::clone(&self.#idents),)*
                }
            }

            fn table() -> ergol::schema::Table {
                ergol::schema::Table {
                    name: #table.into(),
                    columns: ::std::vec![
                        ergol::schema::Column::new(#id_name, <#id_ty as ergol::Key>::primary_key()),
                        #(#column_types,)*
                    ],
                    primary_key: ::std::vec![#id_name.into()],
                }
            }
        }
    }
}

fn register_table(model: &Model) -> TokenStream {
    let ident = &model.ident;
    quote! {
        ergol::__private::inventory::submit! {
            ergol::schema::Registration(|| ergol::schema::Element::Table(<#ident as ergol::Entity>::table()))
        }
    }
}

/// `mod user { pub const age: Column<User, Option<i32>> = ...; }`, to build typed queries, and the
/// handles `user::One`, `user::Many` and `user::Update`, with their `set_<column>` methods.
fn columns_module(model: &Model) -> TokenStream {
    let Model {
        vis,
        ident,
        columns,
        ..
    } = model;
    let module = model.snake();
    let doc = format!("The columns of [`{ident}`], to filter and sort queries, and its handles.");
    let setters = columns.iter().map(
        |Field {
             ident: column, ty, ..
         }| {
            let setter = format_ident!("set_{}", name(column));
            let doc = format!("Sets `{}`, sent by `execute`.", name(column));
            let (param, convert) = param(ty);
            quote!(#[doc = #doc] #setter => #column: #param = #convert)
        },
    );
    let constants = std::iter::once(&model.id).chain(&model.columns).map(
        |Field {
             ident: column, ty, ..
         }| {
            let name = name(column);
            let doc = format!("The `{name}` column, to filter and sort queries.");
            quote! {
                #[doc = #doc]
                pub const #column: ergol::Column<#ident, #ty> = ergol::Column::new(#name);
            }
        },
    );
    quote! {
        #[doc = #doc]
        #[allow(non_upper_case_globals)]
        #vis mod #module {
            use super::*;
            #(#constants)*
            ergol::__handles!(#ident { #(#setters),* });
        }
    }
}

/// `User::create(...)`, `User::by_<column>(...)` and the getters of the relations.
fn constructors_and_getters(model: &Model) -> TokenStream {
    let Model { ident, columns, .. } = model;
    let module = model.snake();
    let new_ident = model.new_ident();
    let idents = columns.iter().map(|c| &c.ident).collect::<Vec<_>>();
    let (params, converts): (Vec<_>, Vec<_>) = columns.iter().map(|c| param(&c.ty)).unzip();

    // The primary key and unique columns give a `One`, the others a `Many`.
    // A one to one relation is unique too.
    let unique = |c: &Field| c.unique || c.relation.as_ref().is_some_and(|r| r.unique);
    let by = std::iter::once((&model.id, true))
        .chain(columns.iter().map(|c| (c, unique(c))))
        .map(|(field, unique)| {
            let Field {
                ident: column, ty, ..
            } = field;
            let by = format_ident!("by_{}", name(column));
            let (param, convert) = param(ty);
            let filter = quote!(#module::#column.eq(#convert(value)));
            match unique {
                true => quote! {
                    /// The row whose
                    #[doc = concat!("`", stringify!(#column), "`")]
                    /// is `value`.
                    pub fn #by(value: #param) -> #module::One {
                        ergol::One::new(#filter).into()
                    }
                },
                false => quote! {
                    /// The rows whose
                    #[doc = concat!("`", stringify!(#column), "`")]
                    /// is `value`.
                    pub fn #by(value: #param) -> #module::Many {
                        ergol::Many::new().filter(#filter).into()
                    }
                },
            }
        });

    let relations = columns
        .iter()
        .filter(|c| c.relation.as_ref().is_some_and(|r| !r.optional))
        .map(|field| {
            let column = &field.ident;
            let target = &field.relation.as_ref().expect("relation").target;
            quote! {
                /// The referenced row, to fetch or update it.
                pub fn #column(&self) -> <#target as ergol::Entity>::One {
                    self.#column.row()
                }
            }
        });

    quote! {
        impl #ident {
            /// Prepares a row to insert, with the columns in the order of the struct (the primary
            /// key is generated by the database). Insert it with `save`.
            #[allow(clippy::too_many_arguments)]
            pub fn create(#(#idents: #params),*) -> #new_ident {
                #new_ident { #(#idents: #converts(#idents)),* }
            }

            #(#by)*
            #(#relations)*
        }
    }
}

/// `NewUser`: a row without its primary key, that `save` inserts.
fn new_struct(model: &Model) -> TokenStream {
    let Model {
        vis,
        ident,
        columns,
        ..
    } = model;
    let new_ident = model.new_ident();
    let doc = format!("A [`{ident}`] that is not in the database yet.");
    let idents = columns.iter().map(|c| &c.ident).collect::<Vec<_>>();
    let names = idents.iter().map(|i| name(i));
    let types = columns.iter().map(|c| &c.ty);
    let docs = columns.iter().map(|c| {
        let docs = c.attrs.iter().filter(|a| a.path().is_ident("doc"));
        quote!(#(#docs)*)
    });
    let returns = result(quote!(ergol::Tracked<'db, #ident>));

    quote! {
        #[doc = #doc]
        #vis struct #new_ident {
            #(#docs pub #idents: #types,)*
        }

        impl #new_ident {
            /// Inserts the row and returns it, with its primary key.
            pub async fn save<'db>(self, db: &'db impl ergol::Executor) -> #returns {
                let values = ::std::vec![#(ergol::SqlType::to_value(&self.#idents)),*];
                ergol::__private::insert::<#ident>(&[#(#names),*], values, db).await
            }
        }
    }
}

/// The methods generated on the targets of `#[one_to_one(reverse)]` and
/// `#[many_to_one(reverse)]` fields: `user.profile()` is a `One<Profile>`, `user.posts()` a
/// `Many<Post>`.
fn reverse_relations(model: &Model) -> TokenStream {
    let ident = &model.ident;
    model
        .columns
        .iter()
        .filter_map(|field| {
            let relation = field.relation.as_ref()?;
            let reverse = relation.reverse.as_ref()?;
            let target = &relation.target;
            let (name, ty) = (name(&field.ident), &field.ty);
            let doc = match relation.unique {
                true => format!("The [`{ident}`] whose `{name}` is this row, possibly absent."),
                false => format!("The [`{ident}`] rows whose `{name}` is this row."),
            };
            let reference = match relation.unique {
                true => quote!(ergol::OneToOne::<#target>),
                false => quote!(ergol::ManyToOne::<#target>),
            };
            // Built from the generic column: the module of the columns may not be in scope here.
            let filter = quote! {
                ergol::Column::<#ident, #ty>::new(#name).eq(#reference::new(::core::clone::Clone::clone(ergol::Entity::id(self))))
            };
            Some(match relation.unique {
                true => quote! {
                    impl #target {
                        #[doc = #doc]
                        pub fn #reverse(&self) -> <#ident as ergol::Entity>::One {
                            ergol::One::new(#filter).into()
                        }
                    }
                },
                false => quote! {
                    impl #target {
                        #[doc = #doc]
                        pub fn #reverse(&self) -> <#ident as ergol::Entity>::Many {
                            ergol::Many::new().filter(#filter).into()
                        }
                    }
                },
            })
        })
        .collect()
}

/// The join table of a many to many field, and the methods on both sides.
fn many_to_many(model: &Model, m2m: &ManyToMany) -> TokenStream {
    let ident = &model.ident;
    let ManyToMany {
        ident: field,
        target,
        reverse,
        extras,
        table,
        source_column,
        target_column,
    } = m2m;

    let join = format_ident!("__ERGOL_JOIN_{}", name(field).to_uppercase());
    let extra_names = extras.iter().map(|(name, _)| name).collect::<Vec<_>>();
    let extra_idents = extra_names
        .iter()
        .map(|name| format_ident!("{name}"))
        .collect::<Vec<_>>();
    let extra_types = extras.iter().map(|(_, ty)| ty).collect::<Vec<_>>();
    let extra_params = quote!(#(#extra_idents: #extra_types,)*);
    let extra_values = quote!(#(ergol::SqlType::to_value(&#extra_idents),)*);

    // The rows hold the entity, then the extra columns: read in this order by the tuple.
    let item = |entity: &dyn quote::ToTokens| match extras.len() {
        0 => quote!(ergol::Tracked<'db, #entity>),
        _ => quote!((ergol::Tracked<'db, #entity>, #(#extra_types),*)),
    };
    let read_row = |entity: &dyn quote::ToTokens| {
        let entity =
            quote!(ergol::Tracked::new(<#entity as ergol::Entity>::from_row(&mut row)?, db));
        let extras = extra_types
            .iter()
            .map(|ty| quote!(ergol::__private::column::<#ty>(&mut row)?));
        match extras.len() {
            0 => entity,
            _ => quote!((#entity, #(#extras),*)),
        }
    };
    let (to_targets, to_sources) = (item(target), item(ident));
    let with_extras = match extras.len() {
        0 => String::new(),
        _ => {
            let names = extra_names.iter().map(|n| format!("`{n}`"));
            format!(", with {}", names.collect::<Vec<_>>().join(", "))
        }
    };
    let field_doc = format!("The linked [`{}`] rows{with_extras}.", quote!(#target));
    let reverse_doc = format!(
        "The [`{ident}`] rows linked to this one by their `{}` field{with_extras}.",
        name(field)
    );
    let (read_target, read_source) = (read_row(target), read_row(ident));

    let add = format_ident!("add_{}", singular(&name(field)));
    let remove = format_ident!("remove_{}", singular(&name(field)));
    let add_reverse = format_ident!("add_{}", singular(&name(reverse)));
    let remove_reverse = format_ident!("remove_{}", singular(&name(reverse)));
    let unit = result(quote!(()));
    let removed = result(quote!(bool));
    let targets = result(quote!(::std::vec::Vec<#to_targets>));
    let sources = result(quote!(::std::vec::Vec<#to_sources>));
    let self_id = quote!(ergol::SqlType::to_value(ergol::Entity::id(self)));
    let other_id = quote!(ergol::SqlType::to_value(ergol::Entity::id(other)));

    quote! {
        impl #ident {
            #[doc(hidden)]
            const #join: ergol::__private::JoinTable = ergol::__private::JoinTable {
                name: #table,
                source: #source_column,
                target: #target_column,
                extras: &[#(#extra_names),*],
            };

            #[doc = #field_doc]
            pub async fn #field<'db>(&self, db: &'db impl ergol::Executor) -> #targets {
                let rows = Self::#join.linked::<#target>(#source_column, #target_column, #self_id, db).await?;
                rows.into_iter().map(|row| {
                    let mut row = row.into_iter();
                    ::core::result::Result::Ok(#read_target)
                }).collect()
            }

            /// Links `other`, or updates the extra values if it already is linked.
            pub async fn #add(&self, other: &#target, #extra_params db: &impl ergol::Executor) -> #unit {
                Self::#join.link(::std::vec![#self_id, #other_id, #extra_values], db).await
            }

            /// Unlinks `other`, returning whether it was linked.
            pub async fn #remove(&self, other: &#target, db: &impl ergol::Executor) -> #removed {
                Self::#join.unlink(#self_id, #other_id, db).await
            }
        }

        impl #target {
            #[doc = #reverse_doc]
            pub async fn #reverse<'db>(&self, db: &'db impl ergol::Executor) -> #sources {
                let rows = #ident::#join.linked::<#ident>(#target_column, #source_column, #self_id, db).await?;
                rows.into_iter().map(|row| {
                    let mut row = row.into_iter();
                    ::core::result::Result::Ok(#read_source)
                }).collect()
            }

            /// Links `other`, or updates the extra values if it already is linked.
            pub async fn #add_reverse(&self, other: &#ident, #extra_params db: &impl ergol::Executor) -> #unit {
                #ident::#join.link(::std::vec![#other_id, #self_id, #extra_values], db).await
            }

            /// Unlinks `other`, returning whether it was linked.
            pub async fn #remove_reverse(&self, other: &#ident, db: &impl ergol::Executor) -> #removed {
                #ident::#join.unlink(#other_id, #self_id, db).await
            }
        }

        ergol::__private::inventory::submit! {
            ergol::schema::Registration(|| ergol::schema::Element::Table(ergol::schema::Table {
                name: #table.into(),
                columns: ::std::vec![
                    ergol::schema::Column::new(#source_column, <ergol::ManyToOne<#ident> as ergol::SqlType>::column_type()),
                    ergol::schema::Column::new(#target_column, <ergol::ManyToOne<#target> as ergol::SqlType>::column_type()),
                    #(ergol::schema::Column::new(#extra_names, <#extra_types as ergol::SqlType>::column_type()),)*
                ],
                primary_key: ::std::vec![#source_column.into(), #target_column.into()],
            }))
        }
    }
}
