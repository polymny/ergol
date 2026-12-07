use ergol::prelude::*;

#[derive(Clone, PartialEq)]
pub struct Opaque;

#[ergol]
pub struct User {
    #[id]
    pub id: i32,
    pub opaque: Opaque,
}

fn main() {}
