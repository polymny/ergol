use ergol::prelude::*;
use serde::Serialize;

#[ergol]
#[derive(Debug, Serialize)]
pub struct User {
    #[id]
    pub id: i32,
    #[unique]
    pub username: String,
    pub age: Option<i32>,
}
