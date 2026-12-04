# safe-expr

[![crates.io](https://img.shields.io/crates/v/safe-expr.svg)](https://crates.io/crates/safe-expr)
[![docs.rs](https://docs.rs/safe-expr/badge.svg)](https://docs.rs/safe-expr)
[![CI](https://github.com/FreeSideNomad/safe-expr/actions/workflows/ci.yml/badge.svg)](https://github.com/FreeSideNomad/safe-expr/actions/workflows/ci.yml)

A safe, compiled expression language with **exact decimal arithmetic** and **dates**, generic over
the host context. Built for configuration-driven systems that evaluate user-supplied formulas
(interest, fees, eligibility rules) millions of times, without `eval()` and without floating point.

```rust
use safe_expr::{Arity, Environment, ObjectNamespace, Value};
use rust_decimal::Decimal;

struct Loan { principal: Decimal, rate: Decimal }

let mut env = Environment::<Loan>::new();
env.namespace(
    ObjectNamespace::from_context("loan", |l: &Loan| Some(l))
        .field("principal", |l: &Loan| Ok(Value::Num(l.principal)))
        .method("interest", Arity::Exact(1), |l: &Loan, args| {
            Ok(Value::Num(l.principal * l.rate * args[0].as_num()? / Decimal::from(365)))
        }),
);

let program = env.compile("round(loan.interest(30), 2)").unwrap();   // names resolved here, once
let loan = Loan { principal: Decimal::from(100_000), rate: Decimal::new(5, 2) };
assert_eq!(program.eval(&loan).unwrap(), Value::Num(Decimal::new(41096, 2)));
```

## Why

- **Exact.** Numbers are `rust_decimal` decimals; rounding is banker's rounding. Overflow and
  division by zero are errors, never panics or silent infinities.
- **Safe.** No assignment, loops or I/O. Source length, nesting depth and tree height are limited.
- **Checked up front.** Unknown variables, functions and methods, and wrong argument counts, are
  rejected by `compile`, before anything runs.
- **Fast.** Names are resolved to slots at compile time; evaluation is a tree walk with no string
  lookups. A typical accrual formula (`principal * rate(date, principal) / 365` with a method call)
  evaluates in about 55 ns on Apple Silicon.
- **Host-agnostic.** Expose your own types through `Environment<C>`: functions, variables and
  namespaces with fields, value-dated indexers (`account.rate[value_date]`) and methods.

## The language

```text
account.principal * accountType.interest.get_rate(value_date, account.principal) / 365
transaction.amount * account.withholdingTax[value_date]
account.start_date + months(1) - days(1)
balance > 0 && !frozen ? round(max(balance, 0) * 0.035 / 12, 2) : 0
```

Arithmetic `+ - * / % ^`, comparisons, `&& || !`, `cond ? a : b`, dates and periods
(`date(y, m, d)`, `days(n)`, `months(n)`, `years(n)`), and built-in math and date functions.
See the [language reference](LANGUAGE.md) for precedence, type rules, every function and every
error message.

`safe-expr` powers [transaction-rules](https://github.com/FreeSideNomad/transaction-rules), an
engine for configurable transaction accounts.

## License

MIT
