//! Contract for the safe expression language (written before the implementation).
use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use safe_expr::Date;
use safe_expr::{Arity, MapContext, ProgramCache, Value};
use std::sync::Arc;

fn d(y: i16, m: i8, day: i8) -> Date {
    Date::new(y, m, day).unwrap()
}

fn ctx() -> MapContext {
    let mut c = MapContext::new();
    c.set("x", dec!(21));
    c.set("zero", dec!(0));
    c.set("value_date", d(2025, 3, 15));
    c.set("status", "active");
    c.set("account.current", dec!(12000));
    c.set("account.accrued", dec!(12.34));
    c.set("account.start_date", d(2025, 1, 31));
    c.set("a.b.c", dec!(7));
    c.set_indexed(
        "account.withholdingTax",
        [(d(2025, 1, 1), dec!(0.20)), (d(2025, 3, 1), dec!(0.25))],
    );
    c.set_method(
        "accountType.interest",
        "get_rate",
        Arity::Exact(2),
        |args| {
            let amount = args[1].as_num()?;
            Ok(Value::Num(if amount <= dec!(10000) {
                dec!(0.03)
            } else {
                dec!(0.035)
            }))
        },
    );
    c
}

fn eval(src: &str) -> Value {
    let c = ctx();
    c.environment()
        .compile(src)
        .unwrap_or_else(|e| panic!("compile {src}: {e}"))
        .eval(&c)
        .unwrap_or_else(|e| panic!("eval {src}: {e}"))
}

fn num(src: &str) -> Decimal {
    eval(src).as_num().unwrap()
}

fn compile_err(src: &str) -> String {
    let c = ctx();
    match c.environment().compile(src) {
        Ok(_) => panic!("expected compile error for {src}"),
        Err(e) => e.to_string(),
    }
}

fn eval_err(src: &str) -> String {
    let c = ctx();
    let p = c.environment().compile(src).unwrap();
    match p.eval(&c) {
        Ok(v) => panic!("expected eval error for {src}, got {v:?}"),
        Err(e) => e.to_string(),
    }
}

// ---- arithmetic ------------------------------------------------------------

#[test]
fn multiplication_binds_tighter_than_addition() {
    assert_eq!(num("1 + 2 * 3"), dec!(7));
}

#[test]
fn parentheses_override_precedence() {
    assert_eq!(num("(1 + 2) * 3"), dec!(9));
}

#[test]
fn power_is_right_associative_and_binds_tighter_than_unary_minus() {
    assert_eq!(num("2 ^ 3 ^ 2"), dec!(512));
    assert_eq!(num("-2 ^ 2"), dec!(-4));
}

#[test]
fn arithmetic_is_exact_decimal() {
    assert_eq!(eval("0.1 + 0.2 == 0.3"), Value::Bool(true));
    assert_eq!(num("10 / 4"), dec!(2.5));
    assert_eq!(num("10 % 4"), dec!(2));
}

// ---- injected variables ----------------------------------------------------

#[test]
fn injected_variable_is_read() {
    assert_eq!(num("x * 2"), dec!(42));
}

#[test]
fn object_property_notation_reads_nested_values() {
    assert_eq!(num("account.current + account.accrued"), dec!(12012.34));
    assert_eq!(num("a.b.c"), dec!(7));
}

#[test]
fn indexing_returns_latest_value_on_or_before_key() {
    assert_eq!(num("account.withholdingTax[value_date]"), dec!(0.25));
    assert_eq!(num("account.withholdingTax[date(2025, 2, 28)]"), dec!(0.20));
}

#[test]
fn method_call_on_injected_object() {
    assert_eq!(
        num("account.current * accountType.interest.get_rate(value_date, account.current) / 365"),
        dec!(12000) * dec!(0.035) / dec!(365)
    );
}

#[test]
fn compiled_program_sees_new_values_without_recompiling() {
    let mut c = ctx();
    let p = c.environment().compile("account.current * 2").unwrap();
    assert_eq!(p.eval(&c).unwrap(), Value::Num(dec!(24000)));
    c.set("account.current", dec!(5));
    assert_eq!(p.eval(&c).unwrap(), Value::Num(dec!(10)));
}

#[test]
fn strings_compare_for_equality() {
    assert_eq!(eval("status == \"active\""), Value::Bool(true));
    assert_eq!(eval("status != 'closed'"), Value::Bool(true));
}

// ---- math functions --------------------------------------------------------

