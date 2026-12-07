//! Every supported type goes to the database and comes back unchanged; `Tracked` behaves.

mod common;

use std::net::IpAddr;
use std::time::{Duration, SystemTime};

use ergol::prelude::*;
use ergol::schema::Type;
use ergol::{Dialect, Error, Json, SqlType};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Point {
    x: f64,
    y: f64,
}

#[derive(DbEnum, Debug, Clone, Copy, PartialEq)]
pub enum Status {
    Draft,
    InReview,
    HTTPError,
}

/// An enum named after an SQL keyword.
#[derive(DbEnum, Debug, Clone, Copy, PartialEq)]
pub enum Order {
    First,
}

#[ergol]
#[derive(Debug, Clone, PartialEq)]
pub struct Everything {
    #[id]
    pub id: i64,
    pub boolean: bool,
    pub small: i16,
    pub int: i32,
    pub big: i64,
    pub float: f32,
    pub double: f64,
    pub text: String,
    pub bytes: Vec<u8>,
    pub system_time: SystemTime,
    pub ip: IpAddr,
    pub json: serde_json::Value,
    pub typed_json: Json<Point>,
    pub naive_date_time: chrono::NaiveDateTime,
    pub utc: chrono::DateTime<chrono::Utc>,
    pub fixed: chrono::DateTime<chrono::FixedOffset>,
    pub naive_date: chrono::NaiveDate,
    pub naive_time: chrono::NaiveTime,
    pub offset_date_time: time::OffsetDateTime,
    pub date: time::Date,
    pub uuid: uuid::Uuid,
    pub status: Status,
    pub order: Order,
    pub maybe_int: Option<i32>,
    pub maybe_text: Option<String>,
    pub maybe_utc: Option<chrono::DateTime<chrono::Utc>>,
    pub maybe_status: Option<Status>,
}

/// SQL keywords as table and column names, and a raw identifier.
#[ergol(table = "select")]
#[derive(Debug)]
pub struct Keywords {
    #[id]
    pub id: uuid::Uuid,
    pub user: String,
    pub group: i32,
    pub r#type: String,
}

/// Nothing but a primary key.
#[ergol]
#[derive(Debug)]
pub struct Bare {
    #[id]
    pub id: i32,
}

fn sample() -> NewEverything {
    // Postgres stores microseconds: build values that survive the round trip.
    let utc = chrono::DateTime::from_timestamp(1_700_000_000, 123_456_000).unwrap();
    Everything::create(
        true,
        -12i16,
        i32::MIN,
        i64::MAX,
        1.5f32,
        -2.25f64,
        "héllo 'quoted' \"double\" \\ $1 ; DROP TABLE everythings; --",
        vec![0u8, 1, 255],
        SystemTime::UNIX_EPOCH + Duration::from_micros(1_700_000_000_123_456),
        "::1".parse::<IpAddr>().unwrap(),
        serde_json::json!({"a": [1, 2, {"b": null}]}),
        Json(Point { x: 1.0, y: -1.0 }),
        utc.naive_utc(),
        utc,
        utc.with_timezone(&chrono::FixedOffset::east_opt(3600).unwrap()),
        chrono::NaiveDate::from_ymd_opt(2024, 2, 29).unwrap(),
        chrono::NaiveTime::from_hms_micro_opt(23, 59, 59, 999_999).unwrap(),
        time::OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap(),
        time::Date::from_calendar_date(1999, time::Month::December, 31).unwrap(),
        uuid::Uuid::new_v4(),
        Status::HTTPError,
        Order::First,
        None,
        Some("".to_owned()),
        Some(utc),
        Some(Status::InReview),
    )
}

