# The safe-expr language

An expression is a single formula that produces one value. There are no statements, assignments,
loops, user-defined functions or I/O. Every example below is run as a test.

## Values

| Type     | Written as                         | Notes                                                    |
|----------|------------------------------------|----------------------------------------------------------|
| number   | `42`, `0.035`, `1_000_000.50`      | Exact decimal (`rust_decimal`, 28 significant digits). No exponent notation, no leading `.` |
| bool     | `true`, `false`                    |                                                          |
| string   | `'north'` or `"north"`             | No escapes; a string cannot contain its own quote        |
| date     | `date(2025, 1, 31)`                | A calendar date, no time or zone                         |
| period   | `days(n)`, `months(n)`, `years(n)` | A number of months plus a number of days                 |

Hosts add values of these same types through variables, fields, indexers and methods. There is no
null: a name either resolves or the expression does not compile.

## Operators

From lowest to highest precedence:

| Precedence | Operators                 | Associativity | Operands                                      |
|------------|---------------------------|---------------|-----------------------------------------------|
| 1          | `c ? a : b`               | right         | `c` is a bool; only the chosen branch runs    |
| 2          | `\|\|`                    | left          | bools; short-circuit                          |
| 3          | `&&`                      | left          | bools; short-circuit                          |
| 4          | `==` `!=`                 | left          | any two values                                |
| 5          | `<` `<=` `>` `>=`         | left          | two numbers, two dates or two strings         |
| 6          | `+` `-`                   | left          | numbers; dates and periods (below)            |
| 7          | `*` `/` `%`               | left          | numbers                                       |
| 8          | unary `-` `!`             | prefix        | `-` numbers and periods, `!` bools            |
| 9          | `^`                       | right         | numbers                                       |
| 10         | `.name` `[key]` `(args)`  | postfix       | member access, indexing, calls                |

```rust
# use safe_expr::{MapContext, Value};
# fn eval(s: &str) -> Result<Value, safe_expr::Error> { let c = MapContext::new(); c.environment().compile(s)?.eval(&c) }
# fn num(s: &str) -> Value { Value::Num(s.parse().unwrap()) }
assert_eq!(eval("1 + 2 * 3")?, num("7"));
assert_eq!(eval("-2 ^ 2")?, num("-4"));          // ^ binds tighter than unary minus
assert_eq!(eval("2 ^ 3 ^ 2")?, num("512"));      // and is right-associative
assert_eq!(eval("10 - 4 - 3")?, num("3"));
assert_eq!(eval("-7 % 3")?, num("-1"));          // the remainder takes the sign of the dividend
assert_eq!(eval("1 < 2 == true")?, Value::Bool(true));
assert_eq!(eval("false ? 1 : true ? 2 : 3")?, num("2"));
assert_eq!(eval("false && 1 / 0 > 0")?, Value::Bool(false)); // the right side never runs
# Ok::<(), safe_expr::Error>(())
```

### Type rules

* Arithmetic is exact. Overflow and division (or remainder) by zero are errors, never infinities,
  wrap-around or panics. `^` with a whole exponent multiplies exactly; a fractional exponent is
  computed by `rust_decimal`'s approximation.
* `==` and `!=` accept any two values; values of different types are simply unequal
  (`1 == '1'` is `false`). Ordering comparisons need two values of the same orderable type.
* `&&`, `||`, `!` and the condition of `?:` need bools; there is no truthiness (`1 && true` is an
  error).
* There is no string concatenation and no implicit conversion between types.

| Expression          | Result                                                                       |
|---------------------|------------------------------------------------------------------------------|
| `date + period`, `period + date` | date: months are added first, clamped to the month end, then days |
| `date - period`     | date: the period is negated, then added                                      |
| `date - date`       | number of days (negative if the first date is earlier)                       |
| `period + period`   | period: months and days added separately                                     |
| `-period`           | period with both parts negated                                               |

