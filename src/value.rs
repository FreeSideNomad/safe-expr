//! Values, errors and arity.
use jiff::Span;
use jiff::civil::Date;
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
    Date(Date),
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
    pub fn as_date(&self) -> Result<Date, Error> {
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
impl From<Date> for Value {
    fn from(v: Date) -> Self {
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
pub fn add_period(d: Date, months: i32, days: i32) -> Result<Value, Error> {
    let out_of_range = |_| Error("date out of range".into());
    let months = Span::new().try_months(months).map_err(out_of_range)?;
    let days = Span::new().try_days(days).map_err(out_of_range)?;
    d.checked_add(months)
        .and_then(|d| d.checked_add(days))
        .map(Value::Date)
        .map_err(out_of_range)
}

/// Whole days from `from` to `to` (negative if `to` is earlier).
pub(crate) fn days_between(from: Date, to: Date) -> Result<Decimal, Error> {
    to.since(from)
        .map(|s| Decimal::from(s.get_days()))
        .map_err(|_| Error("date out of range".into()))
}
