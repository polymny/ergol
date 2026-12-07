use ergol::prelude::*;

#[ergol]
pub struct User {
    #[id]
    pub id: i32,
}

#[ergol]
pub struct Profile {
    #[id]
    pub id: i32,
    #[one_to_one]
    pub user: User,
}

fn main() {}
