//! Filters, orders, limits and counts give the rows they should.

mod common;

use ergol::prelude::*;
use ergol::{Connection, Dialect, Error};

#[derive(DbEnum, Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Cat,
    Dog,
    Bird,
}

#[ergol]
#[derive(Debug)]
pub struct Animal {
    #[id]
    pub id: i32,
    #[unique]
    pub name: String,
    pub kind: Kind,
    pub age: Option<i32>,
    pub weight: f64,
}

/// Ten animals: id 1 to 10, named a0 to a9, of kinds cat, dog, bird, cat, ..., aged id (none for
/// multiples of 4), weighing id / 2.
async fn animals(name: &str) -> Connection {
    let db = common::db(name).await;
    for i in 1..=10 {
        let kind = [Kind::Cat, Kind::Dog, Kind::Bird][(i - 1) as usize % 3];
        let age = (i % 4 != 0).then_some(i);
        Animal::create(format!("a{}", i - 1), kind, age, i as f64 / 2.0)
            .save(&db)
            .await
            .unwrap();
    }
    db
}

fn ids(animals: Vec<Tracked<Animal>>) -> Vec<i32> {
    animals.iter().map(|a| a.id).collect()
}

#[tokio::test]
async fn comparisons() -> Result<(), Error> {
    let db = animals("queries_comparisons").await;
    let db = &db;
    let select = |f| async move {
        ids(Animal::select()
            .filter(f)
            .order_by(animal::id.asc())
            .execute(db)
            .await
            .unwrap())
    };

    assert_eq!(select(animal::id.eq(3)).await, [3]);
    assert_eq!(select(animal::id.ne(3)).await, [1, 2, 4, 5, 6, 7, 8, 9, 10]);
    assert_eq!(select(animal::id.lt(3)).await, [1, 2]);
    assert_eq!(select(animal::id.le(3)).await, [1, 2, 3]);
    assert_eq!(select(animal::id.gt(8)).await, [9, 10]);
    assert_eq!(select(animal::id.ge(8)).await, [8, 9, 10]);
    assert_eq!(select(animal::weight.gt(4.0)).await, [9, 10]);
    assert_eq!(select(animal::kind.eq(Kind::Bird)).await, [3, 6, 9]);
    assert_eq!(select(animal::kind.ne(Kind::Cat)).await, [2, 3, 5, 6, 8, 9]);
    assert_eq!(
        select(animal::name.is_in(["a0", "a9", "zz"])).await,
        [1, 10]
    );
    assert_eq!(
        select(animal::kind.is_in([Kind::Dog, Kind::Bird])).await,
        [2, 3, 5, 6, 8, 9]
    );
    assert_eq!(
        select(animal::id.is_in(Vec::<i32>::new())).await,
        Vec::<i32>::new()
    );
    assert_eq!(select(animal::name.like("a1%")).await, [2]);
    assert_eq!(select(animal::name.like("A1")).await, Vec::<i32>::new());
    assert_eq!(select(animal::name.ilike("A1")).await, [2]);
    assert_eq!(select(animal::name.like("a_")).await.len(), 10);
    assert_eq!(select(animal::name.like(r"a\_")).await, Vec::<i32>::new());
    assert_eq!(select(animal::name.ilike("%")).await.len(), 10);
    Ok(())
}

#[tokio::test]
async fn nulls() -> Result<(), Error> {
    let db = animals("queries_nulls").await;
    let db = &db;
    let select = |f| async move {
        ids(Animal::select()
            .filter(f)
            .order_by(animal::id.asc())
            .execute(db)
            .await
            .unwrap())
    };

    assert_eq!(select(animal::age.is_null()).await, [4, 8]);
    assert_eq!(select(animal::age.is_not_null()).await.len(), 8);
    assert_eq!(select(animal::age.eq(5)).await, [5]);
    // Comparing to None finds the null values, like `is_null`.
    assert_eq!(select(animal::age.eq(None)).await, [4, 8]);
    assert_eq!(select(animal::age.ne(None)).await.len(), 8);
    // A null value is different from any other value.
    assert_eq!(
        select(animal::age.ne(5)).await,
        [1, 2, 3, 4, 6, 7, 8, 9, 10]
    );
    assert_eq!(ids(Animal::by_age(None).execute(db).await?), [4, 8]);
    Ok(())
}

