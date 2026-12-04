//! The language, operator by operator and function by function, including every error.
use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use safe_expr::Date;
use safe_expr::{Environment, MapContext, Value};

fn d(y: i16, m: i8, day: i8) -> Date {
    Date::new(y, m, day).unwrap()
}

fn ctx() -> MapContext {
    let mut c = MapContext::new();
    c.set("x", dec!(21));
    c.set("value_date", d(2025, 3, 15));
    c.set("name", "beta");
    c.set_indexed("rate", [(d(2025, 1, 1), dec!(0.02))]);
    c
}

fn eval(src: &str) -> Value {
    let c = ctx();
    let p = c
        .environment()
        .compile(src)
        .unwrap_or_else(|e| panic!("compile `{src}`: {e}"));
    p.eval(&c).unwrap_or_else(|e| panic!("eval `{src}`: {e}"))
}

fn num(src: &str) -> Decimal {
    eval(src).as_num().unwrap()
}

fn yes(src: &str) -> bool {
    eval(src).as_bool().unwrap()
}

fn date(src: &str) -> Date {
    eval(src).as_date().unwrap()
}

fn compile_err(src: &str) -> String {
    match ctx().environment().compile(src) {
        Ok(_) => panic!("`{src}` compiled"),
        Err(e) => e.to_string(),
    }
}

fn eval_err(src: &str) -> String {
    let c = ctx();
    let p = c
        .environment()
        .compile(src)
        .unwrap_or_else(|e| panic!("compile `{src}`: {e}"));
    match p.eval(&c) {
        Ok(v) => panic!("`{src}` evaluated to {v:?}"),
        Err(e) => e.to_string(),
    }
}

// ---- literals -------------------------------------------------------------------------

#[test]
fn boolean_literals() {
    assert_eq!(eval("true"), Value::Bool(true));
    assert_eq!(eval("false"), Value::Bool(false));
}

#[test]
fn number_literals_allow_underscores_and_are_exact() {
    assert_eq!(num("1_000_000 + 0.5"), dec!(1000000.5));
    assert!(yes("0.1 + 0.2 == 0.3"));
}

#[test]
fn number_literal_beyond_decimal_range_is_a_syntax_error() {
    assert!(
        compile_err("123456789012345678901234567890").starts_with("syntax error at 0: bad number")
    );
}

#[test]
fn strings_use_single_or_double_quotes() {
    assert!(yes("'beta' == \"beta\""));
    assert!(yes("name == 'beta'"));
}

// ---- comparisons ------------------------------------------------------------------------

#[test]
fn every_comparison_on_numbers() {
    for (src, want) in [
        ("1 < 2", true),
        ("2 < 2", false),
        ("2 <= 2", true),
        ("3 <= 2", false),
        ("3 > 2", true),
        ("2 > 2", false),
        ("2 >= 2", true),
        ("1 >= 2", false),
        ("2 == 2", true),
        ("2 != 2", false),
    ] {
        assert_eq!(yes(src), want, "{src}");
    }
}

#[test]
fn every_comparison_on_dates() {
    for (src, want) in [
        ("date(2025, 1, 1) < value_date", true),
        ("value_date < value_date", false),
        ("value_date <= value_date", true),
        ("value_date > date(2025, 1, 1)", true),
        ("value_date > value_date", false),
        ("value_date >= value_date", true),
        ("date(2025, 1, 1) >= value_date", false),
        ("value_date == date(2025, 3, 15)", true),
    ] {
        assert_eq!(yes(src), want, "{src}");
    }
}

#[test]
fn every_comparison_on_strings() {
    for (src, want) in [
        ("'alpha' < name", true),
        ("name < name", false),
        ("name <= 'beta'", true),
        ("'gamma' > name", true),
        ("name > name", false),
        ("name >= 'beta'", true),
        ("name >= 'gamma'", false),
        ("name != 'beta'", false),
    ] {
        assert_eq!(yes(src), want, "{src}");
    }
}

#[test]
fn equality_across_types_is_false_not_an_error() {
    assert!(!yes("1 == '1'"));
    assert!(yes("1 != '1'"));
    assert!(!yes("true == 1"));
}

