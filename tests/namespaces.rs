//! Hosting: variables, object namespaces, method registries, custom namespaces, programs, values.
use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use safe_expr::{
    Arity, Environment, Error, MethodRegistry, Namespace, ObjectNamespace, Program, ProgramCache,
    Value,
};
use std::sync::Arc;

struct Branch {
    region: &'static str,
    fee: Decimal,
}

struct Ctx {
    rate: Decimal,
    customer: Option<Customer>,
}

struct Customer {
    discount: Decimal,
}

fn ctx(customer: Option<Customer>) -> Ctx {
    Ctx {
        rate: dec!(0.05),
        customer,
    }
}

fn branch() -> ObjectNamespace<Ctx, Branch> {
    ObjectNamespace::shared(
        "branch",
        Arc::new(Branch {
            region: "north",
            fee: dec!(2.5),
        }),
    )
    .field("region", |b: &Branch| Ok(Value::from(b.region)))
    .method("fee_for", Arity::Exact(1), |b: &Branch, a| {
        Ok(Value::Num(b.fee * a[0].as_num()?))
    })
}

fn customer() -> ObjectNamespace<Ctx, Customer> {
    ObjectNamespace::from_context("customer", |c: &Ctx| c.customer.as_ref())
        .field("discount", |c: &Customer| Ok(Value::Num(c.discount)))
        .method("scaled", Arity::Exact(1), |c: &Customer, a| {
            Ok(Value::Num(c.discount * a[0].as_num()?))
        })
}

fn env() -> Environment<Ctx> {
    let mut env = Environment::new();
    env.variable("rate", |c: &Ctx| Ok(Value::Num(c.rate)));
    env.namespace(branch());
    env.namespace(customer());
    env
}

fn eval(src: &str, c: &Ctx) -> Result<Value, Error> {
    env().compile(src)?.eval(c)
}

#[test]
fn variables_read_the_context() {
    assert_eq!(
        eval("rate * 2", &ctx(None)).unwrap(),
        Value::Num(dec!(0.10))
    );
}

#[test]
fn variables_have_no_members() {
    assert_eq!(
        env().compile("rate.x").unwrap_err().message(),
        "unknown variable 'rate.x'"
    );
}

#[test]
fn shared_object_fields_and_methods() {
    let c = ctx(None);
    assert_eq!(
        eval("branch.region == 'north'", &c).unwrap(),
        Value::Bool(true)
    );
    assert_eq!(
        eval("branch.fee_for(4)", &c).unwrap(),
        Value::Num(dec!(10.0))
    );
}

#[test]
fn object_namespace_rejects_unknown_members_at_compile_time() {
    let e = env();
    assert_eq!(
        e.compile("branch.colour").unwrap_err().message(),
        "unknown variable 'branch.colour'"
    );
    assert_eq!(
        e.compile("branch.region.x").unwrap_err().message(),
        "unknown variable 'branch.region.x'"
    );
    assert_eq!(
        e.compile("branch.sub.fee_for(1)").unwrap_err().message(),
        "unknown method 'branch.sub.fee_for'"
    );
    assert_eq!(
        e.compile("branch.fee_for()").unwrap_err().message(),
        "method 'branch.fee_for' does not accept 0 argument(s)"
    );
    assert_eq!(
        e.compile("branch[1]").unwrap_err().message(),
        "unknown variable 'branch'"
    );
}

#[test]
fn per_context_objects_are_looked_up_on_each_evaluation() {
    let with = ctx(Some(Customer {
        discount: dec!(0.01),
    }));
    assert_eq!(
        eval("rate - customer.discount", &with).unwrap(),
        Value::Num(dec!(0.04))
    );
    assert_eq!(
        eval("customer.scaled(3)", &with).unwrap(),
        Value::Num(dec!(0.03))
    );
}

#[test]
fn missing_per_context_object_is_an_error_for_fields_and_methods() {
    let without = ctx(None);
    let msg = "no 'customer' object is available here";
    assert_eq!(
        eval("customer.discount", &without).unwrap_err().message(),
        msg
    );
    assert_eq!(
        eval("customer.scaled(1)", &without).unwrap_err().message(),
        msg
    );
}

#[test]
fn method_registry_registers_replaces_and_looks_up() {
    let mut m = MethodRegistry::<Branch>::new();
    m.register("fee_for", Arity::Exact(1), |_, _| Ok(Value::Num(dec!(1))))
        .register("double_fee", Arity::Exact(0), |b, _| {
            Ok(Value::Num(b.fee * dec!(2)))
        });
    m.register("fee_for", Arity::Exact(1), |b, a| {
        Ok(Value::Num(b.fee + a[0].as_num()?))
    });
    assert!(m.get("nope").is_none());
    let (arity, _) = m.get("fee_for").unwrap();
    assert_eq!(arity, Arity::Exact(1));

    let ns = ObjectNamespace::<(), Branch>::shared(
        "branch",
        Arc::new(Branch {
            region: "s",
            fee: dec!(3),
        }),
    )
    .methods(m.clone());
    let mut env = Environment::new();
    env.namespace(ns);
    assert_eq!(
        env.compile("branch.fee_for(1)").unwrap().eval(&()).unwrap(),
        Value::Num(dec!(4)),
        "the replacement wins"
    );
    assert_eq!(
        env.compile("branch.double_fee()")
            .unwrap()
            .eval(&())
            .unwrap(),
        Value::Num(dec!(6))
    );
}

