use heck::ToSnakeCase;
use syn::Ident;
use syn::ext::IdentExt;

/// The name of an identifier, without the `r#` of raw identifiers: the column of `r#type` is
/// `type`.
pub fn name(ident: &Ident) -> String {
    ident.unraw().to_string()
}

pub fn snake(ident: &Ident) -> String {
    name(ident).to_snake_case()
}

/// An identifier named `name`, raw if `name` is a keyword (`box` → `r#box`).
pub fn ident(name: &str, span: proc_macro2::Span) -> Ident {
    match syn::parse_str::<Ident>(name) {
        Ok(_) => Ident::new(name, span),
        Err(_) => Ident::new_raw(name, span),
    }
}

/// English plural, good enough for table names: `user` → `users`, `category` → `categories`,
/// `box` → `boxes`.
pub fn plural(word: &str) -> String {
    if let Some(stem) = word
        .strip_suffix('y')
        .filter(|s| !s.ends_with(['a', 'e', 'i', 'o', 'u']))
    {
        format!("{stem}ies")
    } else if ["s", "x", "z", "ch", "sh"]
        .iter()
        .any(|end| word.ends_with(end))
    {
        format!("{word}es")
    } else {
        format!("{word}s")
    }
}

/// The inverse of `plural`, for the method names of many to many relations: `owners` → `owner`.
pub fn singular(word: &str) -> String {
    if let Some(stem) = word.strip_suffix("ies") {
        format!("{stem}y")
    } else if let Some(stem) = ["ses", "xes", "zes", "ches", "shes"]
        .iter()
        .find_map(|end| {
            word.strip_suffix(end)
                .map(|stem| format!("{stem}{}", &end[..end.len() - 2]))
        })
    {
        stem
    } else {
        word.strip_suffix('s').unwrap_or(word).to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plurals() {
        for (one, many) in [
            ("user", "users"),
            ("category", "categories"),
            ("box", "boxes"),
            ("day", "days"),
        ] {
            assert_eq!(plural(one), many);
            assert_eq!(singular(many), one);
        }
    }
}
