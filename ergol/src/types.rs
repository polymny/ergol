use std::net::IpAddr;
use std::time::{Duration, SystemTime};

use crate::schema::{ColumnType, Type};
use crate::{Error, Value};

/// A Rust type that can be stored in a column.
///
/// Implement it to store your own types, converting them to one of the [`Value`]s that the
/// backends know; fieldless enums can derive [`DbEnum`](crate::DbEnum) instead.
pub trait SqlType: Sized {
    /// The type of a column holding this type, nullable for an `Option`.
    fn column_type() -> ColumnType;

    /// The value sent to the database.
    fn to_value(&self) -> Value;

    /// Converts a value read from the database. With SQLite, it may be the form SQLite stores it
    /// in (see [`Value`]): the `Value::into_*` methods accept both.
    fn from_value(value: Value) -> Result<Self, Error>;
}

/// A value for an optional column of type `Option<T>`: a `T`, `None`, an `Option<T>`, a `&str`
/// for an `Option<String>`, or a `&User` for an `Option<ManyToOne<User>>`.
///
/// The setters of optional columns take it, so that `set_note("x")` works where
/// `impl Into<Option<String>>` would need `Some("x".into())`.
pub trait IntoOption<T> {
    /// Converts into an `Option<T>`.
    fn into_option(self) -> Option<T>;
}

impl<T> IntoOption<T> for T {
    fn into_option(self) -> Option<T> {
        Some(self)
    }
}

impl<T> IntoOption<T> for Option<T> {
    fn into_option(self) -> Option<T> {
        self
    }
}

impl IntoOption<String> for &str {
    fn into_option(self) -> Option<String> {
        Some(self.to_owned())
    }
}

impl<T: SqlType> SqlType for Option<T> {
    fn column_type() -> ColumnType {
        T::column_type().nullable()
    }

    fn to_value(&self) -> Value {
        self.as_ref().map_or(Value::Null, T::to_value)
    }

    fn from_value(value: Value) -> Result<Self, Error> {
        match value {
            Value::Null => Ok(None),
            v => T::from_value(v).map(Some),
        }
    }
}

