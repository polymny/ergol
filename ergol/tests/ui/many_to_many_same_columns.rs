use ergol::prelude::*;

#[ergol]
pub struct User {
    #[id]
    pub id: i32,
    #[many_to_many(users_of)]
    pub users: User,
}

fn main() {}
