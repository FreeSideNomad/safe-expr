//! Any input must compile or fail with an error, and any compiled program must evaluate or fail
//! with an error: never panic, hang or overflow the stack.
#![no_main]
use libfuzzer_sys::fuzz_target;
use rust_decimal::Decimal;
use safe_expr::{Arity, MapContext, Value};

fuzz_target!(|data: &[u8]| {
    let Ok(src) = std::str::from_utf8(data) else {
        return;
    };
    let mut c = MapContext::new();
    c.set("x", Decimal::new(2150, 2));
    c.set("account.balance", Decimal::new(-12345, 1));
    c.set(
        "value_date",
        chrono::NaiveDate::from_ymd_opt(2025, 1, 31).unwrap(),
    );
    c.set("name", "beta");
    c.set_indexed(
        "rate",
        [(
            chrono::NaiveDate::from_ymd_opt(2025, 1, 1).unwrap(),
            Decimal::new(5, 2),
        )],
    );
    c.set_method("calc", "twice", Arity::Exact(1), |a| {
        Ok(Value::Num(a[0].as_num()? * Decimal::TWO))
    });
    if let Ok(p) = c.environment().compile(src) {
        let _ = p.eval(&c);
    }
});
