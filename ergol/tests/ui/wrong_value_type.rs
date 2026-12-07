use ergol::prelude::*;

#[ergol]
pub struct User {
    #[id]
    pub id: i32,
    pub age: i32,
}

fn main() {
    let _ = User::select().filter(user::age.eq("forty"));
    let _ = User::by_id(1).set_age("forty");
}
