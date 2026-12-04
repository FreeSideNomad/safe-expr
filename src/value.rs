//! Values, errors and arity.
use chrono::{Datelike, Duration, Months, NaiveDate};
use rust_decimal::prelude::*;
use std::fmt;
use std::sync::Arc;

/// A value produced or consumed by an expression.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Value {
    /// An exact decimal number (`rust_decimal`, 28 significant digits).
    Num(Decimal),
    /// A boolean, from comparisons, `&&`, `||` and `!`.
    Bool(bool),
    /// A calendar date.
    Date(NaiveDate),
    /// A calendar period: months are applied first (clamped to the month end), then days.
    Period {
        /// Whole months (may be negative).
        months: i32,
        /// Days added after the months (may be negative).
        days: i32,
    },
    /// A string; only equality comparisons are defined on strings.
    Str(Arc<str>),
}

/// An error from parsing, compiling or evaluating an expression, or from host code.
///
/// Every failure is an `Error` value, never a panic: syntax errors, unknown names, wrong arity,
/// type mismatches, overflow and division by zero.
#[derive(Debug, Clone, PartialEq)]
pub struct Error(pub(crate) String);

impl Error {
    /// An error with the given message. Use it in registered functions, fields and methods.
    pub fn new(message: impl Into<String>) -> Self {
        Error(message.into())
    }

    /// The error message.
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}

pub(crate) fn err<T>(msg: impl Into<String>) -> Result<T, Error> {
    Err(Error(msg.into()))
}

impl Value {
    /// The type name used in error messages: `number`, `bool`, `date`, `period` or `string`.
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Num(_) => "number",
            Value::Bool(_) => "bool",
            Value::Date(_) => "date",
            Value::Period { .. } => "period",
            Value::Str(_) => "string",
        }
    }
    /// The number, or an error naming the actual type.
    pub fn as_num(&self) -> Result<Decimal, Error> {
        match self {
            Value::Num(n) => Ok(*n),
            v => err(format!("expected number, got {}", v.type_name())),
        }
    }
    /// The boolean, or an error naming the actual type.
    pub fn as_bool(&self) -> Result<bool, Error> {
        match self {
            Value::Bool(b) => Ok(*b),
            v => err(format!("expected bool, got {}", v.type_name())),
        }
    }
    /// The date, or an error naming the actual type.
    pub fn as_date(&self) -> Result<NaiveDate, Error> {
        match self {
            Value::Date(d) => Ok(*d),
            v => err(format!("expected date, got {}", v.type_name())),
        }
    }
    /// The number as an `i64`; an error if it is not a whole number or is out of range.
    pub fn as_int(&self) -> Result<i64, Error> {
        let n = self.as_num()?;
        if n.fract() != Decimal::ZERO {
            return err(format!("expected whole number, got {n}"));
        }
        n.to_i64().ok_or_else(|| Error(format!("{n} out of range")))
    }
}

impl From<Decimal> for Value {
    fn from(v: Decimal) -> Self {
        Value::Num(v)
    }
}
impl From<NaiveDate> for Value {
    fn from(v: NaiveDate) -> Self {
        Value::Date(v)
    }
}
impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Value::Str(v.into())
    }
}
impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Value::Bool(v)
    }
}

/// How many arguments a function or method accepts; checked when an expression is compiled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Arity {
    /// Exactly this many.
    Exact(usize),
    /// This many or more.
    AtLeast(usize),
    /// Between the two bounds, inclusive.
    Range(usize, usize),
}

impl Arity {
    /// Whether `n` arguments are accepted.
    pub fn accepts(self, n: usize) -> bool {
        match self {
            Arity::Exact(k) => n == k,
            Arity::AtLeast(k) => n >= k,
            Arity::Range(a, b) => (a..=b).contains(&n),
        }
    }
}

/// `d + months + days`, months first and clamped to the month end (like `relativedelta`).
pub fn add_period(d: NaiveDate, months: i32, days: i32) -> Result<Value, Error> {
    let m = if months >= 0 {
        d.checked_add_months(Months::new(months as u32))
    } else {
        d.checked_sub_months(Months::new(months.unsigned_abs()))
    };
    m.and_then(|d| d.checked_add_signed(Duration::days(days as i64)))
        .map(Value::Date)
        .ok_or_else(|| Error("date out of range".into()))
}

/// The number of days in the month of `d` (28 to 31).
pub fn days_in_month(d: NaiveDate) -> u32 {
    match d.month() {
        2 if NaiveDate::from_ymd_opt(d.year(), 2, 29).is_some() => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}
