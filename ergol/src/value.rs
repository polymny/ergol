//! The values sent to and read from the database, whatever the backend.

use std::fmt::Write;
use std::net::IpAddr;

use crate::Error;

/// A value sent to or read from the database.
///
/// Every [`SqlType`](crate::SqlType) converts to and from a `Value`, and every backend knows how
/// to send and read each variant. SQLite has fewer types: it stores the temporal values, UUIDs,
/// JSON and IP addresses as text, booleans as integers, and reads them back as `Text`, `I64` or
/// `F64`. The `into_*` methods accept both forms. The text form of a date only covers the years 0
/// to 9999.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// `NULL`.
    Null,
    /// A boolean.
    Bool(bool),
    /// A 16 bits integer.
    I16(i16),
    /// A 32 bits integer.
    I32(i32),
    /// A 64 bits integer.
    I64(i64),
    /// A 32 bits float.
    F32(f32),
    /// A 64 bits float.
    F64(f64),
    /// A string.
    Text(String),
    /// Bytes.
    Bytes(Vec<u8>),
    /// A date and time without time zone, in microseconds since 1970-01-01 00:00:00.
    Timestamp(i64),
    /// An instant, in microseconds since 1970-01-01 00:00:00 UTC.
    TimestampTz(i64),
    /// A date, in days since 1970-01-01.
    Date(i32),
    /// A time of the day, in microseconds since midnight.
    Time(i64),
    /// A UUID.
    Uuid([u8; 16]),
    /// A JSON document, as text.
    Json(String),
    /// An IP address.
    Inet(IpAddr),
}

const SECOND: i64 = 1_000_000;
const DAY: i64 = 86_400 * SECOND;

impl Value {
    fn unexpected(self, expected: &str) -> Error {
        Error::Decode(format!("expected {expected}, found {self:?}"))
    }

    /// Whether the value is `NULL`.
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// A boolean, or an integer 0 or 1.
    pub fn into_bool(self) -> Result<bool, Error> {
        match self {
            Value::Bool(b) => Ok(b),
            Value::I64(0) => Ok(false),
            Value::I64(1) => Ok(true),
            v => Err(v.unexpected("a boolean")),
        }
    }

    /// An integer of any size.
    pub fn into_i64(self) -> Result<i64, Error> {
        match self {
            Value::I16(n) => Ok(n.into()),
            Value::I32(n) => Ok(n.into()),
            Value::I64(n) => Ok(n),
            v => Err(v.unexpected("an integer")),
        }
    }

    /// An integer that fits in `T`.
    pub fn into_int<T: TryFrom<i64>>(self) -> Result<T, Error> {
        let n = self.into_i64()?;
        T::try_from(n).map_err(|_| Error::Decode(format!("{n} is out of range")))
    }

    /// A float, or an integer (SQLite returns integers for whole floats computed by a query).
    pub fn into_f64(self) -> Result<f64, Error> {
        match self {
            Value::F32(f) => Ok(f.into()),
            Value::F64(f) => Ok(f),
            Value::I64(n) => Ok(n as f64),
            v => Err(v.unexpected("a float")),
        }
    }

    /// A string.
    pub fn into_string(self) -> Result<String, Error> {
        match self {
            Value::Text(s) => Ok(s),
            v => Err(v.unexpected("a string")),
        }
    }

    /// Bytes.
    pub fn into_bytes(self) -> Result<Vec<u8>, Error> {
        match self {
            Value::Bytes(b) => Ok(b),
            v => Err(v.unexpected("bytes")),
        }
    }

    /// A [`Timestamp`](Value::Timestamp), or its text form `YYYY-MM-DD HH:MM:SS.ffffff`.
    pub fn into_timestamp(self) -> Result<i64, Error> {
        match self {
            Value::Timestamp(t) => Ok(t),
            Value::Text(s) => parse_timestamp(&s)
                .map(|(t, _)| t)
                .ok_or_else(|| Value::Text(s).unexpected("a timestamp")),
            v => Err(v.unexpected("a timestamp")),
        }
    }

