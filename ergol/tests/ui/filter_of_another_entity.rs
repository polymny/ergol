use ergol::prelude::*;

#[ergol]
pub struct User {
    #[id]
    pub id: i32,
    pub name: String,
}

#[ergol]
pub struct Post {
    #[id]
    pub id: i32,
    pub title: String,
}

fn main() {
    let _ = User::select().filter(post::title.eq("x"));
}
