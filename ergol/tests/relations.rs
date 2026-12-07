//! One to one, many to one (optional, to itself, to a uuid key) and many to many relations.

mod common;

use ergol::prelude::*;
use ergol::tokio_postgres::Client;
use ergol::{Error, ManyToOne};

#[derive(PgEnum, Debug, Clone, Copy, PartialEq)]
pub enum Role {
    Member,
    Admin,
}

#[derive(PgEnum, Debug, Clone, Copy, PartialEq)]
pub enum Level {
    Low,
    High,
}

#[ergol]
#[derive(Debug)]
pub struct Team {
    #[id]
    pub id: uuid::Uuid,
    pub name: String,
}

#[ergol]
#[derive(Debug)]
pub struct Person {
    #[id]
    pub id: i32,
    pub name: String,
    #[many_to_one(reports)]
    pub manager: Option<Person>,
    #[many_to_one(members)]
    pub team: Option<Team>,
    #[many_to_many(friend_of)]
    pub friends: Person,
}

#[ergol]
#[derive(Debug)]
pub struct Passport {
    #[id]
    pub id: i64,
    #[one_to_one(passport)]
    pub owner: Person,
    pub number: String,
}

#[ergol]
#[derive(Debug)]
pub struct Book {
    #[id]
    pub id: i32,
    pub title: String,
    #[many_to_one(books)]
    pub author: Person,
}

#[ergol]
#[derive(Debug)]
pub struct Club {
    #[id]
    pub id: i32,
    pub name: String,
    #[many_to_many(clubs, Role, Level)]
    pub members: Person,
}

/// The boss, then ann, bob and cid, who report to the boss.
async fn people(name: &str) -> (Client, Vec<Person>) {
    let db = common::db(name).await;
    let boss = Person::create("boss", None, None)
        .save(&db)
        .await
        .unwrap()
        .into_inner();
    let mut people = vec![];
    for name in ["ann", "bob", "cid"] {
        people.push(
            Person::create(name, Some((&boss).into()), None)
                .save(&db)
                .await
                .unwrap()
                .into_inner(),
        );
    }
    people.insert(0, boss);
    (db, people)
}

