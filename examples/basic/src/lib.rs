use ergol::prelude::*;

#[derive(PgEnum, Debug, Clone, Copy, PartialEq)]
pub enum Visibility {
    Public,
    Private,
}

#[ergol]
#[derive(Debug)]
pub struct User {
    #[id]
    pub id: i32,
    #[unique]
    pub username: String,
    pub age: Option<i32>,
}

#[ergol]
#[derive(Debug)]
pub struct Post {
    #[id]
    pub id: i64,
    pub title: String,
    pub visibility: Visibility,
    #[many_to_one(posts)]
    pub author: User,
    #[many_to_many(liked_posts)]
    pub likes: User,
}
