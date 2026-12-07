//! Transactions, savepoints and row locks.

mod common;

use std::time::Duration;

use ergol::Error;
use ergol::prelude::*;
use ergol::tokio_postgres::Client;

#[ergol]
#[derive(Debug)]
pub struct Account {
    #[id]
    pub id: i32,
    pub balance: i32,
}

async fn accounts(name: &str) -> Client {
    let db = common::db(name).await;
    for _ in 0..3 {
        Account::create(100).save(&db).await.unwrap();
    }
    db
}

async fn balance(db: &Client, id: i32) -> i32 {
    Account::by_id(id).fetch(db).await.unwrap().unwrap().balance
}

#[tokio::test]
async fn commit_and_rollback() -> Result<(), Error> {
    let mut db = accounts("transactions_commit").await;

    let tx = db.transaction().await?;
    let mut account = Account::by_id(1).fetch(&tx).await?.unwrap();
    account.balance = 50;
    account.save(&tx).await?;
    Account::by_id(2).set_balance(60).execute(&tx).await?;
    let account = account.into_inner();
    tx.commit().await?;
    assert_eq!((balance(&db, 1).await, balance(&db, 2).await), (50, 60));
    assert_eq!(account.balance, 50);

    let tx = db.transaction().await?;
    Account::by_id(1).set_balance(0).execute(&tx).await?;
    Account::create(7).save(&tx).await?;
    Account::by_id(3).delete(&tx).await?;
    tx.rollback().await?;
    assert_eq!(balance(&db, 1).await, 50);
    assert_eq!(Account::select().count(&db).await?, 3);
    Ok(())
}

#[tokio::test]
async fn abandoned_transactions_are_rolled_back() -> Result<(), Error> {
    let mut db = accounts("transactions_abandoned").await;

    async fn fails(db: &mut Client) -> Result<(), Error> {
        let tx = db.transaction().await?;
        Account::by_id(1).set_balance(0).execute(&tx).await?;
        Account::by_id(99).set_balance(0).execute(&tx).await?; // NotFound: `?` drops the transaction.
        tx.commit().await?;
        Ok(())
    }
    assert!(matches!(fails(&mut db).await, Err(Error::NotFound)));
    assert_eq!(balance(&db, 1).await, 100);
    Ok(())
}

#[tokio::test]
async fn savepoints() -> Result<(), Error> {
    let mut db = accounts("transactions_savepoints").await;

    let mut tx = db.transaction().await?;
    Account::by_id(1).set_balance(1).execute(&tx).await?;

    let savepoint = tx.savepoint("cancelled").await?;
    let mut account = Account::by_id(2).fetch(&savepoint).await?.unwrap();
    account.balance = 2;
    account.save(&savepoint).await?;
    Account::create(4).save(&savepoint).await?;
    savepoint.rollback().await?; // ROLLBACK TO SAVEPOINT

    let savepoint = tx.transaction().await?; // An anonymous savepoint.
    Account::by_id(3).set_balance(3).execute(&savepoint).await?;
    savepoint.commit().await?; // RELEASE SAVEPOINT

    // The transaction sees what was kept.
    assert_eq!(Account::select().count(&tx).await?, 3);
    tx.commit().await?;
    assert_eq!(
        (
            balance(&db, 1).await,
            balance(&db, 2).await,
            balance(&db, 3).await
        ),
        (1, 100, 3)
    );
    Ok(())
}

#[tokio::test]
async fn locks() -> Result<(), Error> {
    let name = "transactions_locks";
    let mut db = accounts(name).await;
    let other = common::connect(name).await;

    let tx = db.transaction().await?;
    assert!(Account::by_id(1).for_update().fetch(&tx).await?.is_some());

    // NOWAIT fails at once on a locked row, and works on the others.
    assert!(matches!(
        Account::by_id(1).nowait().fetch(&other).await,
        Err(Error::Postgres(_))
    ));
    assert!(Account::by_id(2).nowait().fetch(&other).await?.is_some());

    // SKIP LOCKED gives the rows that are not locked.
    let free = Account::select().skip_locked().execute(&other).await?;
    assert_eq!(free.iter().map(|a| a.id).collect::<Vec<_>>(), [2, 3]);
    assert!(
        Account::by_id(1)
            .skip_locked()
            .fetch(&other)
            .await?
            .is_none()
    );

    // FOR UPDATE waits for the lock; counting ignores it.
    assert_eq!(Account::select().for_update().count(&other).await?, 3);
    let waiting = async { Account::by_id(1).for_update().fetch(&other).await };
    tokio::pin!(waiting);
    assert!(
        tokio::time::timeout(Duration::from_millis(300), &mut waiting)
            .await
            .is_err(),
        "did not wait"
    );
    tx.commit().await?;
    assert!(
        tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .expect("still waiting")?
            .is_some()
    );
    Ok(())
}

/// Two concurrent withdrawals of 60 from 100: with the row locked, the second one sees the first.
#[tokio::test]
async fn concurrent_withdrawals() -> Result<(), Error> {
    let name = "transactions_withdrawals";
    let _db = accounts(name).await;

    async fn withdraw(name: &'static str) -> Result<bool, Error> {
        let mut db = common::connect(name).await;
        let tx = db.transaction().await?;
        let mut account = Account::by_id(1).for_update().fetch(&tx).await?.unwrap();
        // Leaves the other withdrawal time to read the balance, if it were not locked.
        tokio::time::sleep(Duration::from_millis(200)).await;
        let done = account.balance >= 60;
        if done {
            account.balance -= 60;
            account.save(&tx).await?;
        }
        tx.commit().await?;
        Ok(done)
    }

    let (a, b) = tokio::join!(withdraw(name), withdraw(name));
    let mut done = [a?, b?];
    done.sort();
    assert_eq!(done, [false, true]);
    assert_eq!(balance(&common::connect(name).await, 1).await, 40);
    Ok(())
}

#[tokio::test]
async fn streams_in_transactions() -> Result<(), Error> {
    let mut db = accounts("transactions_streams").await;
    let tx = db.transaction().await?;
    let mut rows = Account::select().for_update().stream(&tx)?.page_size(2);
    while let Some(account) = rows.next().await {
        let mut account = account?;
        account.balance += 1;
        account.save(&tx).await?;
    }
    tx.commit().await?;
    assert_eq!(Account::by_balance(101).count(&db).await?, 3);
    Ok(())
}