#[test]
fn ordering_across_types_is_an_error() {
    assert_eq!(eval_err("1 < name"), "cannot compare number with string");
    assert_eq!(
        eval_err("value_date >= 1"),
        "cannot compare date with number"
    );
}

// ---- unary operators ------------------------------------------------------------------

#[test]
fn unary_minus_negates_numbers_and_periods() {
    assert_eq!(num("-x"), dec!(-21));
    assert_eq!(num("-(-3)"), dec!(3));
    assert_eq!(num("2 - -1"), dec!(3));
    assert_eq!(date("value_date + -days(2)"), d(2025, 3, 13));
}

#[test]
fn unary_minus_on_other_types_is_an_error() {
    assert_eq!(eval_err("-name"), "cannot negate string");
    assert_eq!(eval_err("-true"), "cannot negate bool");
    assert_eq!(eval_err("-value_date"), "cannot negate date");
}

#[test]
fn not_negates_booleans_only() {
    assert!(!yes("!true"));
    assert!(yes("!false"));
    assert!(!yes("!false && false"), "! binds tighter than &&");
    assert_eq!(eval_err("!x"), "expected bool, got number");
}

// ---- arithmetic ---------------------------------------------------------------------------

#[test]
fn remainder_and_powers() {
    assert_eq!(num("7 % 3"), dec!(1));
    assert_eq!(eval_err("7 % 0"), "division by zero");
    assert_eq!(num("2 ^ 10"), dec!(1024));
    assert_eq!(num("2 ^ -1"), dec!(0.5));
    assert_eq!(eval_err("10 ^ 100"), "arithmetic overflow");
}

#[test]
fn arithmetic_on_wrong_types_names_the_operator() {
    assert_eq!(
        eval_err("name + 1"),
        "cannot apply '+' to string and number"
    );
    assert_eq!(
        eval_err("value_date * 2"),
        "cannot apply '*' to date and number"
    );
    assert_eq!(
        eval_err("true - false"),
        "cannot apply '-' to bool and bool"
    );
}

#[test]
fn comparison_binds_looser_than_arithmetic() {
    assert!(yes("1 + 1 == 2"));
    assert!(yes("2 * 3 > 5 && 1 < 2"));
}

// ---- dates and periods ------------------------------------------------------------------

#[test]
fn date_minus_date_is_days() {
    assert_eq!(num("date(2025, 3, 1) - date(2025, 2, 1)"), dec!(28));
    assert_eq!(num("date(2025, 2, 1) - date(2025, 3, 1)"), dec!(-28));
}

#[test]
fn periods_add_up_and_apply_months_first() {
    assert_eq!(date("value_date + (months(1) + days(1))"), d(2025, 4, 16));
    assert_eq!(
        date("date(2025, 1, 31) + (months(1) + days(1))"),
        d(2025, 3, 1)
    );
    assert_eq!(date("days(2) + value_date"), d(2025, 3, 17));
    assert_eq!(date("value_date - years(1)"), d(2024, 3, 15));
}

#[test]
fn period_overflow_is_an_error_not_a_panic() {
    assert_eq!(
        eval_err("months(2147483647) + months(1)"),
        "period out of range"
    );
    assert_eq!(eval_err("-months(-2147483648)"), "period out of range");
    assert_eq!(
        eval_err("value_date - months(-2147483648)"),
        "period out of range"
    );
    assert_eq!(eval_err("years(200000000)"), "period out of range");
    assert_eq!(eval_err("value_date + years(9000000)"), "date out of range");
}

// ---- logic and conditionals ---------------------------------------------------------------

#[test]
fn conditional_needs_a_boolean_and_nests_to_the_right() {
    assert_eq!(num("false ? 1 : true ? 2 : 3"), dec!(2));
    assert_eq!(eval_err("x ? 1 : 2"), "expected bool, got number");
    assert_eq!(eval_err("x && true"), "expected bool, got number");
    assert_eq!(eval_err("false || x"), "expected bool, got number");
}

// ---- functions ----------------------------------------------------------------------------

