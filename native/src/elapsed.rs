//! Values of the elapsed clock as the runtime publishes them: nanoseconds as milliseconds, seconds as
//! nanoseconds and the clock's description. Shared by the runtime, its stores (history, replay, the slow
//! groups) and the collectors, so that none of them depends on another for these; the clocks themselves
//! are platform's.
use crate::json::{self, Value};

/// sampler.ms: nanoseconds as milliseconds, three decimals.
pub fn ms(ns: i64) -> f64 {
    json::round_to(ns as f64 / 1e6, 3)
}

/// Python's round(seconds * 1e9): whole nanoseconds, ties to even.
pub fn seconds_ns(s: f64) -> i64 {
    (s * 1e9).round_ties_even() as i64
}

/// {"source", "suspend_aware"} of the elapsed clock (pick_clock's description).
pub fn clock_value(source: &str) -> Value {
    let mut v = Value::obj();
    v.set("source", source.into());
    v.set("suspend_aware", Value::Bool(source == "boottime"));
    v
}