#[tokio::test]
async fn combinations() -> Result<(), Error> {
    let db = animals("queries_combinations").await;
    let db = &db;
    let select = |f| async move {
        ids(Animal::select()
            .filter(f)
            .order_by(animal::id.asc())
            .execute(db)
            .await
            .unwrap())
    };

    assert_eq!(select(animal::id.gt(2).and(animal::id.lt(5))).await, [3, 4]);
    assert_eq!(select(animal::id.lt(2).or(animal::id.gt(9))).await, [1, 10]);
    assert_eq!(select(!animal::id.lt(9)).await, [9, 10]);
    // (id < 3 or id > 8) and kind = cat
    let filter = animal::id
        .lt(3)
        .or(animal::id.gt(8))
        .and(animal::kind.eq(Kind::Cat));
    assert_eq!(select(filter).await, [1, 10]);
    // id < 3 or (id > 8 and kind = cat)
    let filter = animal::id
        .lt(3)
        .or(animal::id.gt(8).and(animal::kind.eq(Kind::Cat)));
    assert_eq!(select(filter).await, [1, 2, 10]);
    // Successive filters are combined with `and`.
    let many = Animal::select()
        .filter(animal::id.gt(2))
        .filter(animal::id.lt(5))
        .filter(!animal::age.is_null());
    assert_eq!(ids(many.execute(db).await?), [3]);
    Ok(())
}

#[tokio::test]
async fn order_limit_offset_count_first() -> Result<(), Error> {
    let db = animals("queries_order").await;

    let by_kind_then_id = Animal::select()
        .order_by(animal::kind.asc())
        .order_by(animal::id.desc());
    // Postgres sorts enums in the order of their variants, SQLite as text.
    let (cats, dogs, birds) = ([10, 7, 4, 1], [8, 5, 2], [9, 6, 3]);
    let expected = match common::dialect() {
        Dialect::Postgres => [&cats[..], &dogs, &birds].concat(),
        Dialect::Sqlite => [&birds[..], &cats, &dogs].concat(),
    };
    assert_eq!(ids(by_kind_then_id.execute(&db).await?), expected);

    let page = Animal::select()
        .order_by(animal::weight.desc())
        .limit(3)
        .offset(2);
    assert_eq!(ids(page.execute(&db).await?), [8, 7, 6]);

    assert_eq!(Animal::select().count(&db).await?, 10);
    let count = Animal::select()
        .filter(animal::kind.eq(Kind::Cat))
        .order_by(animal::id.asc())
        .limit(1)
        .offset(3);
    assert_eq!(
        count.count(&db).await?,
        4,
        "count ignores the order, limit and offset"
    );

    let first = Animal::select()
        .order_by(animal::id.desc())
        .first(&db)
        .await?
        .unwrap();
    assert_eq!(first.id, 10);
    assert!(
        Animal::select()
            .filter(animal::id.gt(100))
            .first(&db)
            .await?
            .is_none()
    );
    assert_eq!(
        ids(Animal::select().limit(0).execute(&db).await?),
        Vec::<i32>::new()
    );
    Ok(())
}

#[tokio::test]
async fn by_columns() -> Result<(), Error> {
    let db = animals("queries_by").await;
    assert_eq!(Animal::by_id(3).fetch(&db).await?.unwrap().name, "a2");
    assert_eq!(Animal::by_name("a2").fetch(&db).await?.unwrap().id, 3);
    assert!(Animal::by_name("nope").fetch(&db).await?.is_none());
    assert_eq!(
        ids(Animal::by_kind(Kind::Dog)
            .order_by(animal::id.asc())
            .execute(&db)
            .await?),
        [2, 5, 8]
    );
    assert_eq!(
        Animal::by_kind(Kind::Dog)
            .filter(animal::id.gt(2))
            .count(&db)
            .await?,
        2
    );
    assert_eq!(Animal::by_weight(2.5).first(&db).await?.unwrap().id, 5);
    Ok(())
}

#[tokio::test]
async fn database_errors_are_errors() -> Result<(), Error> {
    let db = animals("queries_errors").await;
    // Unique violation.
    let duplicate = Animal::create("a0", Kind::Cat, None, 0.0).save(&db).await;
    assert!(common::database_error(&duplicate));
    let rename = Animal::by_id(2).set_name("a0").execute(&db).await;
    assert!(common::database_error(&rename));
    // The connection is still usable.
    assert_eq!(Animal::select().count(&db).await?, 10);
    Ok(())
}

#[tokio::test]
async fn like_patterns() -> Result<(), Error> {
    let db = common::db("queries_like").await;
    for name in ["x[*]?", "xa", "X%"] {
        Animal::create(name, Kind::Cat, None, 0.0).save(&db).await?;
    }
    let names = |filter| async {
        let animals = Animal::select()
            .filter(filter)
            .order_by(animal::id.asc())
            .execute(&db)
            .await
            .unwrap();
        animals.iter().map(|a| a.name.clone()).collect::<Vec<_>>()
    };
    // The characters special to SQLite's GLOB are not special in a LIKE pattern.
    assert_eq!(names(animal::name.like("x[*]?")).await, ["x[*]?"]);
    assert_eq!(names(animal::name.like("x%")).await, ["x[*]?", "xa"]);
    assert_eq!(names(animal::name.like(r"X\%")).await, ["X%"]);
    assert_eq!(names(animal::name.like(r"X\a")).await, Vec::<String>::new());
    assert_eq!(names(animal::name.ilike("x%")).await.len(), 3);
    assert_eq!(names(animal::name.ilike(r"x\%")).await, ["X%"]);
    Ok(())
}