#[test]
fn rounding_and_truncation_functions() {
    assert_eq!(num("abs(-2)"), dec!(2));
    assert_eq!(num("floor(-1.5)"), dec!(-2));
    assert_eq!(num("ceil(-1.5)"), dec!(-1));
    assert_eq!(num("trunc(-1.7)"), dec!(-1));
    assert_eq!(num("round(2.5)"), dec!(2));
    assert_eq!(num("round(3.5)"), dec!(4));
    assert_eq!(num("round(1.005, 2)"), dec!(1.00));
    assert_eq!(num("round(1.015, 2)"), dec!(1.02));
}

#[test]
fn round_rejects_bad_decimal_places() {
    assert_eq!(
        eval_err("round(1, 29)"),
        "round: decimal places must be 0..=28"
    );
    assert_eq!(
        eval_err("round(1, -1)"),
        "round: decimal places must be 0..=28"
    );
    assert_eq!(eval_err("round(1, 1.5)"), "expected whole number, got 1.5");
}

#[test]
fn powers_roots_and_logarithms() {
    assert_eq!(num("sqrt(16)"), dec!(4));
    assert_eq!(num("exp(0)"), dec!(1));
    assert_eq!(num("ln(1)"), dec!(0));
    assert_eq!(num("log10(100)"), dec!(2));
    assert_eq!(num("pow(2, 10)"), dec!(1024));
    assert_eq!(num("round(pow(2, 0.5), 6)"), dec!(1.414214));
}

#[test]
fn math_functions_reject_invalid_arguments() {
    assert_eq!(eval_err("sqrt(-1)"), "sqrt: invalid argument");
    assert_eq!(eval_err("ln(0)"), "ln: invalid argument");
    assert_eq!(eval_err("ln(-1)"), "ln: invalid argument");
    assert_eq!(eval_err("log10(0)"), "log10: invalid argument");
    assert_eq!(eval_err("exp(1000)"), "exp: invalid argument");
    assert_eq!(eval_err("abs(name)"), "expected number, got string");
}

#[test]
fn min_and_max_take_one_or_more_numbers() {
    assert_eq!(num("min(3, 1, 2)"), dec!(1));
    assert_eq!(num("max(3, 1, 2)"), dec!(3));
    assert_eq!(num("max(7)"), dec!(7));
    assert_eq!(
        compile_err("min()"),
        "function 'min' does not accept 0 argument(s)"
    );
    assert_eq!(eval_err("max(1, name)"), "expected number, got string");
}

#[test]
fn date_constructor_validates() {
    assert_eq!(date("date(2024, 2, 29)"), d(2024, 2, 29));
    assert_eq!(eval_err("date(2025, 2, 29)"), "invalid date 2025-2-29");
    assert_eq!(eval_err("date(2025, 13, 1)"), "invalid date 2025-13-1");
    assert_eq!(eval_err("date(2025, -1, 1)"), "invalid date 2025--1-1");
    assert_eq!(
        eval_err("date(2025.5, 1, 1)"),
        "expected whole number, got 2025.5"
    );
}

#[test]
fn period_constructors_validate() {
    assert_eq!(eval_err("days(1.5)"), "expected whole number, got 1.5");
    assert_eq!(eval_err("months(3000000000)"), "period out of range");
    assert_eq!(eval_err("days(name)"), "expected number, got string");
}

#[test]
fn calendar_functions() {
    assert_eq!(date("add_months(date(2025, 1, 31), 1)"), d(2025, 2, 28));
    assert_eq!(date("add_months(date(2025, 1, 31), -1)"), d(2024, 12, 31));
    assert_eq!(
        eval_err("add_months(value_date, 3000000000)"),
        "months out of range"
    );
    assert_eq!(num("year(value_date)"), dec!(2025));
    assert_eq!(num("month(value_date)"), dec!(3));
    assert_eq!(num("day(value_date)"), dec!(15));
    assert_eq!(num("days_in_month(date(2024, 2, 1))"), dec!(29));
    assert_eq!(num("days_in_month(date(2025, 4, 1))"), dec!(30));
    assert_eq!(num("days_in_year(date(2024, 6, 1))"), dec!(366));
    assert_eq!(num("days_in_year(date(2025, 6, 1))"), dec!(365));
    assert_eq!(date("start_of_month(value_date)"), d(2025, 3, 1));
    assert_eq!(date("end_of_month(date(2024, 2, 10))"), d(2024, 2, 29));
    assert_eq!(
        num("days_between(date(2025, 1, 1), date(2025, 3, 1))"),
        dec!(59)
    );
    assert_eq!(eval_err("year(1)"), "expected date, got number");
}