#[test]
fn math_functions() {
    assert_eq!(num("abs(-3.5)"), dec!(3.5));
    assert_eq!(num("min(3, 1, 2)"), dec!(1));
    assert_eq!(num("max(account.current, 0)"), dec!(12000));
    assert_eq!(num("floor(2.7)"), dec!(2));
    assert_eq!(num("ceil(2.1)"), dec!(3));
    assert_eq!(num("pow(2, 10)"), dec!(1024));
    assert_eq!(num("sqrt(16)"), dec!(4));
    assert!((num("ln(exp(1))") - dec!(1)).abs() < dec!(0.0000001));
}

#[test]
fn round_uses_bankers_rounding_like_python_decimal() {
    assert_eq!(num("round(2.345, 2)"), dec!(2.34));
    assert_eq!(num("round(2.355, 2)"), dec!(2.36));
    assert_eq!(num("round(2.5)"), dec!(2));
}

// ---- registered functions --------------------------------------------------

#[test]
fn registered_function_is_callable() {
    let c = ctx();
    let mut env = c.environment();
    env.function("double", Arity::Exact(1), |args| {
        Ok(Value::Num(args[0].as_num()? * dec!(2)))
    });
    let p = env.compile("double(x) + 1").unwrap();
    assert_eq!(p.eval(&c).unwrap(), Value::Num(dec!(43)));
}

#[test]
fn wrong_arity_is_a_compile_error() {
    assert!(compile_err("abs(1, 2)").contains("abs"));
}

// ---- dates -----------------------------------------------------------------

#[test]
fn month_arithmetic_clamps_to_month_end() {
    assert_eq!(
        eval("account.start_date + months(1)"),
        Value::Date(d(2025, 2, 28))
    );
    assert_eq!(
        eval("account.start_date + months(1) - days(1)"),
        Value::Date(d(2025, 2, 27))
    );
    assert_eq!(
        eval("date(2024, 2, 29) + years(1)"),
        Value::Date(d(2025, 2, 28))
    );
}

#[test]
fn date_helpers() {
    assert_eq!(
        eval("end_of_month(value_date)"),
        Value::Date(d(2025, 3, 31))
    );
    assert_eq!(
        num("days_between(account.start_date, value_date)"),
        dec!(43)
    );
    assert_eq!(num("value_date - account.start_date"), dec!(43));
    assert_eq!(num("days_in_month(date(2024, 2, 1))"), dec!(29));
    assert_eq!(
        num("year(value_date) * 100 + month(value_date)"),
        dec!(202503)
    );
    assert_eq!(eval("account.start_date < value_date"), Value::Bool(true));
}

// ---- logic -----------------------------------------------------------------

#[test]
fn ternary_and_boolean_logic() {
    assert_eq!(num("x > 1 && x < 100 ? 1 : 0"), dec!(1));
    assert_eq!(num("!(x > 1) ? 1 : 0"), dec!(0));
}

#[test]
fn boolean_operators_short_circuit() {
    assert_eq!(eval("zero == 0 || 1 / zero > 0"), Value::Bool(true));
    assert_eq!(eval("zero != 0 && 1 / zero > 0"), Value::Bool(false));
}

// ---- errors and safety -----------------------------------------------------

#[test]
fn unknown_variable_is_a_compile_error_naming_it() {
    assert!(compile_err("account.nope + 1").contains("account.nope"));
}

#[test]
fn unknown_function_is_a_compile_error() {
    assert!(compile_err("system(\"rm -rf /\")").contains("system"));
}

#[test]
fn syntax_error_reports_position() {
    let e = compile_err("1 + * 2");
    assert!(e.contains("4"), "{e}");
}

#[test]
fn assignment_is_not_part_of_the_language() {
    compile_err("x = 1");
}

#[test]
fn division_by_zero_is_an_error_not_a_panic() {
    assert!(eval_err("1 / zero").to_lowercase().contains("zero"));
}

#[test]
fn type_mismatch_is_an_error_not_a_panic() {
    eval_err("value_date * 2");
}

#[test]
fn overflow_is_an_error_not_a_panic() {
    eval_err("79228162514264337593543950335 * 10");
}

#[test]
fn deep_nesting_is_rejected_without_stack_overflow() {
    let src = format!("{}1{}", "(".repeat(10_000), ")".repeat(10_000));
    compile_err(&src);
}

// ---- caching ---------------------------------------------------------------

#[test]
fn cache_compiles_each_source_once() {
    let env = ctx().environment();
    let cache = ProgramCache::new();
    let p1 = cache.get_or_compile("x * 2", &env).unwrap();
    let p2 = cache.get_or_compile("x * 2", &env).unwrap();
    assert!(Arc::ptr_eq(&p1, &p2));
    assert_eq!(cache.len(), 1);
}

