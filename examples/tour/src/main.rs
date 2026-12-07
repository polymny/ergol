//! A tour of ergol, from the structs to transactions. Each step prints what it does, and checks
//! what it gets.
//!
//! It recreates its tables in the database of `DATABASE_URL` (by default
//! `host=localhost user=ergol password=ergol`), dropping them first. The same code runs on
//! Postgres and SQLite:
//!
//! ```sh
//! DATABASE_URL="host=localhost user=ergol password=ergol" cargo run -p tour
//! DATABASE_URL="sqlite:tour.sqlite" cargo run -p tour
//! ```

use ergol::prelude::*;
use ergol::schema::Schema;
use ergol::{Connection, Error, ManyToOne};

#[derive(DbEnum, Debug, Clone, Copy, PartialEq)]
pub enum Role {
    Owner,
    Viewer,
}

#[ergol]
#[derive(Debug)]
pub struct User {
    #[id]
    pub id: i32,
    #[unique]
    pub email: String,
    pub name: String,
    pub age: Option<i32>,
}

#[ergol]
#[derive(Debug)]
pub struct Profile {
    #[id]
    pub id: i64,
    #[one_to_one(profile)]
    pub user: User,
    pub bio: String,
}

#[ergol]
#[derive(Debug)]
pub struct Category {
    #[id]
    pub id: uuid::Uuid,
    pub name: String,
}

#[ergol]
#[derive(Debug)]
pub struct Project {
    #[id]
    pub id: i32,
    pub name: String,
    #[many_to_one(projects)]
    pub author: User,
    #[many_to_one]
    pub category: Option<Category>,
    #[many_to_many(visible_projects, Role)]
    pub members: User,
    #[many_to_many(projects)]
    pub tags: Category,
}

fn step(title: &str) {
    println!("\n== {title}");
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    let url =
        std::env::var("DATABASE_URL").unwrap_or("host=localhost user=ergol password=ergol".into());
    let mut db = ergol::connect(&url).await?;

    step("The schema, as described by the structs");
    let schema = Schema::current();
    println!("{}", schema.create(db.dialect()));
    db.batch_execute(&schema.drop(db.dialect())).await?;
    db.batch_execute(&schema.create(db.dialect())).await?;

    create_and_fetch(&db).await?;
    minimal_updates(&db).await?;
    updates_without_loading(&db).await?;
    queries(&db).await?;
    relations(&db).await?;
    many_to_many(&db).await?;
    streams(&db).await?;
    transactions(&mut db).await?;

    println!("\nAll good.");
    Ok(())
}

async fn create_and_fetch(db: &Connection) -> Result<(), Error> {
    step("Create rows, fetch them by primary key or unique column");
    let alice = User::create("alice@x.fr", "Alice", 30).save(db).await?;
    let bob = User::create("bob@x.fr", "Bob", None).save(db).await?;
    println!("created {alice:?} and {bob:?}");

    let fetched = User::by_email("alice@x.fr").fetch(db).await?.unwrap();
    assert_eq!(fetched.id, alice.id);
    assert!(User::by_id(42).fetch(db).await?.is_none());

    bob.delete(db).await?;
    assert!(User::by_email("bob@x.fr").fetch(db).await?.is_none());
    println!("deleted Bob");
    Ok(())
}

async fn minimal_updates(db: &Connection) -> Result<(), Error> {
    step("Minimal updates: save only sends what changed");
    let mut first = User::by_id(1).fetch(db).await?.unwrap();
    let mut second = User::by_id(1).fetch(db).await?.unwrap();

    first.name = "Alicia".into();
    second.age = Some(31);
    println!(
        "first copy changed {:?}, second copy changed {:?}",
        first.changed_columns(),
        second.changed_columns()
    );

    // Each save only writes its own column: neither overwrites the other.
    first.save(db).await?;
    second.save(db).await?;
    let user = User::by_id(1).fetch(db).await?.unwrap();
    println!("after both saves: {user:?}");
    assert_eq!((user.name.as_str(), user.age), ("Alicia", Some(31)));
    Ok(())
}

async fn updates_without_loading(db: &Connection) -> Result<(), Error> {
    step("Updates and deletes without loading the rows");
    for (name, age) in [("Carol", Some(20)), ("Dave", Some(21)), ("Eve", None)] {
        User::create(format!("{}@x.fr", name.to_lowercase()), name, age)
            .save(db)
            .await?;
    }

    // UPDATE "users" SET "age" = $1 WHERE "users"."email" = $2
    User::by_email("carol@x.fr").set_age(22).execute(db).await?;
    // UPDATE "users" SET "age" = $1 WHERE "users"."age" IS NULL
    let updated = User::select()
        .filter(user::age.is_null())
        .set_age(18)
        .execute(db)
        .await?;
    println!("gave an age to {updated} user(s) who had none");

    let missing = User::by_id(42).set_name("Nobody").execute(db).await;
    println!("updating a missing row: {missing:?}");
    assert!(matches!(missing, Err(Error::NotFound)));
    Ok(())
}

