//! Function registry: built-in math/date functions plus user-registered ones.
use crate::{Arity, Error, Value, add_period, days_in_month, err};
use chrono::{Datelike, NaiveDate};
use rust_decimal::RoundingStrategy;
use rust_decimal::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;

/// The signature of a registered function.
pub type NativeFn = dyn Fn(&[Value]) -> Result<Value, Error> + Send + Sync;

pub(crate) struct FnDef {
    pub(crate) arity: Arity,
    /// Pure functions with literal arguments are folded at compile time.
    pub(crate) pure: bool,
    pub(crate) f: Box<NativeFn>,
}

/// A set of named functions callable from expressions.
#[derive(Clone, Default)]
pub struct Functions {
    map: HashMap<String, Arc<FnDef>>,
}

impl Functions {
    /// No functions.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Register (or replace) a function. Registered functions are treated as impure,
    /// so they always run at evaluation time.
    pub fn register<F>(&mut self, name: &str, arity: Arity, f: F)
    where
        F: Fn(&[Value]) -> Result<Value, Error> + Send + Sync + 'static,
    {
        self.insert(name, arity, false, f);
    }

    fn insert<F>(&mut self, name: &str, arity: Arity, pure: bool, f: F)
    where
        F: Fn(&[Value]) -> Result<Value, Error> + Send + Sync + 'static,
    {
        self.map.insert(
            name.to_string(),
            Arc::new(FnDef {
                arity,
                pure,
                f: Box::new(f),
            }),
        );
    }

    pub(crate) fn get(&self, name: &str) -> Option<&Arc<FnDef>> {
        self.map.get(name)
    }

    /// The built-in math and date functions (see the crate documentation for the list).
    pub fn standard() -> Self {
        let mut f = Self::empty();
        let num1 = |f: &mut Self, name: &str, op: fn(Decimal) -> Option<Decimal>| {
            let n = name.to_string();
            f.insert(name, Arity::Exact(1), true, move |a| {
                op(a[0].as_num()?)
                    .map(Value::Num)
                    .ok_or_else(|| Error(format!("{n}: invalid argument")))
            });
        };
        num1(&mut f, "abs", |x| Some(x.abs()));
        num1(&mut f, "floor", |x| Some(x.floor()));
        num1(&mut f, "ceil", |x| Some(x.ceil()));
        num1(&mut f, "trunc", |x| Some(x.trunc()));
        num1(&mut f, "sqrt", |x| x.sqrt());
        num1(&mut f, "exp", |x| x.checked_exp());
        num1(&mut f, "ln", |x| {
            if x > Decimal::ZERO {
                x.checked_ln()
            } else {
                None
            }
        });
        num1(&mut f, "log10", |x| {
            if x > Decimal::ZERO {
                x.checked_log10()
            } else {
                None
            }
        });

        f.insert("min", Arity::AtLeast(1), true, |a| {
            fold_num(a, |x, y| x.min(y))
        });
        f.insert("max", Arity::AtLeast(1), true, |a| {
            fold_num(a, |x, y| x.max(y))
        });
        f.insert("pow", Arity::Exact(2), true, |a| {
            crate::binary(crate::BinOp::Pow, a[0].clone(), a[1].clone())
        });
        f.insert("round", Arity::Range(1, 2), true, |a| {
            let dp = if a.len() == 2 { a[1].as_int()? } else { 0 };
            if !(0..=28).contains(&dp) {
                return err("round: decimal places must be 0..=28");
            }
            Ok(Value::Num(a[0].as_num()?.round_dp_with_strategy(
                dp as u32,
                RoundingStrategy::MidpointNearestEven,
            )))
        });

        // ---- dates ----
        f.insert("date", Arity::Exact(3), true, |a| {
            let (y, m, d) = (a[0].as_int()?, a[1].as_int()?, a[2].as_int()?);
            i32::try_from(y)
                .ok()
                .and_then(|y| {
                    NaiveDate::from_ymd_opt(y, u32::try_from(m).ok()?, u32::try_from(d).ok()?)
                })
                .map(Value::Date)
                .ok_or_else(|| Error(format!("invalid date {y}-{m}-{d}")))
        });
        let period = |f: &mut Self, name: &str, mk: fn(i32) -> Value| {
            f.insert(name, Arity::Exact(1), true, move |a| {
                let n = i32::try_from(a[0].as_int()?)
                    .map_err(|_| Error("period out of range".into()))?;
                Ok(mk(n))
            });
        };
        period(&mut f, "days", |n| Value::Period { months: 0, days: n });
        period(&mut f, "months", |n| Value::Period { months: n, days: 0 });
        f.insert("years", Arity::Exact(1), true, |a| {
            let months = i32::try_from(a[0].as_int()?)
                .ok()
                .and_then(|n| n.checked_mul(12))
                .ok_or_else(|| Error("period out of range".into()))?;
            Ok(Value::Period { months, days: 0 })
        });
        f.insert("add_months", Arity::Exact(2), true, |a| {
            let n =
                i32::try_from(a[1].as_int()?).map_err(|_| Error("months out of range".into()))?;
            add_period(a[0].as_date()?, n, 0)
        });
        let date1 = |f: &mut Self, name: &str, op: fn(NaiveDate) -> Value| {
            f.insert(name, Arity::Exact(1), true, move |a| {
                Ok(op(a[0].as_date()?))
            });
        };
        date1(&mut f, "year", |d| Value::Num(d.year().into()));
        date1(&mut f, "month", |d| Value::Num(d.month().into()));
        date1(&mut f, "day", |d| Value::Num(d.day().into()));
        date1(&mut f, "days_in_month", |d| {
            Value::Num(days_in_month(d).into())
        });
        date1(&mut f, "days_in_year", |d| {
            Value::Num(if d.leap_year() {
                366.into()
            } else {
                365.into()
            })
        });
        date1(&mut f, "start_of_month", |d| {
            Value::Date(d.with_day(1).unwrap())
        });
        date1(&mut f, "end_of_month", |d| {
            Value::Date(d.with_day(days_in_month(d)).unwrap())
        });
        f.insert("days_between", Arity::Exact(2), true, |a| {
            Ok(Value::Num(Decimal::from(
                (a[1].as_date()? - a[0].as_date()?).num_days(),
            )))
        });
        f
    }
}

fn fold_num(a: &[Value], op: fn(Decimal, Decimal) -> Decimal) -> Result<Value, Error> {
    let mut acc = a[0].as_num()?;
    for v in &a[1..] {
        acc = op(acc, v.as_num()?);
    }
    Ok(Value::Num(acc))
}
