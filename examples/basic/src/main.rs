//! Run the migrations first: `cargo run --bin basic-ergol -- migrate`.

use basic::{Post, User, Visibility, post, user};
use ergol::prelude::*;
use ergol::tokio_postgres::NoTls;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url =
        std::env::var("DATABASE_URL").unwrap_or("host=localhost user=ergol password=ergol".into());
    let (db, connection) = ergol::tokio_postgres::connect(&url, NoTls).await?;
    tokio::spawn(connection);

    let mut thomas = User::create("thomas", Some(28)).save(&db).await?;
    let other = User::create("other", None).save(&db).await?;

    thomas.age = Some(29);
    thomas.save(&db).await?; // UPDATE "users" SET "age" = $1 WHERE "id" = $2

    // Without loading the row first.
    User::by_username("other").set_age(40).execute(&db).await?;

    let post = Post::create("Hello", Visibility::Public, &thomas)
        .save(&db)
        .await?;
    post.add_like(&other, &db).await?;

    println!(
        "{:?}",
        User::select().filter(user::age.ge(18)).execute(&db).await?
    );
    println!(
        "{:?}",
        Post::select()
            .filter(post::author.eq(&thomas))
            .execute(&db)
            .await?
    );
    println!("{:?}", thomas.posts().execute(&db).await?);
    println!("{:?}", other.liked_posts(&db).await?);
    Ok(())
}
