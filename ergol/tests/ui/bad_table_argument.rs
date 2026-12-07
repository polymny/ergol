use ergol::prelude::*;

#[ergol(name = "people")]
pub struct User {
    #[id]
    pub id: i32,
}

fn main() {}
