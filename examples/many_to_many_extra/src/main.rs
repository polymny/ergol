use ergol::Error;
use ergol::prelude::*;
use ergol::schema::Schema;
use ergol::tokio_postgres::NoTls;

#[rustfmt::skip]
#[ergol]
pub struct User {
    #[id] pub id: i32,
    #[unique] pub username: String,
}

#[derive(DbEnum, Debug)]
pub enum Role {
    Admin,
    Write,
    Read,
}

#[rustfmt::skip]
#[ergol]
pub struct Project {
    #[id] pub id: i32,
    pub name: String,
    #[many_to_many(projects, Role)] pub users: User,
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
    User::create("graydon").save(&client).await?;
    User::create("evan").save(&client).await?;
    User::create("nico").save(&client).await?;
    User::create("tforgione").save(&client).await?;

    let tforgione = User::by_username("tforgione").fetch(&client).await?.unwrap();
    let graydon = User::by_username("graydon").fetch(&client).await?.unwrap();

    let project = Project::create("My first project").save(&client).await?;
    project.add_user(&tforgione, Role::Admin, &client).await?;
    graydon.add_project(&project, Role::Read, &client).await?;

    for (user, role) in project.users(&client).await? {
        println!("{} has {:?} rights on project {:?}", user.username, role, project.name);
    }

    let project = Project::create("My second project").save(&client).await?;
    project.add_user(&tforgione, Role::Admin, &client).await?;

    let project = Project::create("My third project").save(&client).await?;
    project.add_user(&graydon, Role::Admin, &client).await?;
    project.add_user(&tforgione, Role::Read, &client).await?;

    for (project, role) in tforgione.projects(&client).await? {
        println!("{} has {:?} rights on project {:?}", tforgione.username, role, project.name);
    }

    // Adding an existing link updates its role (was `update_role` in ergol 0.1).
    tforgione.add_project(&project, Role::Admin, &client).await?;

    for (project, role) in tforgione.projects(&client).await? {
        println!("{} has {:?} rights on project {:?}", tforgione.username, role, project.name);
    }

    project.add_user(&tforgione, Role::Write, &client).await?;

    for (project, role) in tforgione.projects(&client).await? {
        println!("{} has {:?} rights on project {:?}", tforgione.username, role, project.name);
    }

    Ok(())
}
