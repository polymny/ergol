use ergol::prelude::*;

#[ergol]
pub struct User {
    #[id]
    pub id: i32,
    #[id]
    pub other: i32,
}

fn main() {}
