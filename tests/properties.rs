//! Property tests: generated expressions against a reference evaluator, and arbitrary input
//! against the "never panics" guarantee. Set PROPTEST_CASES for longer runs.
use proptest::prelude::*;
use rust_decimal::Decimal;
use safe_expr::{Environment, MapContext, Value};

// ---- a small arithmetic language with a reference evaluator ----------------------------

#[derive(Debug, Clone)]
enum E {
    Num(Decimal),
    Var(usize),
    Neg(Box<E>),
    Bin(&'static str, Box<E>, Box<E>),
    Min(Box<E>, Box<E>),
    Abs(Box<E>),
    /// `a < b ? c : d`
    Cond(Box<E>, Box<E>, Box<E>, Box<E>),
}

const VARS: [&str; 3] = ["a", "b.c", "d.e.f"];

fn values() -> impl Strategy<Value = Decimal> {
    (-1_000_000i64..1_000_000, 0u32..4).prop_map(|(m, scale)| Decimal::new(m, scale))
}

fn expr() -> impl Strategy<Value = E> {
    let leaf = prop_oneof![values().prop_map(E::Num), (0..VARS.len()).prop_map(E::Var)];
    leaf.prop_recursive(6, 48, 4, |inner| {
        prop_oneof![
            inner.clone().prop_map(|e| E::Neg(Box::new(e))),
            (
                prop::sample::select(vec!["+", "-", "*", "/", "%"]),
                inner.clone(),
                inner.clone()
            )
                .prop_map(|(op, l, r)| E::Bin(op, Box::new(l), Box::new(r))),
            (inner.clone(), inner.clone()).prop_map(|(l, r)| E::Min(Box::new(l), Box::new(r))),
            inner.clone().prop_map(|e| E::Abs(Box::new(e))),
            (inner.clone(), inner.clone(), inner.clone(), inner).prop_map(|(a, b, c, d)| E::Cond(
                Box::new(a),
                Box::new(b),
                Box::new(c),
                Box::new(d)
            )),
        ]
    })
}

/// Fully parenthesised source. With `literals`, variables are printed as their values.
fn print(e: &E, vars: &[Decimal], literals: bool) -> String {
    let p = |e: &E| print(e, vars, literals);
    let lit = |n: Decimal| {
        if n.is_sign_negative() {
            format!("(0 - {})", n.abs())
        } else {
            n.to_string()
        }
    };
    match e {
        E::Num(n) => lit(*n),
        E::Var(i) if literals => lit(vars[*i]),
        E::Var(i) => VARS[*i].to_string(),
        E::Neg(x) => format!("(-{})", p(x)),
        E::Bin(op, l, r) => format!("({} {op} {})", p(l), p(r)),
        E::Min(l, r) => format!("min({}, {})", p(l), p(r)),
        E::Abs(x) => format!("abs({})", p(x)),
        E::Cond(a, b, c, d) => format!("({} < {} ? {} : {})", p(a), p(b), p(c), p(d)),
    }
}

/// Reference semantics: checked decimal arithmetic; `None` where the engine must report an error.
fn reference(e: &E, vars: &[Decimal]) -> Option<Decimal> {
    let r = |e: &E| reference(e, vars);
    match e {
        E::Num(n) => Some(*n),
        E::Var(i) => Some(vars[*i]),
        E::Neg(x) => Some(-r(x)?),
        E::Bin(op, l, rhs) => {
            let (a, b) = (r(l)?, r(rhs)?);
            match *op {
                "+" => a.checked_add(b),
                "-" => a.checked_sub(b),
                "*" => a.checked_mul(b),
                "/" if b.is_zero() => None,
                "/" => a.checked_div(b),
                "%" if b.is_zero() => None,
                _ => a.checked_rem(b),
            }
        }
        E::Min(l, rhs) => Some(r(l)?.min(r(rhs)?)),
        E::Abs(x) => Some(r(x)?.abs()),
        E::Cond(a, b, c, d) => {
            if r(a)? < r(b)? {
                r(c)
            } else {
                r(d)
            }
        }
    }
}

fn context(vars: &[Decimal]) -> MapContext {
    let mut c = MapContext::new();
    for (name, v) in VARS.iter().zip(vars) {
        c.set(name, *v);
    }
    c
}

fn run(src: &str, c: &MapContext) -> Option<Decimal> {
    let p = c
        .environment()
        .compile(src)
        .unwrap_or_else(|e| panic!("`{src}` did not compile: {e}"));
    p.eval(c).ok().map(|v| v.as_num().unwrap())
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: std::env::var("PROPTEST_CASES").ok().and_then(|s| s.parse().ok()).unwrap_or(512),
        ..ProptestConfig::default()
    })]

    /// The compiled evaluator agrees with the reference, including which inputs are errors.
    #[test]
    fn evaluator_matches_reference(e in expr(), vars in prop::collection::vec(values(), 3)) {
        let c = context(&vars);
        prop_assert_eq!(run(&print(&e, &vars, false), &c), reference(&e, &vars));
    }

    /// Constant folding at compile time gives the same answer as evaluating at run time.
    #[test]
    fn folded_literals_match_runtime_variables(e in expr(), vars in prop::collection::vec(values(), 3)) {
        let c = context(&vars);
        prop_assert_eq!(run(&print(&e, &vars, true), &c), run(&print(&e, &vars, false), &c));
    }

    /// Arbitrary text never panics, in compilation or evaluation.
    #[test]
    fn arbitrary_text_never_panics(src in "\\PC{0,200}") {
        let c = context(&[Decimal::ONE, Decimal::TWO, Decimal::TEN]);
        if let Ok(p) = c.environment().compile(&src) {
            let _ = p.eval(&c);
        }
    }

    /// Text built from the language's own tokens never panics either (much denser in valid programs).
    #[test]
    fn token_soup_never_panics(tokens in prop::collection::vec(prop::sample::select(vec![
        "1", "0", "2.5", "-", "+", "*", "/", "%", "^", "(", ")", "[", "]", ".", ",", "<", "<=", ">",
        ">=", "==", "!=", "!", "&&", "||", "?", ":", "a", "b.c", "d.e.f", "true", "false", "'s'",
        "abs", "min", "max", "round", "date", "days", "months", "years", "sqrt", "ln", "exp", "pow",
        "end_of_month", "date(2025, 1, 31)", "99999999999999999999999999",
    ]), 0..60)) {
        let src = tokens.join(" ");
        let c = context(&[Decimal::ONE, Decimal::TWO, Decimal::TEN]);
        if let Ok(p) = c.environment().compile(&src) {
            let _ = p.eval(&c);
        }
    }

    /// Deep nesting of any kind is rejected cleanly instead of overflowing the stack.
    #[test]
    fn deep_nesting_is_rejected_cleanly(depth in 0usize..2000, op in prop::sample::select(vec!["-", "!", "("])) {
        let src = match op {
            "(" => format!("{}1{}", "(".repeat(depth), ")".repeat(depth)),
            unary => format!("{}1", unary.repeat(depth)),
        };
        let env = Environment::<()>::new();
        if let Ok(p) = env.compile(&src) {
            let _ = p.eval(&());
        }
    }
}

#[test]
fn reference_sanity() {
    let vars = [Decimal::ONE, Decimal::TWO, Decimal::TEN];
    let e = E::Bin(
        "-",
        Box::new(E::Var(2)),
        Box::new(E::Num(Decimal::new(25, 1))),
    );
    assert_eq!(print(&e, &vars, false), "(d.e.f - 2.5)");
    assert_eq!(
        run(&print(&e, &vars, false), &context(&vars)),
        Some(Decimal::new(75, 1))
    );
    let _ = Value::Bool(true);
}
