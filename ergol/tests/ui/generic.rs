use ergol::prelude::*;

#[ergol]
pub struct User<T> {
    #[id]
    pub id: i32,
    pub value: T,
}

fn main() {}
