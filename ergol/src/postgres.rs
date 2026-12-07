//! The Postgres backend, on tokio-postgres: a [`Client`], a [`Transaction`], or a deadpool
//! connection runs the queries.

use std::error::Error as StdError;

use bytes::{BufMut, BytesMut};
use postgres_protocol::types as pg;
use tokio_postgres::types::{FromSql, IsNull, Kind, ToSql, Type, to_sql_checked};
use tokio_postgres::{Client, GenericClient, NoTls, Transaction};

use crate::{Dialect, Error, Executor, Value};

type BoxError = Box<dyn StdError + Sync + Send>;

/// Microseconds and days between 1970-01-01, ergol's epoch, and 2000-01-01, Postgres's.
const EPOCH_MICROS: i64 = 946_684_800_000_000;
const EPOCH_DAYS: i32 = 10_957;

/// Connects to `url` (`host=... user=...` or `postgres://...`) without TLS, and drives the
/// connection on the current tokio runtime.
pub async fn connect(url: &str) -> Result<Client, Error> {
    let (client, connection) = tokio_postgres::connect(url, NoTls).await?;
    tokio::spawn(async move {
        if let Err(e) = connection.await {
            eprintln!("ergol: postgres connection error: {e}");
        }
    });
    Ok(client)
}

impl ToSql for Value {
    fn to_sql(&self, ty: &Type, out: &mut BytesMut) -> Result<IsNull, BoxError> {
        // Integers and floats are written with the width Postgres expects for the parameter.
        let int = |n: i64, out: &mut BytesMut| -> Result<IsNull, BoxError> {
            match *ty {
                Type::INT2 => i16::try_from(n)?.to_sql(ty, out),
                Type::INT4 => i32::try_from(n)?.to_sql(ty, out),
                _ => n.to_sql(ty, out),
            }
        };
        let float = |f: f64, out: &mut BytesMut| match *ty {
            Type::FLOAT4 => (f as f32).to_sql(ty, out),
            _ => f.to_sql(ty, out),
        };
        match self {
            Value::Null => return Ok(IsNull::Yes),
            Value::Bool(b) => return b.to_sql(ty, out),
            Value::I16(n) => return int((*n).into(), out),
            Value::I32(n) => return int((*n).into(), out),
            Value::I64(n) => return int(*n, out),
            Value::F32(f) => return float((*f).into(), out),
            Value::F64(f) => return float(*f, out),
            // Also the values of enum types, whose binary form is their text.
            Value::Text(s) => out.put_slice(s.as_bytes()),
            Value::Bytes(b) => out.put_slice(b),
            Value::Timestamp(t) | Value::TimestampTz(t) => {
                pg::timestamp_to_sql(t - EPOCH_MICROS, out)
            }
            Value::Date(d) => pg::date_to_sql(d - EPOCH_DAYS, out),
            Value::Time(t) => pg::time_to_sql(*t, out),
            Value::Uuid(u) => pg::uuid_to_sql(*u, out),
            Value::Json(s) => {
                if *ty == Type::JSONB {
                    out.put_u8(1);
                }
                out.put_slice(s.as_bytes());
            }
            Value::Inet(ip) => return ip.to_sql(ty, out),
        }
        Ok(IsNull::No)
    }

    fn accepts(_: &Type) -> bool {
        true
    }

    to_sql_checked!();
}

impl<'a> FromSql<'a> for Value {
    fn from_sql(ty: &Type, raw: &'a [u8]) -> Result<Value, BoxError> {
        Ok(match *ty {
            Type::BOOL => Value::Bool(pg::bool_from_sql(raw)?),
            Type::INT2 => Value::I16(pg::int2_from_sql(raw)?),
            Type::INT4 => Value::I32(pg::int4_from_sql(raw)?),
            Type::INT8 => Value::I64(pg::int8_from_sql(raw)?),
            Type::FLOAT4 => Value::F32(pg::float4_from_sql(raw)?),
            Type::FLOAT8 => Value::F64(pg::float8_from_sql(raw)?),
            Type::BYTEA => Value::Bytes(raw.to_vec()),
            Type::TIMESTAMP => Value::Timestamp(pg::timestamp_from_sql(raw)? + EPOCH_MICROS),
            Type::TIMESTAMPTZ => Value::TimestampTz(pg::timestamp_from_sql(raw)? + EPOCH_MICROS),
            Type::DATE => Value::Date(pg::date_from_sql(raw)? + EPOCH_DAYS),
            Type::TIME => Value::Time(pg::time_from_sql(raw)?),
            Type::UUID => Value::Uuid(pg::uuid_from_sql(raw)?),
            Type::JSON => Value::Json(String::from_sql(ty, raw)?),
            Type::JSONB => match raw.split_first() {
                Some((1, json)) => Value::Json(std::str::from_utf8(json)?.to_owned()),
                _ => return Err("unsupported JSONB version".into()),
            },
            Type::INET => Value::Inet(FromSql::from_sql(ty, raw)?),
            _ if matches!(ty.kind(), Kind::Enum(_)) || <&str as FromSql>::accepts(ty) => {
                Value::Text(std::str::from_utf8(raw)?.to_owned())
            }
            _ => return Err(format!("ergol cannot read values of type {ty}").into()),
        })
    }

    fn from_sql_null(_: &Type) -> Result<Value, BoxError> {
        Ok(Value::Null)
    }

    fn accepts(_: &Type) -> bool {
        true
    }
}

async fn query(
    client: &impl GenericClient,
    sql: &str,
    params: Vec<Value>,
) -> Result<Vec<Vec<Value>>, Error> {
    let params = params.iter().map(|p| p as _).collect::<Vec<_>>();
    let rows = client.query(sql, &params).await?;
    rows.iter()
        .map(|row| (0..row.len()).map(|i| Ok(row.try_get(i)?)).collect())
        .collect()
}

async fn execute(client: &impl GenericClient, sql: &str, params: Vec<Value>) -> Result<u64, Error> {
    let params = params.iter().map(|p| p as _).collect::<Vec<_>>();
    Ok(client.execute(sql, &params).await?)
}

/// Implements [`Executor`] for types that give a `GenericClient` with `$client`.
macro_rules! executors {
    ($($(#[$cfg:meta])* <$($lt:lifetime)?> $ty:ty => |$self:ident| $client:expr;)*) => {
        $(
            $(#[$cfg])*
            impl<$($lt)?> Executor for $ty {
                fn dialect(&self) -> Dialect {
                    Dialect::Postgres
                }

                async fn query(&self, sql: &str, params: Vec<Value>) -> Result<Vec<Vec<Value>>, Error> {
                    let $self = self;
                    query($client, sql, params).await
                }

                async fn execute(&self, sql: &str, params: Vec<Value>) -> Result<u64, Error> {
                    let $self = self;
                    execute($client, sql, params).await
                }

                async fn batch_execute(&self, sql: &str) -> Result<(), Error> {
                    let $self = self;
                    Ok(GenericClient::batch_execute($client, sql).await?)
                }
            }
        )*
    };
}

executors! {
    <> Client => |c| c;
    <'a> Transaction<'a> => |c| c;
    #[cfg(feature = "deadpool-postgres-0_13")]
    <> deadpool_postgres_0_13::Object => |c| &***c;
    #[cfg(feature = "deadpool-postgres-0_13")]
    <'a> deadpool_postgres_0_13::Transaction<'a> => |c| &**c;
}
