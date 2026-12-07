use ergol::prelude::*;

#[ergol]
pub struct User {
    #[id]
    pub id: i32,
}

fn main() {
    let _ = User::by_id(1).order_by(user::id.asc());
}
