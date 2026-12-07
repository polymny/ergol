use ergol::prelude::*;

#[ergol]
pub struct User {
    #[id]
    pub id: i32,
    pub name: String,
}

fn main() {
    let _ = User::by_id(1).set_id(2);
}