// ---- names ----------------------------------------------------------------------------------

#[test]
fn indexed_names_must_be_indexed_and_plain_names_must_not() {
    assert_eq!(
        compile_err("rate"),
        "'rate' must be indexed, e.g. rate[value_date]"
    );
    assert_eq!(compile_err("x[value_date]"), "'x' cannot be indexed");
    assert_eq!(compile_err("nope[value_date]"), "unknown variable 'nope'");
    assert_eq!(
        eval_err("rate[date(2024, 12, 31)]"),
        "no value on or before 2024-12-31"
    );
    assert_eq!(eval_err("rate[1]"), "expected date, got number");
}

#[test]
fn only_names_have_members_and_only_functions_are_called() {
    assert_eq!(compile_err("(1 + 2).y"), "member access on a non-object");
    assert_eq!(
        compile_err("(1 + 2)[0]"),
        "only named values can be indexed"
    );
    assert_eq!(
        compile_err("1(2)"),
        "only functions and methods can be called"
    );
    assert_eq!(compile_err("(1 + 2).f()"), "cannot call 'f' here");
    assert_eq!(compile_err("nope.f()"), "unknown method 'nope.f'");
    assert_eq!(compile_err("x.f()"), "unknown method 'x.f'");
}

// ---- syntax errors -----------------------------------------------------------------------------

#[test]
fn syntax_errors_name_the_position_and_the_problem() {
    for (src, want) in [
        ("1 +", "syntax error at 3: unexpected end of expression"),
        (
            "(1",
            "syntax error at 2: expected ')' but found end of expression",
        ),
        (
            "x.",
            "syntax error at 2: expected property name, found end of expression",
        ),
        (
            "x.1",
            "syntax error at 2: expected property name, found number 1",
        ),
        ("1 2", "syntax error at 2: unexpected number 2"),
        ("1 #", "syntax error at 2: unexpected character '#'"),
        ("1 £", "syntax error at 2: unexpected character '£'"),
        ("max(1,)", "syntax error at 6: unexpected ')'"),
        (
            "true ? 1",
            "syntax error at 8: expected ':' but found end of expression",
        ),
        (
            "rate[value_date",
            "syntax error at 15: expected ']' but found end of expression",
        ),
        ("'open", "syntax error at 0: unterminated string"),
        ("x y", "syntax error at 2: unexpected 'y'"),
        ("1 'a'", "syntax error at 2: unexpected string \"a\""),
        ("(1))", "syntax error at 3: unexpected ')'"),
        ("", "syntax error at 0: unexpected end of expression"),
    ] {
        assert_eq!(compile_err(src), want, "{src}");
    }
}

// ---- limits ---------------------------------------------------------------------------------

#[test]
fn source_length_limit_is_8192_bytes() {
    let at_limit = format!("1{}", " ".repeat(8191));
    assert_eq!(num(&at_limit), dec!(1));
    let over = format!("1{}", " ".repeat(8192));
    assert_eq!(compile_err(&over), "expression longer than 8192 bytes");
}

#[test]
fn nesting_limit_is_63_parentheses() {
    let nested = |n: usize| format!("{}1{}", "(".repeat(n), ")".repeat(n));
    assert_eq!(num(&nested(63)), dec!(1));
    assert_eq!(
        compile_err(&nested(64)),
        "syntax error at 64: expression nested too deeply"
    );
}

#[test]
fn tree_height_limit_is_256() {
    let chain = |ops: usize| format!("1{}", "+1".repeat(ops));
    assert_eq!(num(&chain(255)), dec!(256));
    assert_eq!(
        compile_err(&chain(256)),
        "syntax error at 511: expression too complex"
    );
}

// ---- environments ------------------------------------------------------------------------------

#[test]
fn empty_environment_has_no_functions() {
    let env = Environment::<()>::empty();
    assert_eq!(
        env.compile("abs(1)").unwrap_err().to_string(),
        "unknown function 'abs'"
    );
    assert_eq!(
        env.compile("1 + 2").unwrap().eval(&()).unwrap(),
        Value::Num(dec!(3))
    );
}

