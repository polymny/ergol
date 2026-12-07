//! Parses an `#[ergol]` struct into a description that the code generation works from.

use proc_macro2::Span;
use quote::quote;
use syn::parse::ParseStream;
use syn::{
    Attribute, Fields, GenericArgument, Ident, ItemStruct, Meta, PathArguments, Token, Type,
    Visibility,
};

use crate::naming::{ident as make_ident, name, plural, singular, snake};

pub struct Model {
    pub attrs: Vec<Attribute>,
    pub vis: Visibility,
    pub ident: Ident,
    pub table: String,
    pub id: Field,
    /// The columns other than the primary key, in declaration order.
    pub columns: Vec<Field>,
    pub many_to_many: Vec<ManyToMany>,
}

pub struct Field {
    /// The attributes that are not ergol's, kept on the generated struct.
    pub attrs: Vec<Attribute>,
    pub vis: Visibility,
    pub ident: Ident,
    /// The type in the generated struct: relations are wrapped in `ManyToOne` or `OneToOne`.
    pub ty: Type,
    pub unique: bool,
    pub relation: Option<Relation>,
}

pub struct Relation {
    pub unique: bool,
    pub target: Type,
    pub optional: bool,
    /// The name of the method generated on the target to go back to this struct.
    pub reverse: Option<Ident>,
}

/// A `#[many_to_many(reverse, Extra...)] field: Target` field, stored in a join table.
pub struct ManyToMany {
    pub ident: Ident,
    pub target: Type,
    pub reverse: Ident,
    pub extras: Vec<(String, Type)>,
    pub table: String,
    /// The join table column referencing this struct.
    pub source_column: String,
    /// The join table column referencing the target.
    pub target_column: String,
}

impl Model {
    pub fn parse(item: ItemStruct, table: Option<String>) -> syn::Result<Model> {
        if !item.generics.params.is_empty() {
            return Err(syn::Error::new_spanned(
                &item.generics,
                "#[ergol] structs cannot be generic",
            ));
        }
        let Fields::Named(fields) = item.fields else {
            return Err(syn::Error::new_spanned(
                &item.ident,
                "#[ergol] structs need named fields",
            ));
        };

        let table = table.unwrap_or_else(|| plural(&snake(&item.ident)));
        let mut id = None;
        let mut columns = vec![];
        let mut many_to_many = vec![];

        for field in fields.named {
            let ident = field.ident.clone().expect("named field");
            let (ergol_attrs, attrs): (Vec<_>, Vec<_>) =
                field.attrs.into_iter().partition(is_ergol_attribute);

            let mut is_id = false;
            let mut unique = false;
            let mut relation = None;
            let mut m2m = None;

            for attr in &ergol_attrs {
                let name = attr
                    .path()
                    .get_ident()
                    .expect("ergol attribute")
                    .to_string();
                match name.as_str() {
                    "id" => is_id = true,
                    "unique" => unique = true,
                    "one_to_one" => {
                        relation = Some(Relation::new(&field.ty, true, Some(attr.parse_args()?)))
                    }
                    "many_to_one" => {
                        let reverse = match &attr.meta {
                            Meta::Path(_) => None,
                            _ => Some(attr.parse_args()?),
                        };
                        relation = Some(Relation::new(&field.ty, false, reverse));
                    }
                    "many_to_many" => {
                        m2m = Some(attr.parse_args_with(|input: ParseStream| {
                            let reverse: Ident = input.parse()?;
                            let mut extras = vec![];
                            while input.parse::<Option<Token![,]>>()?.is_some() && !input.is_empty()
                            {
                                let ty: Type = input.parse()?;
                                extras.push((extra_column(&ty)?, ty));
                            }
                            Ok((reverse, extras))
                        })?)
                    }
                    _ => unreachable!(),
                }
            }

            if ergol_attrs.len() > 1 {
                return Err(syn::Error::new_spanned(
                    &ident,
                    "a field takes at most one ergol attribute",
                ));
            }

            if let Some((reverse, extras)) = m2m {
                let source_column = format!("{}_id", snake(&item.ident));
                let target_column = format!("{}_id", singular(&name(&ident)));
                if source_column == target_column {
                    return Err(syn::Error::new_spanned(
                        &ident,
                        format!(
                            "the join table would have two `{source_column}` columns, rename the field"
                        ),
                    ));
                }
                many_to_many.push(ManyToMany {
                    table: format!("{table}_{}", name(&ident)),
                    ident,
                    target: field.ty,
                    reverse,
                    extras,
                    source_column,
                    target_column,
                });
                continue;
            }

            let ty = match &relation {
                Some(r) => r.field_type(),
                None => field.ty,
            };
            let field = Field {
                attrs,
                vis: field.vis,
                ident,
                ty,
                unique,
                relation,
            };

            if is_id {
                if id.is_some() {
                    return Err(syn::Error::new_spanned(
                        &field.ident,
                        "only one field can be marked #[id]",
                    ));
                }
                id = Some(field);
            } else {
                columns.push(field);
            }
        }

        let id = id.ok_or_else(|| {
            syn::Error::new_spanned(&item.ident, "one field must be marked #[id]")
        })?;
        Ok(Model {
            attrs: item.attrs,
            vis: item.vis,
            ident: item.ident,
            table,
            id,
            columns,
            many_to_many,
        })
    }

    /// The name of the module holding the columns, and the prefix of the join tables' columns.
    pub fn snake(&self) -> Ident {
        make_ident(&snake(&self.ident), self.ident.span())
    }

    /// The struct used to insert a row.
    pub fn new_ident(&self) -> Ident {
        Ident::new(&format!("New{}", name(&self.ident)), self.ident.span())
    }
}

impl Relation {
    fn new(ty: &Type, unique: bool, reverse: Option<Ident>) -> Relation {
        match option_inner(ty) {
            Some(inner) => Relation {
                unique,
                target: inner.clone(),
                optional: true,
                reverse,
            },
            None => Relation {
                unique,
                target: ty.clone(),
                optional: false,
                reverse,
            },
        }
    }

    fn field_type(&self) -> Type {
        let target = &self.target;
        let reference = match self.unique {
            true => quote!(ergol::OneToOne<#target>),
            false => quote!(ergol::ManyToOne<#target>),
        };
        let ty = match self.optional {
            true => quote!(::core::option::Option<#reference>),
            false => reference,
        };
        syn::parse2(ty).expect("valid type")
    }
}

fn is_ergol_attribute(attr: &Attribute) -> bool {
    ["id", "unique", "one_to_one", "many_to_one", "many_to_many"]
        .iter()
        .any(|name| attr.path().is_ident(name))
}

/// `T` if `ty` is `Option<T>`.
pub fn option_inner(ty: &Type) -> Option<&Type> {
    let Type::Path(path) = ty else { return None };
    let segment = path.path.segments.last()?;
    let PathArguments::AngleBracketed(args) = &segment.arguments else {
        return None;
    };
    match args.args.first()? {
        GenericArgument::Type(inner) if segment.ident == "Option" && args.args.len() == 1 => {
            Some(inner)
        }
        _ => None,
    }
}

/// The column of an extra many to many value: the snake case name of its type.
fn extra_column(ty: &Type) -> syn::Result<String> {
    match ty {
        Type::Path(path) => Ok(snake(
            &path.path.segments.last().expect("non empty path").ident,
        )),
        _ => Err(syn::Error::new(
            Span::call_site(),
            "extra many to many values must be named types",
        )),
    }
}