async fn queries(db: &Connection) -> Result<(), Error> {
    step("Typed queries");
    let names = |users: Vec<Tracked<User>>| {
        users
            .into_iter()
            .map(|u| u.into_inner().name)
            .collect::<Vec<_>>()
    };

    let young = User::select()
        .filter(user::age.lt(25))
        .order_by(user::name.asc())
        .execute(db)
        .await?;
    println!("younger than 25: {:?}", names(young));

    let filter = user::name.like("%e").or(user::age.ge(30));
    let some = User::select()
        .filter(filter)
        .order_by(user::id.desc())
        .execute(db)
        .await?;
    println!("named *e, or 30 and older: {:?}", names(some));

    let page = User::select()
        .filter(!user::name.eq("Alicia"))
        .order_by(user::name.asc())
        .limit(2)
        .offset(1);
    println!(
        "second page of the others: {:?}",
        names(page.execute(db).await?)
    );

    let count = User::select()
        .filter(user::name.is_in(["Carol", "Eve", "Zoe"]))
        .count(db)
        .await?;
    assert_eq!(count, 2);
    Ok(())
}

async fn relations(db: &Connection) -> Result<(), Error> {
    step("One to one and many to one relations");
    let alicia = User::by_id(1).fetch(db).await?.unwrap();
    let misc = Category::create("misc").save(db).await?;

    let ergol = Project::create("ergol", &alicia, &misc).save(db).await?;
    Project::create("other", &alicia, None).save(db).await?;
    Profile::create(&alicia, "Rust and Postgres")
        .save(db)
        .await?;

    println!(
        "ergol is by {}",
        ergol.author().fetch(db).await?.unwrap().name
    );
    println!("Alicia has {} projects", alicia.projects().count(db).await?);
    println!(
        "Alicia's bio: {}",
        alicia.profile().fetch(db).await?.unwrap().bio
    );

    // Through a relation, without loading the user.
    ergol.author().set_name("Alice").execute(db).await?;
    assert_eq!(User::by_id(1).fetch(db).await?.unwrap().name, "Alice");

    // A reference to a row deleted since is absent, not a panic.
    let dave = User::by_email("dave@x.fr").fetch(db).await?.unwrap();
    let dangling = ManyToOne::<User>::new(dave.id);
    dave.delete(db).await?;
    assert!(dangling.fetch(db).await?.is_none());
    Ok(())
}

async fn many_to_many(db: &Connection) -> Result<(), Error> {
    step("Many to many relations, with an extra value");
    let ergol = Project::by_name("ergol").first(db).await?.unwrap();
    let alice = User::by_id(1).fetch(db).await?.unwrap();
    let carol = User::by_email("carol@x.fr").fetch(db).await?.unwrap();

    ergol.add_member(&alice, Role::Owner, db).await?;
    carol.add_visible_project(&ergol, Role::Viewer, db).await?;
    for (user, role) in ergol.members(db).await? {
        println!("{} is {role:?} of ergol", user.name);
    }

    // Adding again updates the extra value.
    ergol.add_member(&carol, Role::Owner, db).await?;
    assert_eq!(carol.visible_projects(db).await?[0].1, Role::Owner);
    assert!(ergol.remove_member(&carol, db).await?);

    let rust = Category::create("rust").save(db).await?;
    ergol.add_tag(&rust, db).await?;
    assert_eq!(rust.projects(db).await?[0].name, "ergol");
    Ok(())
}

async fn streams(db: &Connection) -> Result<(), Error> {
    step("Streams: read page by page, and write on the same connection meanwhile");
    let mut users = User::select().stream(db)?.page_size(2);
    while let Some(user) = users.next().await {
        let mut user = user?;
        user.age = user.age.map(|age| age + 1);
        user.save(db).await?;
        println!("{} is now {:?}", user.name, user.age);
    }
    Ok(())
}

async fn transactions(db: &mut Connection) -> Result<(), Error> {
    step("Transactions and row locks");
    let tx = db.transaction().await?;
    // Locked until the end of the transaction: another one would wait to change it.
    let mut alice = User::by_id(1).for_update().fetch(&tx).await?.unwrap();
    alice.age = Some(40);
    alice.save(&tx).await?;
    tx.rollback().await?;
    // `alice` borrowed the transaction: using it now would not compile.
    assert_eq!(User::by_id(1).fetch(&*db).await?.unwrap().age, Some(32));
    println!("rolled back: Alice is still 32");

    let tx = db.transaction().await?;
    User::by_id(1).set_age(41).execute(&tx).await?;
    tx.commit().await?;
    assert_eq!(User::by_id(1).fetch(&*db).await?.unwrap().age, Some(41));
    println!("committed: Alice is 41");
    Ok(())
}