fn names<'a>(people: &'a [Tracked<'_, Person>]) -> Vec<&'a str> {
    people.iter().map(|p| p.name.as_str()).collect()
}

#[tokio::test]
async fn many_to_one() -> Result<(), Error> {
    let (db, people) = people("relations_many_to_one").await;
    let ann = &people[1];

    let book = Book::create("Rust", ann).save(&db).await?;
    Book::create("Postgres", ann).save(&db).await?;
    Book::create("Elm", &people[2]).save(&db).await?;

    assert_eq!(book.author().fetch(&db).await?.unwrap().name, "ann");
    assert_eq!(book.author.fetch(&db).await?.unwrap().name, "ann");
    assert_eq!(ann.books().count(&db).await?, 2);
    assert_eq!(Book::by_author(ann).count(&db).await?, 2);
    assert_eq!(
        Book::select()
            .filter(book::author.eq(&people[2]))
            .first(&db)
            .await?
            .unwrap()
            .title,
        "Elm"
    );
    assert_eq!(people[3].books().count(&db).await?, 0);

    // Move a book to someone else, through Tracked and through a handle.
    let mut book = Book::by_title("Postgres").first(&db).await?.unwrap();
    book.author = (&people[3]).into();
    book.save(&db).await?;
    assert_eq!(people[3].books().count(&db).await?, 1);
    Book::by_id(1).set_author(&people[3]).execute(&db).await?;
    assert_eq!(people[3].books().count(&db).await?, 2);

    // Update and delete through the reverse relation.
    assert_eq!(people[3].books().set_title("Moved").execute(&db).await?, 2);
    assert_eq!(Book::by_title("Moved").count(&db).await?, 2);
    assert_eq!(people[3].books().delete(&db).await?, 2);
    assert_eq!(Book::select().count(&db).await?, 1);
    Ok(())
}

#[tokio::test]
async fn optional_and_self_references() -> Result<(), Error> {
    let (db, people) = people("relations_optional").await;
    let boss = &people[0];

    assert_eq!(
        names(
            &boss
                .reports()
                .order_by(person::name.asc())
                .execute(&db)
                .await?
        ),
        ["ann", "bob", "cid"]
    );
    assert!(
        people[1]
            .manager
            .as_ref()
            .unwrap()
            .fetch(&db)
            .await?
            .is_some()
    );
    assert!(boss.manager.is_none());
    assert_eq!(Person::by_manager(None).count(&db).await?, 1);
    assert_eq!(
        Person::select()
            .filter(person::manager.is_not_null())
            .count(&db)
            .await?,
        3
    );

    let team = Team::create("core").save(&db).await?;
    Person::by_name("ann")
        .set_team(Some((&team).into()))
        .execute(&db)
        .await?;
    Person::by_name("bob")
        .set_team(Some((&team).into()))
        .execute(&db)
        .await?;
    assert_eq!(team.members().count(&db).await?, 2);

    let mut bob = Person::by_name("bob").first(&db).await?.unwrap();
    bob.team = None;
    bob.save(&db).await?;
    assert_eq!(team.members().count(&db).await?, 1);

    // Deleting a referenced row clears the optional references to it, without deleting the rows.
    Team::by_id(team.id).delete(&db).await?;
    assert_eq!(Person::select().count(&db).await?, 4);
    assert_eq!(Person::by_team(None).count(&db).await?, 4);

    // Deleting the manager keeps the reports, without manager.
    Person::by_id(boss.id).delete(&db).await?;
    assert_eq!(Person::select().count(&db).await?, 3);
    assert_eq!(Person::by_manager(None).count(&db).await?, 3);
    Ok(())
}

#[tokio::test]
async fn one_to_one() -> Result<(), Error> {
    let (db, people) = people("relations_one_to_one").await;
    let ann = &people[1];

    assert!(ann.passport().fetch(&db).await?.is_none());
    let passport = Passport::create(ann, "X1").save(&db).await?;
    assert_eq!(ann.passport().fetch(&db).await?.unwrap().number, "X1");
    assert_eq!(passport.owner().fetch(&db).await?.unwrap().name, "ann");
    assert_eq!(
        Passport::by_owner(ann).fetch(&db).await?.unwrap().id,
        passport.id
    );

    // At most one passport per person.
    assert!(matches!(
        Passport::create(ann, "X2").save(&db).await,
        Err(Error::Postgres(_))
    ));

    ann.passport().set_number("X3").execute(&db).await?;
    assert_eq!(
        Passport::by_id(passport.id)
            .fetch(&db)
            .await?
            .unwrap()
            .number,
        "X3"
    );
    assert!(matches!(
        people[2].passport().set_number("X4").execute(&db).await,
        Err(Error::NotFound)
    ));

    // Deleting the owner deletes the passport (a mandatory reference).
    Person::by_id(ann.id).delete(&db).await?;
    assert!(Passport::by_id(passport.id).fetch(&db).await?.is_none());

    // A dangling reference fetches nothing, and updating through it is NotFound.
    let dangling = ManyToOne::<Person>::new(ann.id);
    assert!(dangling.fetch(&db).await?.is_none());
    assert!(matches!(
        dangling.row().set_name("x").execute(&db).await,
        Err(Error::NotFound)
    ));
    Ok(())
}

#[tokio::test]
async fn many_to_many_to_itself() -> Result<(), Error> {
    let (db, people) = people("relations_friends").await;
    let (ann, bob, cid) = (&people[1], &people[2], &people[3]);

    ann.add_friend(bob, &db).await?;
    ann.add_friend(cid, &db).await?;
    ann.add_friend(bob, &db).await?; // Already friends: nothing happens.
    cid.add_friend_of(bob, &db).await?; // bob → cid

    assert_eq!(names(&ann.friends(&db).await?), ["bob", "cid"]);
    assert_eq!(names(&bob.friends(&db).await?), ["cid"]);
    assert_eq!(names(&cid.friend_of(&db).await?), ["ann", "bob"]);
    assert!(ann.friend_of(&db).await?.is_empty());

    assert!(ann.remove_friend(bob, &db).await?);
    assert!(!ann.remove_friend(bob, &db).await?);
    assert!(cid.remove_friend_of(bob, &db).await?);
    assert_eq!(names(&cid.friend_of(&db).await?), ["ann"]);

    // Deleting a person removes their links.
    Person::by_id(cid.id).delete(&db).await?;
    assert!(ann.friends(&db).await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn many_to_many_with_extras() -> Result<(), Error> {
    let (db, people) = people("relations_clubs").await;
    let (ann, bob) = (&people[1], &people[2]);
    let chess = Club::create("chess").save(&db).await?;
    let go = Club::create("go").save(&db).await?;

    chess.add_member(ann, Role::Admin, Level::High, &db).await?;
    chess.add_member(bob, Role::Member, Level::Low, &db).await?;
    bob.add_club(&go, Role::Admin, Level::Low, &db).await?;

    let members = chess.members(&db).await?;
    let members = members
        .iter()
        .map(|(p, r, l)| (p.name.as_str(), *r, *l))
        .collect::<Vec<_>>();
    assert_eq!(
        members,
        [
            ("ann", Role::Admin, Level::High),
            ("bob", Role::Member, Level::Low)
        ]
    );

    let clubs = bob.clubs(&db).await?;
    let clubs = clubs
        .iter()
        .map(|(c, r, l)| (c.name.as_str(), *r, *l))
        .collect::<Vec<_>>();
    assert_eq!(
        clubs,
        [
            ("chess", Role::Member, Level::Low),
            ("go", Role::Admin, Level::Low)
        ]
    );

    // Adding again updates every extra value.
    bob.add_club(&chess, Role::Admin, Level::High, &db).await?;
    assert_eq!(chess.members(&db).await?[1].1, Role::Admin);
    assert_eq!(chess.members(&db).await?[1].2, Level::High);
    assert_eq!(chess.members(&db).await?.len(), 2);

    // Deleting a club removes its links.
    Club::by_id(chess.id).delete(&db).await?;
    assert_eq!(bob.clubs(&db).await?.len(), 1);
    Ok(())
}

/// Optional references take a `&` to the target, `None`, or an `Option`.
#[tokio::test]
async fn optional_reference_values() -> Result<(), Error> {
    let (db, people) = people("relations_optional_values").await;
    let boss = &people[0];
    let team = Team::create("core").save(&db).await?;

    let dan = Person::create("dan", boss, &team).save(&db).await?;
    assert_eq!(dan.manager.as_ref().map(|m| *m.id()), Some(boss.id));
    assert_eq!(team.members().count(&db).await?, 1);

    Person::by_id(dan.id)
        .set_team(None)
        .set_manager(None)
        .execute(&db)
        .await?;
    assert_eq!(Person::by_manager(None).count(&db).await?, 2);
    Person::by_id(dan.id)
        .set_manager(boss)
        .set_team(&team)
        .execute(&db)
        .await?;
    assert_eq!(boss.reports().count(&db).await?, 4);
    assert_eq!(
        Person::by_team(&team).first(&db).await?.unwrap().name,
        "dan"
    );
    Ok(())
}