    /// A [`TimestampTz`](Value::TimestampTz), or its text form
    /// `YYYY-MM-DD HH:MM:SS.ffffff+HH:MM`.
    pub fn into_timestamp_tz(self) -> Result<i64, Error> {
        match self {
            Value::TimestampTz(t) => Ok(t),
            Value::Text(s) => parse_timestamp(&s)
                .map(|(t, offset)| t - offset)
                .ok_or_else(|| Value::Text(s).unexpected("a timestamp with time zone")),
            v => Err(v.unexpected("a timestamp with time zone")),
        }
    }

    /// A [`Date`](Value::Date), or its text form `YYYY-MM-DD`.
    pub fn into_date(self) -> Result<i32, Error> {
        match self {
            Value::Date(d) => Ok(d),
            Value::Text(s) => parse_date(&s)
                .and_then(|d| d.try_into().ok())
                .ok_or_else(|| Value::Text(s).unexpected("a date")),
            v => Err(v.unexpected("a date")),
        }
    }

    /// A [`Time`](Value::Time), or its text form `HH:MM:SS.ffffff`.
    pub fn into_time(self) -> Result<i64, Error> {
        match self {
            Value::Time(t) => Ok(t),
            Value::Text(s) => parse_time(&s).ok_or_else(|| Value::Text(s).unexpected("a time")),
            v => Err(v.unexpected("a time")),
        }
    }

    /// A UUID, or its hyphenated text form.
    pub fn into_uuid(self) -> Result<[u8; 16], Error> {
        match self {
            Value::Uuid(u) => Ok(u),
            Value::Text(s) => parse_uuid(&s).ok_or_else(|| Value::Text(s).unexpected("a UUID")),
            v => Err(v.unexpected("a UUID")),
        }
    }

    /// A JSON document, as text.
    pub fn into_json(self) -> Result<String, Error> {
        match self {
            Value::Json(s) | Value::Text(s) => Ok(s),
            v => Err(v.unexpected("JSON")),
        }
    }

    /// An IP address, or its text form.
    pub fn into_inet(self) -> Result<IpAddr, Error> {
        match self {
            Value::Inet(ip) => Ok(ip),
            Value::Text(s) => s
                .parse()
                .map_err(|_| Value::Text(s).unexpected("an IP address")),
            v => Err(v.unexpected("an IP address")),
        }
    }

    /// The text form of a value that SQLite stores as text, read back by the `into_*` methods.
    /// Dates and times have a fixed width, so that sorting the text sorts them.
    pub fn to_text(&self) -> Option<String> {
        Some(match self {
            Value::Text(s) | Value::Json(s) => s.clone(),
            Value::Timestamp(t) => format_timestamp(*t),
            Value::TimestampTz(t) => format_timestamp(*t) + "+00:00",
            Value::Date(d) => format_date((*d).into()),
            Value::Time(t) => format_time(*t),
            Value::Uuid(u) => format_uuid(u),
            Value::Inet(ip) => ip.to_string(),
            _ => return None,
        })
    }
}

