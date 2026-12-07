use ergol::prelude::*;

#[ergol]
pub struct User {
    #[id]
    #[unique]
    pub id: i32,
}

fn main() {}