```rust
# use safe_expr::{MapContext, Value};
# use chrono::NaiveDate;
# fn eval(s: &str) -> Result<Value, safe_expr::Error> { let c = MapContext::new(); c.environment().compile(s)?.eval(&c) }
# fn day(y: i32, m: u32, d: u32) -> Value { Value::Date(NaiveDate::from_ymd_opt(y, m, d).unwrap()) }
assert_eq!(eval("date(2025, 1, 31) + months(1)")?, day(2025, 2, 28));
assert_eq!(eval("date(2025, 1, 31) + (months(1) + days(1))")?, day(2025, 3, 1));
assert_eq!(eval("date(2024, 3, 31) - months(1)")?, day(2024, 2, 29));
assert_eq!(eval("date(2025, 3, 1) - date(2025, 2, 1)")?, Value::Num(28.into()));
assert_eq!(eval("1 == '1'")?, Value::Bool(false));
assert_eq!(eval("1 + 'a'").unwrap_err().message(), "cannot apply '+' to number and string");
assert_eq!(eval("1 && true").unwrap_err().message(), "expected bool, got number");
# Ok::<(), safe_expr::Error>(())
```

## Names

A name is ASCII letters, digits and `_`, not starting with a digit; `true` and `false` are
reserved. Dotted paths (`account.principal`, `product.interest.rate`) are resolved by the host, at
compile time:

* **variables and fields**: `account.principal`;
* **indexers**, read with a key, usually a date: `account.rate[value_date]`. An indexer must be
  indexed, and a plain value cannot be;
* **methods**: `calendar.is_business_day(value_date)`, with an argument count checked at compile
  time;
* **functions**: `round(x, 2)`, the built-ins below plus any the host registers.

Only names can be indexed or called: `(a + b)[1]` and `f(1)(2)` do not compile.

## Built-in functions

Pure built-ins called with literal arguments are evaluated once, at compile time. Functions the
host registers always run at evaluation time.