/// The date of a number of days since 1970-01-01 (Howard Hinnant's `civil_from_days`).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// The number of days since 1970-01-01 of a date (`days_from_civil`).
fn days(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let (era, yoe) = (year.div_euclid(400), year.rem_euclid(400));
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

fn format_date(days: i64) -> String {
    let (y, m, d) = civil(days);
    format!("{y:04}-{m:02}-{d:02}")
}

fn format_time(micros: i64) -> String {
    let (s, us) = (micros / SECOND, micros % SECOND);
    format!("{:02}:{:02}:{:02}.{us:06}", s / 3600, s / 60 % 60, s % 60)
}

fn format_timestamp(micros: i64) -> String {
    let (days, time) = (micros.div_euclid(DAY), micros.rem_euclid(DAY));
    format!("{} {}", format_date(days), format_time(time))
}

fn format_uuid(u: &[u8; 16]) -> String {
    let mut out = String::with_capacity(36);
    for (i, b) in u.iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn number(s: &str) -> Option<i64> {
    s.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| s.parse().ok())?
}

fn parse_date(s: &str) -> Option<i64> {
    let mut parts = s.splitn(3, '-').map(number);
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then(|| days(y, m, d))
}

/// `HH:MM[:SS[.fraction]]`, in microseconds.
fn parse_time(s: &str) -> Option<i64> {
    let (s, fraction) = s.split_once('.').unwrap_or((s, ""));
    let mut parts = s.splitn(3, ':').map(number);
    let (h, m) = (parts.next()??, parts.next()??);
    let sec = parts.next().unwrap_or(Some(0))?;
    let digits = fraction.get(..6.min(fraction.len()))?;
    let micros = match digits {
        "" => 0,
        d => number(d)? * 10i64.pow(6 - d.len() as u32),
    };
    (h < 24 && m < 60 && sec < 61).then_some(((h * 60 + m) * 60 + sec) * SECOND + micros)
}

/// `YYYY-MM-DD[ T]HH:MM:SS[.fraction][Z|±HH:MM]`: the microseconds of the date and time, and the
/// offset in microseconds.
fn parse_timestamp(s: &str) -> Option<(i64, i64)> {
    let (date, time) = (s.get(..10)?, s.get(11..)?);
    let (time, offset) = match time.find(['Z', '+', '-']) {
        None => (time, 0),
        Some(i) => {
            let offset = match &time[i..] {
                "Z" => 0,
                o => {
                    let sign = if o.starts_with('-') { -1 } else { 1 };
                    let (h, m) = o[1..].split_once(':').unwrap_or((&o[1..], "0"));
                    sign * (number(h)? * 3600 + number(m)? * 60) * SECOND
                }
            };
            (&time[..i], offset)
        }
    };
    Some((parse_date(date)? * DAY + parse_time(time)?, offset))
}

fn parse_uuid(s: &str) -> Option<[u8; 16]> {
    let hex = s.replace('-', "");
    let mut out = [0; 16];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    (hex.len() == 32).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_round_trip() {
        for d in [-719_162, -1, 0, 1, 11_016, 19_782, 2_932_896] {
            assert_eq!(parse_date(&format_date(d)), Some(d), "{}", format_date(d));
        }
        assert_eq!(format_date(0), "1970-01-01");
        assert_eq!(format_date(19_782), "2024-02-29");
        assert_eq!(format_date(-719_162), "0001-01-01");
        assert_eq!(format_date(2_932_896), "9999-12-31");
    }

    #[test]
    fn timestamps_round_trip_and_sort() {
        let values = [-1, 0, 1_700_000_000_123_456, 86_399_999_999];
        for t in values {
            let text = Value::TimestampTz(t).to_text().unwrap();
            assert_eq!(Value::Text(text).into_timestamp_tz().unwrap(), t);
        }
        let mut texts = values.map(format_timestamp);
        texts.sort();
        assert_eq!(texts.map(|t| parse_timestamp(&t).unwrap().0), {
            let mut v = values;
            v.sort();
            v
        });
        assert_eq!(format_timestamp(-1), "1969-12-31 23:59:59.999999");
    }

    #[test]
    fn lenient_parsing() {
        let t = |s: &str| Value::Text(s.into()).into_timestamp_tz().unwrap();
        assert_eq!(t("1970-01-01T01:00:00+01:00"), 0);
        assert_eq!(t("1970-01-01 00:00:00Z"), 0);
        assert_eq!(t("1970-01-01 00:00:01.5"), 1_500_000);
        assert_eq!(t("1969-12-31 23:30-00:30"), 0);
        assert!(Value::Text("12:61:00".into()).into_time().is_err());
    }

    #[test]
    fn uuids_round_trip() {
        let u: [u8; 16] = std::array::from_fn(|i| (i * 17) as u8);
        let text = format_uuid(&u);
        assert_eq!(text, "00112233-4455-6677-8899-aabbccddeeff");
        assert_eq!(parse_uuid(&text), Some(u));
        assert_eq!(parse_uuid("0011"), None);
    }
}