#[test]
fn month_functions_handle_leap_years_and_the_last_representable_month() {
    let c = MapContext::new();
    let eval = |src: &str| c.environment().compile(src).unwrap().eval(&c).unwrap();
    assert_eq!(
        eval("days_in_month(date(2024, 2, 10))"),
        Value::Num(29.into())
    );
    assert_eq!(
        eval("days_in_month(date(2100, 2, 10))"),
        Value::Num(28.into())
    );
    assert_eq!(
        eval("days_in_month(date(9999, 12, 1))"),
        Value::Num(31.into())
    );
    assert_eq!(
        eval("end_of_month(date(9999, 12, 5))"),
        Value::Date(d(9999, 12, 31))
    );
    assert_eq!(
        c.environment()
            .compile("date(9999, 12, 31) + days(1)")
            .unwrap()
            .eval(&c)
            .unwrap_err()
            .message(),
        "date out of range"
    );
}

#[test]
fn host_code_can_construct_errors() {
    let e = safe_expr::Error::new("rate table missing");
    assert_eq!(e.message(), "rate table missing");
    assert_eq!(e.to_string(), "rate table missing");
}

#[test]
fn environment_has_namespace_and_program_as_constant() {
    let mut env = ctx().environment();
    assert!(env.has_namespace("account"));
    assert!(env.has_namespace("x"));
    assert!(!env.has_namespace("missing_ns"));
    env.variable("missing_ns", |_| Ok(Value::Num(dec!(1))));
    assert!(env.has_namespace("missing_ns"));

    let empty = safe_expr::Environment::<MapContext>::new();
    assert!(!empty.has_namespace("account"));

    assert_eq!(
        env.compile("42").unwrap().as_constant(),
        Some(&Value::Num(dec!(42)))
    );
    assert_eq!(
        env.compile("1 + 2 * 3").unwrap().as_constant(),
        Some(&Value::Num(dec!(7)))
    );
    assert_eq!(env.compile("x + 1").unwrap().as_constant(), None);
}

#[test]
fn bounded_program_cache_and_decimal_literal_fast_path() {
    let env = ctx().environment();

    // Unbounded default cache
    let unbounded = ProgramCache::<MapContext>::new();
    assert_eq!(unbounded.capacity(), None);

    // Bounded capacity = 2 holds two entries cleanly and clears on the 3rd miss
    let bounded = ProgramCache::with_capacity(2);
    assert_eq!(bounded.capacity(), Some(2));
    assert!(bounded.is_empty());
    let p1 = bounded.get_or_compile("x + 1", &env).unwrap();
    let p2 = bounded.get_or_compile("x + 2", &env).unwrap();
    assert_eq!(bounded.len(), 2);
    assert!(Arc::ptr_eq(
        &p1,
        &bounded.get_or_compile("x + 1", &env).unwrap()
    ));
    assert!(Arc::ptr_eq(
        &p2,
        &bounded.get_or_compile("x + 2", &env).unwrap()
    ));
    bounded.get_or_compile("x + 3", &env).unwrap();
    assert_eq!(bounded.len(), 1);
    assert!(!Arc::ptr_eq(
        &p1,
        &bounded.get_or_compile("x + 1", &env).unwrap()
    ));

    bounded.clear();
    assert!(bounded.is_empty());

    // Capacity = 0 compiles without storing
    let disabled = ProgramCache::with_capacity(0);
    assert_eq!(disabled.capacity(), Some(0));
    let d1 = disabled.get_or_compile("x + 1", &env).unwrap();
    let d2 = disabled.get_or_compile("x + 1", &env).unwrap();
    assert!(disabled.is_empty());
    assert!(!Arc::ptr_eq(&d1, &d2));

    // Strict decimal literal parser
    assert_eq!(
        safe_expr::parse_decimal_literal(" 250.00 "),
        Some(dec!(250.00))
    );
    assert_eq!(safe_expr::parse_decimal_literal("-0.5"), Some(dec!(-0.5)));
    assert_eq!(safe_expr::parse_decimal_literal("42"), Some(dec!(42)));
    for bad in ["+250", ".5", "250.", "1e2", "1_000", "- 5", ""] {
        assert_eq!(safe_expr::parse_decimal_literal(bad), None, "{bad:?}");
    }
    let exact_max = format!("{}42", " ".repeat(8190));
    assert_eq!(exact_max.len(), 8192);
    assert_eq!(safe_expr::parse_decimal_literal(&exact_max), Some(dec!(42)));
    let over_max = format!("{}42", " ".repeat(8191));
    assert_eq!(over_max.len(), 8193);
    assert_eq!(safe_expr::parse_decimal_literal(&over_max), None);
}
