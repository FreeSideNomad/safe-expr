//! A safe, compiled expression language with exact decimal arithmetic and dates.
//!
//! `safe-expr` is for configuration-driven systems that must evaluate user-supplied formulas
//! (interest, fees, eligibility rules) millions of times, without `eval()` and without floating
//! point. Expressions are compiled once, every name is resolved at compile time, and evaluation
//! is a tree walk with no string lookups.
//!
//! ```
//! use safe_expr::{MapContext, Value};
//! use rust_decimal::Decimal;
//!
//! let mut ctx = MapContext::new();
//! ctx.set("loan.principal", Decimal::from(500_000));
//! ctx.set("loan.rate", Decimal::new(525, 4)); // 0.0525
//!
//! let program = ctx.environment().compile("round(loan.principal * loan.rate / 365, 2)").unwrap();
//! assert_eq!(program.eval(&ctx).unwrap(), Value::Num(Decimal::new(7192, 2))); // 71.92
//! ```
//!
//! # The language
//!
//! * Numbers are exact decimals: `+ - * / % ^`; overflow and division by zero are errors.
//! * Comparisons `== != < <= > >=` on numbers, dates and strings; `&&`, `||` (short-circuit), `!`;
//!   `cond ? a : b`; parentheses; string literals in single or double quotes.
//! * Dotted names at any depth (`account.principal`), indexing (`account.rate[value_date]`) and
//!   method calls (`calendar.is_business_day(d)`) — whatever the host registers.
//! * Dates: `date(y, m, d)`, periods `days(n)`, `months(n)`, `years(n)`; `date ± period`,
//!   `date - date` (days). Months are added first and clamped to the month end.
//! * Built-in functions: `abs floor ceil trunc sqrt exp ln log10 min max pow round(x[, dp])`
//!   (banker's rounding) and `add_months year month day days_in_month days_in_year
//!   start_of_month end_of_month days_between`.
//!
//! The [`language`] module is the full reference: precedence, type rules, every function and
//! every error message.
//!
//! There is no assignment, no loop and no I/O. Source length, nesting depth and tree height are
//! limited. Unknown names, unknown functions or methods and wrong argument counts are reported by
//! [`Environment::compile`], before anything runs.
//!
//! # Hosting
//!
//! The library knows nothing about its host. A host describes what expressions can see by
//! registering, on an [`Environment<C>`] for its own context type `C`:
//! * functions ([`Environment::function`]);
//! * top-level variables ([`Environment::variable`]);
//! * namespaces ([`Environment::namespace`]): objects with fields, indexers and methods, written
//!   by hand ([`Namespace`]) or built with [`ObjectNamespace`] and a [`MethodRegistry`].
//!
//! ```
//! use safe_expr::{Arity, Environment, ObjectNamespace, Value};
//! use rust_decimal::Decimal;
//!
//! struct Loan { principal: Decimal, rate: Decimal }
//!
//! let mut env = Environment::<Loan>::new();
//! env.namespace(
//!     ObjectNamespace::from_context("loan", |l: &Loan| Some(l))
//!         .field("principal", |l: &Loan| Ok(Value::Num(l.principal)))
//!         .method("interest", Arity::Exact(1), |l: &Loan, args| {
//!             Ok(Value::Num(l.principal * l.rate * args[0].as_num()? / Decimal::from(365)))
//!         }),
//! );
//! env.function("cap", Arity::Exact(2), |a| Ok(Value::Num(a[0].as_num()?.min(a[1].as_num()?))));
//!
//! let program = env.compile("cap(round(loan.interest(30), 2), 1000)").unwrap();
//! let loan = Loan { principal: Decimal::from(100_000), rate: Decimal::new(5, 2) };
//! assert_eq!(program.eval(&loan).unwrap(), Value::Num(Decimal::new(41096, 2))); // 410.96
//!
//! assert!(env.compile("loan.colour").is_err()); // unknown names fail at compile time
//! ```
//!
//! Use a [`ProgramCache`] to compile ad-hoc expressions once per source text.
#![warn(missing_docs)]

#[doc = include_str!("../LANGUAGE.md")]
pub mod language {}

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

mod functions;
mod map_context;
mod namespace;
mod parse;
mod program;
mod value;

pub use functions::{Functions, NativeFn};
pub use map_context::MapContext;
pub use namespace::{IndexReader, MethodCall, MethodRegistry, Namespace, ObjectNamespace, Reader};
pub use parse::parse_decimal_literal;
pub use program::{Environment, Program, ProgramCache};
pub use value::{Arity, Error, Value, add_period};

/// The date library used for [`Value::Date`], re-exported so hosts use the same version.
pub use jiff;
/// A calendar date ([`jiff::civil::Date`]).
pub use jiff::civil::Date;

pub(crate) use parse::BinOp;
pub(crate) use program::binary;
pub(crate) use value::err;
