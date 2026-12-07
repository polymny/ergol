//! Streams read every matching row once, in primary key order, page by page.

mod common;

use std::time::Duration;

use ergol::prelude::*;
use ergol::{Connection, Dialect, Error};

#[ergol]
#[derive(Debug)]
pub struct Item {
    #[id]
    pub id: i32,
    pub n: i32,
}

async fn items(name: &str, count: i32) -> Connection {
    let db = common::db(name).await;
    db.batch_execute(&format!(
        r#"WITH RECURSIVE g(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM g WHERE n < {count})
           INSERT INTO "items" ("n") SELECT n FROM g WHERE n <= {count}"#
    ))
    .await
    .unwrap();
    db
}

/// The ids read by streaming `many` in pages of `page_size`.
async fn read(many: item::Many, db: &Connection, page_size: u64) -> Vec<i32> {
    let mut rows = many.stream(db).unwrap().page_size(page_size);
    let mut ids = vec![];
    while let Some(row) = rows.next().await {
        ids.push(row.unwrap().id);
    }
    ids
}

#[tokio::test]
async fn pages_of_every_size() -> Result<(), Error> {
    let db = items("streams_pages", 10).await;
    let all = (1..=10).collect::<Vec<_>>();
    for page_size in [1, 2, 3, 9, 10, 11, 1000] {
        assert_eq!(
            read(Item::select(), &db, page_size).await,
            all,
            "page size {page_size}"
        );
    }
    // A page size of 0 is read as 1.
    assert_eq!(read(Item::select(), &db, 0).await, all);
    Ok(())
}

#[tokio::test]
async fn filters_and_limits() -> Result<(), Error> {
    let db = items("streams_filters", 10).await;
    let even = || Item::select().filter(item::n.is_in([2, 4, 6, 8, 10]));
    assert_eq!(read(even(), &db, 2).await, [2, 4, 6, 8, 10]);
    assert_eq!(read(even().limit(3), &db, 2).await, [2, 4, 6]);
    assert_eq!(read(even().limit(3), &db, 10).await, [2, 4, 6]);
    assert_eq!(read(even().limit(0), &db, 2).await, Vec::<i32>::new());
    assert_eq!(read(Item::by_n(7), &db, 2).await, [7]);
    assert_eq!(read(Item::by_n(70), &db, 2).await, Vec::<i32>::new());
    Ok(())
}

#[tokio::test]
async fn empty_table() -> Result<(), Error> {
    let db = items("streams_empty", 0).await;
    assert_eq!(read(Item::select(), &db, 5).await, Vec::<i32>::new());
    Ok(())
}

#[tokio::test]
async fn refuses_orders_and_offsets() -> Result<(), Error> {
    let db = items("streams_refuses", 1).await;
    assert!(matches!(
        Item::select().order_by(item::n.asc()).stream(&db),
        Err(Error::Unsupported(_))
    ));
    assert!(matches!(
        Item::select().offset(1).stream(&db),
        Err(Error::Unsupported(_))
    ));
    Ok(())
}

#[tokio::test]
async fn writes_on_the_same_connection() -> Result<(), Error> {
    // Enough rows to fill the buffers of the connection, if the stream were not paged.
    let db = items("streams_writes", 5000).await;
    let work = async {
        let mut rows = Item::select().stream(&db)?;
        let mut count = 0;
        while let Some(row) = rows.next().await {
            let mut row = row?;
            row.n = -row.n;
            row.save(&db).await?;
            Item::by_id(row.id).fetch(&db).await?;
            count += 1;
        }
        Ok::<_, Error>(count)
    };
    let count = tokio::time::timeout(Duration::from_secs(60), work)
        .await
        .expect("the stream is stuck")?;
    assert_eq!(count, 5000);
    assert_eq!(Item::select().filter(item::n.lt(0)).count(&db).await?, 5000);
    Ok(())
}

#[tokio::test]
async fn sees_changes_made_while_reading() -> Result<(), Error> {
    let db = items("streams_changes", 10).await;
    let mut rows = Item::select().stream(&db)?.page_size(3);
    let mut ids = vec![];
    while let Some(row) = rows.next().await {
        let id = row?.id;
        ids.push(id);
        if id == 2 {
            Item::by_id(8).delete(&db).await?; // Not read yet: not read.
            Item::by_id(1).delete(&db).await?; // Already read.
            Item::create(0).save(&db).await?; // After the end: read.
        }
    }
    assert_eq!(ids, [1, 2, 3, 4, 5, 6, 7, 9, 10, 11]);
    Ok(())
}

#[tokio::test]
async fn single_snapshot_in_a_repeatable_read_transaction() -> Result<(), Error> {
    let mut db = items("streams_snapshot", 10).await;
    let other = common::connect("streams_snapshot").await;
    let Connection::Postgres(db) = &mut db else {
        // SQLite transactions are serializable, and lock the database: nothing changes it while
        // a transaction reads.
        assert_eq!(common::dialect(), Dialect::Sqlite);
        return Ok(());
    };

    let tx = db
        .build_transaction()
        .isolation_level(ergol::tokio_postgres::IsolationLevel::RepeatableRead)
        .start()
        .await?;
    let mut rows = Item::select().stream(&tx)?.page_size(3);
    let mut ids = vec![];
    while let Some(row) = rows.next().await {
        let id = row?.id;
        ids.push(id);
        if id == 2 {
            // Another connection changes the table: the transaction does not see it.
            Item::by_id(8).delete(&other).await?;
            Item::create(0).save(&other).await?;
        }
    }
    tx.commit().await?;
    assert_eq!(ids, (1..=10).collect::<Vec<_>>());
    Ok(())
}