#[test]
fn functions_can_be_registered_through_functions_mut() {
    let mut env = Environment::<()>::empty();
    env.functions_mut()
        .register("answer", safe_expr::Arity::Exact(0), |_| {
            Ok(Value::Num(dec!(42)))
        });
    assert_eq!(
        env.compile("answer() + 0").unwrap().eval(&()).unwrap(),
        Value::Num(dec!(42))
    );
}

#[test]
fn map_context_values_and_series_can_be_replaced() {
    let mut c = ctx();
    let env = c.environment();
    let p = env.compile("x + rate[value_date]").unwrap();
    c.set("x", dec!(1));
    c.set_indexed("rate", [(d(2025, 1, 1), dec!(0.5))]);
    assert_eq!(p.eval(&c).unwrap(), Value::Num(dec!(1.5)));
}

#[test]
fn errors_inside_call_arguments_are_reported() {
    assert_eq!(compile_err("abs(nope)"), "unknown variable 'nope'");
    assert_eq!(compile_err("rate.get(nope)"), "unknown variable 'nope'");
}

#[test]
fn integer_exponents_beyond_i64_still_work() {
    assert_eq!(num("1 ^ 100000000000000000000"), dec!(1));
}

#[test]
fn every_arithmetic_operator_names_itself_in_type_errors() {
    assert_eq!(
        eval_err("name / 1"),
        "cannot apply '/' to string and number"
    );
    assert_eq!(
        eval_err("name % 1"),
        "cannot apply '%' to string and number"
    );
    assert_eq!(
        eval_err("name ^ 1"),
        "cannot apply '^' to string and number"
    );
}

#[test]
fn environments_can_be_cloned_and_defaulted() {
    let base = Environment::<()>::default();
    let mut extended = base.clone();
    extended.function("one", safe_expr::Arity::Exact(0), |_| {
        Ok(Value::Num(dec!(1)))
    });
    assert!(base.compile("one()").is_err(), "the clone is independent");
    assert_eq!(
        extended
            .compile("one() + abs(-1)")
            .unwrap()
            .eval(&())
            .unwrap(),
        Value::Num(dec!(2))
    );
}

#[test]
fn only_names_can_be_indexed_or_called() {
    let env = Environment::<()>::new();
    assert_eq!(
        env.compile("(1 + 2)[1]").unwrap_err().message(),
        "only named values can be indexed"
    );
    assert_eq!(
        env.compile("round(1)(2)").unwrap_err().message(),
        "only functions and methods can be called"
    );
}

#[test]
fn every_kind_of_node_counts_towards_the_tree_height() {
    let mut c = ctx();
    c.set("a.b", dec!(1));
    let env = c.environment();
    // each leaf is two levels high; 254 additions on top reach the limit of 256, 255 exceed it
    for leaf in [
        "-1",
        "!true",
        "(true ? 1 : 2)",
        "a.b",
        "rate[value_date]",
        "abs(1)",
    ] {
        let src = |ops: usize| format!("{leaf}{}", "+1".repeat(ops));
        assert!(env.compile(&src(254)).is_ok(), "{leaf} with 254 additions");
        let e = env.compile(&src(255)).unwrap_err().to_string();
        assert!(e.ends_with("expression too complex"), "{leaf}: {e}");
    }
}

#[test]
fn a_dot_after_a_number_is_member_access_not_a_decimal_point() {
    assert_eq!(compile_err("2.x"), "member access on a non-object");
    assert_eq!(
        compile_err("1."),
        "syntax error at 2: expected property name, found end of expression"
    );
    assert_eq!(num("2.5"), dec!(2.5));
}

#[test]
fn a_closing_bracket_must_match() {
    assert_eq!(
        compile_err("(1 + 2]"),
        "syntax error at 6: expected ')' but found ']'"
    );
    assert_eq!(
        compile_err("rate[value_date)"),
        "syntax error at 15: expected ']' but found ')'"
    );
}

#[test]
fn nested_conditionals_group_to_the_right() {
    // grouped to the left this would be `(true ? 1 : false) ? 2 : 3`, a type error
    assert_eq!(num("true ? 1 : false ? 2 : 3"), dec!(1));
}