#[test]
fn later_namespace_with_the_same_root_replaces_the_earlier_one() {
    let mut e = env();
    e.variable("rate", |_| Ok(Value::Num(dec!(1))));
    assert_eq!(
        e.compile("rate").unwrap().eval(&ctx(None)).unwrap(),
        Value::Num(dec!(1))
    );
}

struct Opaque;

impl Namespace<()> for Opaque {
    fn root(&self) -> &str {
        "opaque"
    }
}

#[test]
fn a_namespace_provides_nothing_by_default() {
    let mut e = Environment::<()>::new();
    e.namespace(Opaque);
    assert_eq!(
        e.compile("opaque").unwrap_err().message(),
        "unknown variable 'opaque'"
    );
    assert_eq!(
        e.compile("opaque[1]").unwrap_err().message(),
        "unknown variable 'opaque'"
    );
    assert_eq!(
        e.compile("opaque.f()").unwrap_err().message(),
        "unknown method 'opaque.f'"
    );
}

#[test]
fn host_errors_propagate_unchanged() {
    let mut e = Environment::<()>::new();
    e.variable("broken", |_| Err(Error::new("feed unavailable")));
    e.function("fails", Arity::Exact(0), |_| Err(Error::new("no quote")));
    assert_eq!(
        e.compile("broken + 1")
            .unwrap()
            .eval(&())
            .unwrap_err()
            .message(),
        "feed unavailable"
    );
    assert_eq!(
        e.compile("fails()")
            .unwrap()
            .eval(&())
            .unwrap_err()
            .message(),
        "no quote"
    );
}

#[test]
fn registered_functions_run_at_evaluation_time_even_with_literal_arguments() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    let mut e = Environment::<()>::new();
    e.function("tick", Arity::Exact(1), move |a| {
        counter.fetch_add(1, Ordering::SeqCst);
        Ok(a[0].clone())
    });
    let p = e.compile("tick(1)").unwrap();
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "not folded at compile time"
    );
    p.eval(&()).unwrap();
    p.eval(&()).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn programs_know_their_source_and_are_shareable() {
    fn shareable<T: Send + Sync>(_: &T) {}
    let p: Program<Ctx> = env().compile("rate + 1").unwrap();
    shareable(&p);
    assert_eq!(p.source(), "rate + 1");
    assert_eq!(format!("{p:?}"), "Program(\"rate + 1\")");
}

#[test]
fn cache_does_not_keep_failed_compilations() {
    let cache = ProgramCache::<Ctx>::new();
    let e = env();
    assert!(cache.is_empty());
    assert!(cache.get_or_compile("nope", &e).is_err());
    assert_eq!(cache.len(), 0);
    let a = cache.get_or_compile("rate", &e).unwrap();
    let b = cache.get_or_compile("rate", &e).unwrap();
    assert!(Arc::ptr_eq(&a, &b));
    assert_eq!(cache.len(), 1);
    assert!(!cache.is_empty());
}

#[test]
fn values_convert_and_report_their_types() {
    use chrono::NaiveDate;
    let date = NaiveDate::from_ymd_opt(2025, 1, 1).unwrap();
    for (v, name) in [
        (Value::from(dec!(1)), "number"),
        (Value::from(true), "bool"),
        (Value::from(date), "date"),
        (Value::Period { months: 1, days: 0 }, "period"),
        (Value::from("s"), "string"),
    ] {
        assert_eq!(v.type_name(), name);
    }
    assert_eq!(
        Value::from(date).as_num().unwrap_err().message(),
        "expected number, got date"
    );
    assert_eq!(
        Value::from("s").as_bool().unwrap_err().message(),
        "expected bool, got string"
    );
    assert_eq!(
        Value::from(true).as_date().unwrap_err().message(),
        "expected date, got bool"
    );
    assert_eq!(
        Value::from(dec!(1.5)).as_int().unwrap_err().message(),
        "expected whole number, got 1.5"
    );
    assert_eq!(
        Value::from(dec!(1e20)).as_int().unwrap_err().message(),
        "100000000000000000000 out of range"
    );
    assert_eq!(Value::from(dec!(-7)).as_int().unwrap(), -7);
}

#[test]
fn arity_accepts_its_bounds_only() {
    assert!(Arity::Exact(2).accepts(2));
    assert!(!Arity::Exact(2).accepts(1));
    assert!(!Arity::Exact(2).accepts(3));
    assert!(Arity::AtLeast(1).accepts(1));
    assert!(Arity::AtLeast(1).accepts(9));
    assert!(!Arity::AtLeast(1).accepts(0));
    assert!(Arity::Range(1, 2).accepts(1));
    assert!(Arity::Range(1, 2).accepts(2));
    assert!(!Arity::Range(1, 2).accepts(0));
    assert!(!Arity::Range(1, 2).accepts(3));
}
