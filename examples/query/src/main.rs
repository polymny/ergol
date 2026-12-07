use ergol::Error;
use ergol::prelude::*;
use ergol::schema::Schema;
use ergol::tokio_postgres::NoTls;

#[rustfmt::skip]
#[ergol]
pub struct User {
    #[id] pub id: i32,
    #[unique] pub username: String,
    #[unique] pub email: String,
    pub age: i32,
}

#[rustfmt::skip]
#[ergol]
pub struct Project {
    #[id] pub id: i32,
    pub name: String,
    #[many_to_one(projects)] pub owner: User,
}

#[rustfmt::skip]
#[tokio::main]
async fn main() -> Result<(), Error> {
    let (client, connection) = ergol::tokio_postgres::connect(
        "host=localhost user=ergol password=ergol",
        NoTls,
    )
    .await?;

    tokio::spawn(async move {
        if let Err(e) = connection.await {
            eprintln!("connection error: {}", e);
        }
    });

    // Recreate the database
    let schema = Schema::current();
    client.batch_execute(&schema.drop(ergol::Dialect::Postgres)).await?;
    client.batch_execute(&schema.create(ergol::Dialect::Postgres)).await?;

    // Create users
    User::create("graydon", "graydon@example.com", 28).save(&client).await?;
    User::create("evan", "evan@example.com", 4).save(&client).await?;
    User::create("nico", "nico@example.com", 28).save(&client).await?;
    User::create("tforgione", "thomas@forgione.fr", 28).save(&client).await?;

    let tforgione = User::by_username("tforgione").fetch(&client).await?.unwrap();
    User::by_username("graydon").fetch(&client).await?.unwrap();

    Project::create("My first project", &tforgione).save(&client).await?;
    Project::create("My second project", &tforgione).save(&client).await?;
    Project::create("My third project", &tforgione).save(&client).await?;

    // Select users
    let users = User::select()
        .filter(user::age.eq(28))
        .order_by(user::age.asc())
        .limit(1)
        .offset(1)
        .execute(&client)
        .await?;

    for user in users {
        println!("{} is {} years old", user.username, user.age);
    }

    let users = User::select()
        .filter(user::email.like("graydon@example.com").and(user::age.gt(18)).or(user::age.lt(5)))
        .order_by(user::age.asc())
        .execute(&client)
        .await?;

    for user in users {
        println!("{} is {} years old", user.username, user.age);
    }

    Ok(())
}