#[tokio::test]
async fn every_type_round_trips() -> Result<(), Error> {
    let db = common::db("types_round_trip").await;
    let inserted = sample().save(&db).await?;
    let fetched = Everything::by_id(inserted.id).fetch(&db).await?.unwrap();
    assert_eq!(*fetched, *inserted);
    assert_eq!(
        fetched.text,
        "héllo 'quoted' \"double\" \\ $1 ; DROP TABLE everythings; --"
    );

    // Every column can be filtered on with the value it holds.
    let e = &*fetched;
    let count = Everything::select()
        .filter(everything::text.eq(e.text.clone()))
        .filter(everything::bytes.eq(e.bytes.clone()))
        .filter(everything::system_time.eq(e.system_time))
        .filter(everything::ip.eq(e.ip))
        .filter(everything::utc.eq(e.utc))
        .filter(everything::fixed.eq(e.fixed))
        .filter(everything::uuid.eq(e.uuid))
        .filter(everything::status.eq(Status::HTTPError))
        .filter(everything::order.eq(Order::First))
        .filter(everything::maybe_status.eq(Status::InReview))
        .count(&db)
        .await?;
    assert_eq!(count, 1);
    Ok(())
}

#[tokio::test]
async fn enum_values_are_snake_case() -> Result<(), Error> {
    let db = common::db("types_enum_values").await;
    let variants = ["draft", "in_review", "http_error"]
        .map(str::to_owned)
        .to_vec();
    match common::dialect() {
        Dialect::Postgres => {
            let enums = common::catalog(&db).await.enums;
            assert!(
                enums.contains(&("status".to_owned(), variants.clone())),
                "{enums:?}"
            );
        }
        // A check constraint refuses the other values.
        Dialect::Sqlite => {
            sample().save(&db).await?;
            let update = db.batch_execute(r#"UPDATE "everythings" SET "status" = 'other'"#);
            assert!(common::database_error(&update.await));
        }
    }
    let name = "status".to_owned();
    assert_eq!(Status::column_type().ty, Type::Enum { name, variants });
    assert!(matches!(Order::column_type().ty, Type::Enum { name, .. } if name == "order"));
    Ok(())
}

#[tokio::test]
async fn options_can_be_set_and_cleared() -> Result<(), Error> {
    let db = common::db("types_options").await;
    let mut e = sample().save(&db).await?;
    e.maybe_int = Some(3);
    e.maybe_text = None;
    e.maybe_status = None;
    e.save(&db).await?;
    let fetched = Everything::by_id(e.id).fetch(&db).await?.unwrap();
    assert_eq!(
        (
            fetched.maybe_int,
            fetched.maybe_text.clone(),
            fetched.maybe_status
        ),
        (Some(3), None, None)
    );

    Everything::by_id(e.id)
        .set_maybe_int(None)
        .set_maybe_status(Status::Draft)
        .execute(&db)
        .await?;
    let fetched = Everything::by_id(e.id).fetch(&db).await?.unwrap();
    assert_eq!(
        (fetched.maybe_int, fetched.maybe_status),
        (None, Some(Status::Draft))
    );
    Ok(())
}

#[tokio::test]
async fn keywords_and_raw_identifiers() -> Result<(), Error> {
    let db = common::db("types_keywords").await;
    assert_eq!(<Keywords as Entity>::TABLE, "select");
    assert_eq!(
        <Keywords as Entity>::COLUMNS,
        ["id", "user", "group", "type"]
    );

    let k = Keywords::create("u", 1, "t").save(&db).await?;
    Keywords::by_id(k.id)
        .set_type("t2")
        .set_group(2)
        .execute(&db)
        .await?;
    let mut k = Keywords::by_user("u").first(&db).await?.unwrap();
    assert_eq!((k.group, k.r#type.as_str()), (2, "t2"));
    k.r#type = "t3".into();
    k.save(&db).await?;
    let k = Keywords::select()
        .filter(keywords::r#type.eq("t3"))
        .order_by(keywords::group.desc())
        .first(&db)
        .await?;
    assert!(k.is_some());
    Ok(())
}

#[tokio::test]
async fn bare_entity() -> Result<(), Error> {
    let db = common::db("types_bare").await;
    let a = Bare::create().save(&db).await?;
    let b = Bare::create().save(&db).await?;
    assert_eq!((a.id, b.id), (1, 2));
    assert_eq!(Bare::select().count(&db).await?, 2);
    Bare::by_id(1).delete(&db).await?;
    assert_eq!(Bare::select().execute(&db).await?.len(), 1);
    Ok(())
}

#[tokio::test]
async fn tracked_saves_only_changes() -> Result<(), Error> {
    let db = common::db("types_tracked").await;
    let mut e = sample().save(&db).await?;

    // Nothing changed: nothing to save, even if the row is gone.
    assert!(e.changed_columns().is_empty());
    Everything::by_id(e.id).delete(&db).await?;
    e.save(&db).await?;

    // Something changed and the row is gone: NotFound.
    e.int = 1;
    assert!(matches!(e.save(&db).await, Err(Error::NotFound)));

    let mut e = sample().save(&db).await?;
    e.int = 1;
    e.int = i32::MIN; // Back to the loaded value.
    assert!(e.changed_columns().is_empty());

    e.text = "changed".into();
    e.status = Status::Draft;
    assert_eq!(e.changed_columns(), ["text", "status"]);
    e.save(&db).await?;
    assert!(e.changed_columns().is_empty());

    // Changing the id does not move the row: it is only updated through its loaded id.
    let id = e.id;
    e.id = 1_000;
    e.small = 7;
    e.save(&db).await?;
    assert_eq!(Everything::by_id(id).fetch(&db).await?.unwrap().small, 7);
    assert!(Everything::by_id(1_000i64).fetch(&db).await?.is_none());

    let k = Keywords::create("u", 1, "t").save(&db).await?;
    assert_eq!(k.into_inner().user, "u");
    Ok(())
}

#[tokio::test]
async fn tracked_deletes_by_loaded_id() -> Result<(), Error> {
    let db = common::db("types_tracked_delete").await;
    let mut e = sample().save(&db).await?;
    let id = e.id;
    e.id = -1;
    e.delete(&db).await?;
    assert!(Everything::by_id(id).fetch(&db).await?.is_none());
    Ok(())
}

/// Columns are read by name, whatever their order in the table: here `text` and `int` are moved
/// to the end of the table, as a migration adding them would.
#[tokio::test]
async fn columns_are_read_whatever_their_order() -> Result<(), Error> {
    let db = common::db("types_column_order").await;
    let e = sample().save(&db).await?;
    db.batch_execute(
        r#"ALTER TABLE "everythings" DROP COLUMN "text";
           ALTER TABLE "everythings" ADD COLUMN "text" TEXT NOT NULL DEFAULT 'moved';
           ALTER TABLE "everythings" DROP COLUMN "int";
           ALTER TABLE "everythings" ADD COLUMN "int" INTEGER NOT NULL DEFAULT 7;"#,
    )
    .await?;
    let fetched = Everything::by_id(e.id).fetch(&db).await?.unwrap();
    assert_eq!((fetched.text.as_str(), fetched.int), ("moved", 7));
    assert_eq!(
        (fetched.small, fetched.big, fetched.boolean),
        (-12, i64::MAX, true)
    );
    Ok(())
}

/// A value the enum does not know (added to the database by a newer version) is an error.
#[tokio::test]
async fn unknown_enum_values_are_errors() -> Result<(), Error> {
    let db = common::db("types_unknown_enum").await;
    let e = sample().save(&db).await?;
    match common::dialect() {
        Dialect::Postgres => {
            // In two statements: a new enum value cannot be used in the transaction that adds it.
            db.batch_execute(r#"ALTER TYPE "status" ADD VALUE 'archived';"#)
                .await?;
            db.batch_execute(r#"UPDATE "everythings" SET "status" = 'archived';"#)
                .await?;
        }
        Dialect::Sqlite => {
            db.batch_execute(
                r#"PRAGMA ignore_check_constraints = ON;
                   UPDATE "everythings" SET "status" = 'archived';"#,
            )
            .await?;
        }
    }
    let error = Everything::by_id(e.id)
        .fetch(&db)
        .await
        .unwrap_err()
        .to_string();
    assert!(
        error.contains(r#"unknown value "archived" for the enum status"#),
        "{error}"
    );
    Ok(())
}