/// `$ty` is stored in a column of type `$sql`, sent as `$to` and read with `$from`.
macro_rules! sql_types {
    ($($(#[$cfg:meta])* $ty:ty => $sql:ident, |$v:ident| $to:expr, |$value:ident| $from:expr;)*) => {
        $(
            $(#[$cfg])*
            impl SqlType for $ty {
                fn column_type() -> ColumnType {
                    ColumnType::new(Type::$sql)
                }

                fn to_value(&self) -> Value {
                    let $v = self;
                    $to
                }

                fn from_value($value: Value) -> Result<Self, Error> {
                    $from
                }
            }
        )*
    };
}

#[allow(dead_code)]
fn out_of_range(what: &str) -> Error {
    Error::Decode(format!("{what} out of range"))
}

fn system_time(micros: i64) -> SystemTime {
    let d = Duration::from_micros(micros.unsigned_abs());
    match micros {
        0.. => SystemTime::UNIX_EPOCH + d,
        _ => SystemTime::UNIX_EPOCH - d,
    }
}

fn micros(t: &SystemTime) -> i64 {
    match t.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => d.as_micros() as i64,
        Err(e) => -(e.duration().as_micros() as i64),
    }
}

sql_types! {
    bool => Bool, |v| Value::Bool(*v), |v| v.into_bool();
    i16 => SmallInt, |v| Value::I16(*v), |v| v.into_int();
    i32 => Integer, |v| Value::I32(*v), |v| v.into_int();
    i64 => BigInt, |v| Value::I64(*v), |v| v.into_i64();
    f32 => Real, |v| Value::F32(*v), |v| v.into_f64().map(|f| f as f32);
    f64 => Double, |v| Value::F64(*v), |v| v.into_f64();
    String => Text, |v| Value::Text(v.clone()), |v| v.into_string();
    Vec<u8> => Bytes, |v| Value::Bytes(v.clone()), |v| v.into_bytes();
    SystemTime => TimestampTz, |v| Value::TimestampTz(micros(v)),
        |v| v.into_timestamp_tz().map(system_time);
    IpAddr => Inet, |v| Value::Inet(*v), |v| v.into_inet();

    #[cfg(feature = "json")]
    serde_json::Value => Json, |v| Value::Json(v.to_string()),
        |v| serde_json::from_str(&v.into_json()?).map_err(|e| Error::Decode(e.to_string()));

    #[cfg(feature = "chrono")]
    chrono::NaiveDateTime => Timestamp, |v| Value::Timestamp(v.and_utc().timestamp_micros()),
        |v| chrono::DateTime::from_timestamp_micros(v.into_timestamp()?)
            .map(|t| t.naive_utc())
            .ok_or_else(|| out_of_range("timestamp"));
    #[cfg(feature = "chrono")]
    chrono::DateTime<chrono::Utc> => TimestampTz, |v| Value::TimestampTz(v.timestamp_micros()),
        |v| chrono::DateTime::from_timestamp_micros(v.into_timestamp_tz()?)
            .ok_or_else(|| out_of_range("timestamp"));
    #[cfg(feature = "chrono")]
    chrono::DateTime<chrono::Local> => TimestampTz, |v| Value::TimestampTz(v.timestamp_micros()),
        |v| chrono::DateTime::<chrono::Utc>::from_value(v).map(|t| t.with_timezone(&chrono::Local));
    #[cfg(feature = "chrono")]
    chrono::DateTime<chrono::FixedOffset> => TimestampTz,
        |v| Value::TimestampTz(v.timestamp_micros()),
        |v| chrono::DateTime::<chrono::Utc>::from_value(v).map(|t| t.fixed_offset());
    #[cfg(feature = "chrono")]
    chrono::NaiveDate => Date,
        |v| Value::Date((*v - chrono::NaiveDate::default()).num_days() as i32),
        |v| chrono::NaiveDate::default()
            .checked_add_signed(chrono::TimeDelta::days(v.into_date()?.into()))
            .ok_or_else(|| out_of_range("date"));
    #[cfg(feature = "chrono")]
    chrono::NaiveTime => Time,
        |v| Value::Time((*v - chrono::NaiveTime::MIN).num_microseconds().unwrap_or_default()),
        |v| Ok(chrono::NaiveTime::MIN + chrono::TimeDelta::microseconds(v.into_time()?));

    #[cfg(feature = "time")]
    time::PrimitiveDateTime => Timestamp,
        |v| Value::Timestamp((v.assume_utc().unix_timestamp_nanos() / 1000) as i64),
        |v| time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(v.into_timestamp()?) * 1000)
            .map(|t| time::PrimitiveDateTime::new(t.date(), t.time()))
            .map_err(|_| out_of_range("timestamp"));
    #[cfg(feature = "time")]
    time::OffsetDateTime => TimestampTz,
        |v| Value::TimestampTz((v.unix_timestamp_nanos() / 1000) as i64),
        |v| time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(v.into_timestamp_tz()?) * 1000)
            .map_err(|_| out_of_range("timestamp"));
    #[cfg(feature = "time")]
    time::Date => Date, |v| Value::Date(v.to_julian_day() - UNIX_JULIAN_DAY),
        |v| time::Date::from_julian_day(v.into_date()? + UNIX_JULIAN_DAY)
            .map_err(|_| out_of_range("date"));
    #[cfg(feature = "time")]
    time::Time => Time,
        |v| Value::Time((*v - time::Time::MIDNIGHT).whole_microseconds() as i64),
        |v| Ok(time::Time::MIDNIGHT + time::Duration::microseconds(v.into_time()?));

    #[cfg(feature = "uuid")]
    uuid::Uuid => Uuid, |v| Value::Uuid(*v.as_bytes()), |v| v.into_uuid().map(uuid::Uuid::from_bytes);
}

/// The Julian day of 1970-01-01.
#[cfg(feature = "time")]
const UNIX_JULIAN_DAY: i32 = 2_440_588;

/// A value stored as JSON: any type that serde can serialize and deserialize.
#[cfg(feature = "json")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Json<T>(pub T);

#[cfg(feature = "json")]
impl<T: serde::Serialize + serde::de::DeserializeOwned> SqlType for Json<T> {
    fn column_type() -> ColumnType {
        ColumnType::new(Type::Json)
    }

    fn to_value(&self) -> Value {
        // Only fails for maps with non string keys, or a failing `Serialize` implementation.
        Value::Json(serde_json::to_string(&self.0).expect("cannot serialize to JSON"))
    }

    fn from_value(value: Value) -> Result<Self, Error> {
        serde_json::from_str(&value.into_json()?)
            .map(Json)
            .map_err(|e| Error::Decode(e.to_string()))
    }
}

#[cfg(feature = "json")]
impl<T: serde::Serialize> serde::Serialize for Json<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

#[cfg(feature = "json")]
impl<'de, T: serde::Deserialize<'de>> serde::Deserialize<'de> for Json<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::deserialize(deserializer).map(Json)
    }
}
