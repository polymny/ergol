//! Updates and deletes through `One` and `Many`, without loading the rows.

mod common;

use ergol::Error;
use ergol::prelude::*;
use ergol::tokio_postgres::Client;

#[ergol]
#[derive(Debug)]
pub struct Account {
    #[id]
    pub id: i32,
    #[unique]
    pub email: String,
    pub name: String,
    pub credits: i32,
    pub note: Option<String>,
}

async fn accounts(name: &str) -> Client {
    let db = common::db(name).await;
    for (email, name, credits) in [
        ("a@x", "Ann", 1),
        ("b@x", "Bob", 2),
        ("c@x", "Bob", 3),
        ("d@x", "Dan", 4),
    ] {
        Account::create(email, name, credits, None)
            .save(&db)
            .await
            .unwrap();
    }
    db
}

async fn credits(db: &Client) -> Vec<(i32, i32)> {
    let accounts = Account::select()
        .order_by(account::id.asc())
        .execute(db)
        .await
        .unwrap();
    accounts.iter().map(|a| (a.id, a.credits)).collect()
}

#[tokio::test]
async fn one() -> Result<(), Error> {
    let db = accounts("handles_one").await;

    assert_eq!(Account::by_id(2).set_credits(20).execute(&db).await?, 1);
    assert_eq!(
        Account::by_email("c@x")
            .set_credits(30)
            .set_note(Some("vip".into()))
            .execute(&db)
            .await?,
        1
    );
    assert_eq!(credits(&db).await, [(1, 1), (2, 20), (3, 30), (4, 4)]);
    assert_eq!(
        Account::by_id(3).fetch(&db).await?.unwrap().note.as_deref(),
        Some("vip")
    );

    // The last value set for a column wins.
    Account::by_id(1)
        .set_credits(5)
        .set_credits(6)
        .execute(&db)
        .await?;
    assert_eq!(Account::by_id(1).fetch(&db).await?.unwrap().credits, 6);

    assert!(matches!(
        Account::by_id(99).set_credits(0).execute(&db).await,
        Err(Error::NotFound)
    ));
    assert!(matches!(
        Account::by_email("zz").delete(&db).await,
        Err(Error::NotFound)
    ));

    Account::by_email("d@x").delete(&db).await?;
    assert!(Account::by_id(4).fetch(&db).await?.is_none());
    assert!(matches!(
        Account::by_id(4).delete(&db).await,
        Err(Error::NotFound)
    ));
    assert_eq!(credits(&db).await, [(1, 6), (2, 20), (3, 30)]);
    Ok(())
}

#[tokio::test]
async fn many() -> Result<(), Error> {
    let db = accounts("handles_many").await;

    assert_eq!(
        Account::by_name("Bob").set_credits(0).execute(&db).await?,
        2
    );
    assert_eq!(credits(&db).await, [(1, 1), (2, 0), (3, 0), (4, 4)]);

    // Nothing matches: zero rows, not an error.
    assert_eq!(
        Account::by_name("Zoe").set_credits(9).execute(&db).await?,
        0
    );
    assert_eq!(Account::by_name("Zoe").delete(&db).await?, 0);

    let rich = Account::select().filter(account::credits.ge(1));
    assert_eq!(rich.set_note(Some("rich".into())).execute(&db).await?, 2);
    assert_eq!(Account::by_note(Some("rich".into())).count(&db).await?, 2);

    // Filters combine with the column of `by_`.
    assert_eq!(
        Account::by_name("Bob")
            .filter(account::id.eq(3))
            .set_credits(7)
            .execute(&db)
            .await?,
        1
    );
    assert_eq!(credits(&db).await, [(1, 1), (2, 0), (3, 7), (4, 4)]);

    assert_eq!(Account::by_note(Some("rich".into())).delete(&db).await?, 2);
    assert_eq!(credits(&db).await, [(2, 0), (3, 7)]);

    // Every row.
    assert_eq!(Account::select().set_credits(1).execute(&db).await?, 2);
    assert_eq!(Account::select().delete(&db).await?, 2);
    assert_eq!(Account::select().count(&db).await?, 0);
    Ok(())
}

#[tokio::test]
async fn unsupported() -> Result<(), Error> {
    let db = accounts("handles_unsupported").await;
    // Postgres has no UPDATE or DELETE with a limit or an order: refused, nothing changes.
    let update = Account::select()
        .order_by(account::id.asc())
        .limit(1)
        .set_credits(0)
        .execute(&db)
        .await;
    assert!(matches!(update, Err(Error::Unsupported(_))));
    assert!(matches!(
        Account::select().offset(1).delete(&db).await,
        Err(Error::Unsupported(_))
    ));
    assert!(matches!(
        Account::select().limit(1).delete(&db).await,
        Err(Error::Unsupported(_))
    ));
    assert_eq!(credits(&db).await, [(1, 1), (2, 2), (3, 3), (4, 4)]);
    Ok(())
}

#[tokio::test]
async fn tracked_copies_see_handle_updates_after_fetch() -> Result<(), Error> {
    let db = accounts("handles_tracked").await;
    let mut loaded = Account::by_id(1).fetch(&db).await?.unwrap();
    Account::by_id(1).set_name("Annie").execute(&db).await?;

    // The loaded copy does not know, but only writes what it changed.
    loaded.credits = 100;
    loaded.save(&db).await?;
    let account = Account::by_id(1).fetch(&db).await?.unwrap();
    assert_eq!((account.name.as_str(), account.credits), ("Annie", 100));
    Ok(())
}

/// Optional columns take a value, `None`, an `Option`, or a `&str` for a text column.
#[tokio::test]
async fn optional_values() -> Result<(), Error> {
    let db = accounts("handles_optional").await;
    let note = |id| {
        let db = &db;
        async move {
            Account::by_id(id)
                .fetch(db)
                .await
                .unwrap()
                .unwrap()
                .note
                .clone()
        }
    };

    Account::create("e@x", "Eve", 5, "created")
        .save(&db)
        .await?;
    assert_eq!(note(5).await.as_deref(), Some("created"));

    Account::by_id(1).set_note("str").execute(&db).await?;
    assert_eq!(note(1).await.as_deref(), Some("str"));
    Account::by_id(1)
        .set_note(String::from("string"))
        .execute(&db)
        .await?;
    assert_eq!(note(1).await.as_deref(), Some("string"));
    Account::by_id(1).set_note(None).execute(&db).await?;
    assert_eq!(note(1).await, None);
    let maybe: Option<String> = Some("variable".into());
    Account::by_id(1).set_note(maybe).execute(&db).await?;
    assert_eq!(note(1).await.as_deref(), Some("variable"));
    Account::by_id(1)
        .set_note(Some("some".to_owned()))
        .execute(&db)
        .await?;
    assert_eq!(note(1).await.as_deref(), Some("some"));

    assert_eq!(Account::by_note("some").count(&db).await?, 1);
    assert_eq!(Account::by_note(None).count(&db).await?, 3);
    assert_eq!(
        Account::select()
            .filter(account::note.is_null())
            .set_note("filled")
            .execute(&db)
            .await?,
        3
    );
    assert_eq!(Account::by_note("filled").count(&db).await?, 3);
    Ok(())
}