| Function                 | Returns | Meaning                                                    | Errors                                  |
|--------------------------|---------|------------------------------------------------------------|-----------------------------------------|
| `abs(x)`                 | number  | absolute value                                             |                                         |
| `floor(x)`, `ceil(x)`    | number  | round toward −∞ / +∞ to a whole number                     |                                         |
| `trunc(x)`               | number  | drop the fractional part                                   |                                         |
| `round(x)`, `round(x, dp)` | number | round to `dp` places (default 0), half to even (banker's) | `dp` not a whole number in `0..=28`     |
| `min(x, ...)`, `max(x, ...)` | number | smallest / largest of one or more numbers              |                                         |
| `pow(x, y)`              | number  | same as `x ^ y`                                            | overflow                                |
| `sqrt(x)`                | number  | square root                                                | `x < 0`: `sqrt: invalid argument`       |
| `exp(x)`                 | number  | eˣ                                                         | overflow: `exp: invalid argument`       |
| `ln(x)`, `log10(x)`      | number  | natural / base-10 logarithm                                | `x <= 0`: `ln: invalid argument`        |
| `date(y, m, d)`          | date    | the calendar date                                          | `invalid date 2025-2-30`                |
| `days(n)`, `months(n)`, `years(n)` | period | a period of whole units (may be negative)        | `period out of range`                   |
| `add_months(d, n)`       | date    | same as `d + months(n)`                                    | `date out of range`                     |
| `year(d)`, `month(d)`, `day(d)` | number | parts of a date                                     |                                         |
| `days_in_month(d)`       | number  | 28 to 31                                                   |                                         |
| `days_in_year(d)`        | number  | 365 or 366                                                 |                                         |
| `start_of_month(d)`, `end_of_month(d)` | date | first / last day of `d`'s month                |                                         |
| `days_between(a, b)`     | number  | `b - a` in days                                            |                                         |

Arguments of the wrong type are errors (`expected date, got number`); arguments that must be whole
numbers reject fractions (`expected whole number, got 1.5`).

```rust
# use safe_expr::{MapContext, Value};
# fn eval(s: &str) -> Result<Value, safe_expr::Error> { let c = MapContext::new(); c.environment().compile(s)?.eval(&c) }
# fn num(s: &str) -> Value { Value::Num(s.parse().unwrap()) }
assert_eq!(eval("round(2.5)")?, num("2"));
assert_eq!(eval("round(3.5)")?, num("4"));
assert_eq!(eval("round(1.005, 2)")?, num("1.00"));
assert_eq!(eval("max(3, -1, 7.5)")?, num("7.5"));
assert_eq!(eval("days_in_month(date(2024, 2, 10))")?, num("29"));
assert_eq!(eval("sqrt(-1)").unwrap_err().message(), "sqrt: invalid argument");
assert_eq!(eval("date(2025, 2, 30)").unwrap_err().message(), "invalid date 2025-2-30");
# Ok::<(), safe_expr::Error>(())
```

## Limits

| Limit                 | Value      | Error                                                  |
|-----------------------|------------|--------------------------------------------------------|
| Source length         | 8192 bytes | `expression longer than 8192 bytes`                    |
| Nesting depth         | 64         | `syntax error at N: expression nested too deeply`      |
| Tree height           | 256        | `syntax error at N: expression too complex`            |

Nesting counts parentheses, unary operators and call or index arguments; tree height bounds the
evaluator's recursion, so evaluation cannot overflow the stack.

## Errors

Every failure is a `safe_expr::Error` with a message; nothing panics. Errors that
depend only on the source are reported by `compile`; errors that depend on values are reported by
`eval`.

**Compile time**

| Message                                              | Cause                                         |
|------------------------------------------------------|-----------------------------------------------|
| `syntax error at N: unexpected ...`                  | malformed source; `N` is the byte offset      |
| `syntax error at N: unterminated string`             |                                               |
| `syntax error at N: bad number '...'`                | a number outside the decimal range            |
| `unknown variable 'a.b'`                             | no such variable, field or namespace          |
| `'a.rate' must be indexed, e.g. a.rate[value_date]`  | an indexer used as a plain value              |
| `'a.b' cannot be indexed`                            | a plain value used with `[...]`               |
| `unknown function 'f'`, `unknown method 'a.m'`       |                                               |
| `function 'f' does not accept N argument(s)`         | wrong argument count (same for methods)       |
| `only named values can be indexed`, `only functions and methods can be called` | e.g. `(a + b)[1]`, `f(1)(2)` |

**Evaluation time**

| Message                                     | Cause                                                  |
|---------------------------------------------|--------------------------------------------------------|
| `arithmetic overflow`, `division by zero`   |                                                        |
| `cannot apply '+' to number and string`     | operator applied to unsupported types                  |
| `cannot compare bool with bool`             | ordering on unordered or mismatched types              |
| `cannot negate string`                      |                                                        |
| `expected number, got date`                 | wrong type for an operator or function argument        |
| `expected whole number, got 1.5`, `... out of range` | an argument that must be a whole number       |
| `date out of range`, `period out of range`  | date arithmetic beyond the representable range         |
| `no 'customer' object is available here`    | a per-context object the host could not provide        |

Errors returned by host functions, variables and methods pass through unchanged.

```rust
# use safe_expr::{MapContext, Value};
let mut c = MapContext::new();
c.set("account.balance", rust_decimal::Decimal::from(100));
let env = c.environment();
assert_eq!(env.compile("account.balanse").unwrap_err().message(), "unknown variable 'account.balanse'");
assert_eq!(env.compile("round(1, 2, 3)").unwrap_err().message(), "function 'round' does not accept 3 argument(s)");
assert_eq!(env.compile("(1 + 2").unwrap_err().message(), "syntax error at 6: expected ')' but found end of expression");
assert_eq!(env.compile("account.balance / 0")?.eval(&c).unwrap_err().message(), "division by zero");
# Ok::<(), safe_expr::Error>(())
```
