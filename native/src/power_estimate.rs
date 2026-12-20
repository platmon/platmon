//! The experimental per-process power estimate (docs/reference/processes.md, Power estimate): an estimate,
//! not a reading, beside the processes observation only, off by default. The device's measured power over
//! the observation's window is split into an idle part (the lowest window of the last 10 minutes) and the
//! rest, which is divided by each process's share of the CPU time all processes used.
use crate::json::{round_to, Value};
use std::collections::VecDeque;

/// The latest /api/stats value, or None (the Sampler's current_value).
pub type Stats = Box<dyn Fn() -> Option<Value> + Send>;

/// How far back the idle power is looked for.
pub const IDLE_WINDOW_NS: i64 = 600 * 1_000_000_000;

struct Total {
    key: String,
    joules: f64,
    covered: f64,
    since: String,
    gaps: i64,
}

struct Snapshot {
    instance: String,
    scope: &'static str,
    totals: Vec<Total>,
}

/// The energy totals of the readings that make up the device's power: the `input` readings, else the
/// `package` ones (a PC with RAPL and no psys); (scope used, totals). None: no such reading.
fn snapshot(stats: &Value) -> Option<(&'static str, Snapshot)> {
    let instance = match stats.get("sample").and_then(|s| s.get("instance_id")) {
        Some(Value::Str(s)) => s.clone(),
        _ => return None,
    };
    let Some(Value::Obj(scopes)) = stats.get("power_scope") else { return None };
    let Some(energy @ Value::Obj(_)) = stats.get("energy") else { return None };
    let num = |v: &Value| match v {
        Value::Float(f) => Some(*f),
        Value::Int(i) => Some(*i as f64),
        _ => None,
    };
    for scope in ["input", "package"] {
        let totals: Vec<Total> = scopes.iter().filter(|(_, s)| *s == Value::from(scope)).filter_map(|(k, _)| {
            let e = energy.get(k)?;
            Some(Total { key: k.clone(), joules: num(e.get("joules")?)?, covered: num(e.get("covered_s")?)?,
                         since: e.get("since")?.to_py(), gaps: num(e.get("gaps")?)? as i64 })
        }).collect();
        if !totals.is_empty() {
            return Some((scope, Snapshot { instance, scope, totals }));
        }
    }
    None
}

enum Window {
    /// the device's average watts: each total's joules over its own covered seconds, added up
    Watts(f64),
    /// a total covered nothing new (a battery not read again since): the window is not over yet
    Open,
    /// a total restarted or has a gap, the readings' scope changed, or the snapshots are of another service run
    Broken,
}

fn average(a: &Snapshot, b: &Snapshot) -> Window {
    if a.instance != b.instance || a.scope != b.scope || a.totals.len() != b.totals.len() {
        return Window::Broken;
    }
    let mut sum = 0.0;
    for y in &b.totals {
        let Some(x) = a.totals.iter().find(|x| x.key == y.key) else { return Window::Broken };
        if x.since != y.since || x.gaps != y.gaps {
            return Window::Broken;
        }
        let covered = y.covered - x.covered;
        if covered <= 0.0 {
            return Window::Open;
        }
        sum += (y.joules - x.joules) / covered;
    }
    Window::Watts(sum)
}

pub struct Estimator {
    stats: Stats,
    last: Option<Snapshot>,
    /// (elapsed ns, average watts) of the windows of the last IDLE_WINDOW_NS
    recent: VecDeque<(i64, f64)>,
    /// the readings those windows measured: other readings (a battery that stopped discharging, so the
    /// RAPL package took over) are another total, whose idle starts again
    measured: (&'static str, Vec<Value>),
}

impl Estimator {
    pub fn new(stats: Stats) -> Estimator {
        Estimator { stats, last: None, recent: VecDeque::new(), measured: ("", Vec::new()) }
    }

    /// The `power_estimate` of one processes observation at now (elapsed ns). cpu_total: the CPU percent of
    /// every process this observation read, added up (None in the first observation); rows: the listed
    /// processes' (pid, cpu_percent).
    pub fn estimate(&mut self, now: i64, cpu_total: Option<f64>, rows: &[(i64, Option<f64>)]) -> Value {
        let mut out = Value::obj();
        out.set("experimental", Value::Bool(true));
        out.set("method", "cpu_share".into());
        let current = (self.stats)().as_ref().and_then(snapshot);
        let (scope, snap) = match current {
            Some(c) => c,
            None => {
                self.last = None;
                return unavailable(out, "no_power_reading");
            }
        };
        let keys: Vec<Value> = snap.totals.iter().map(|t| t.key.as_str().into()).collect();
        let watts = match self.last.as_ref().map(|a| average(a, &snap)) {
            Some(Window::Watts(w)) => {
                self.last = Some(snap);
                if self.measured.0 != scope || self.measured.1 != keys {
                    self.recent.clear();
                    self.measured = (scope, keys.clone());
                }
                self.recent.push_back((now, w));
                w
            }
            // nothing new to measure: the window goes on from the same start, and the last one's total stands
            Some(Window::Open) if !self.recent.is_empty() => self.recent.back().unwrap().1,
            Some(Window::Open) => return unavailable(out, "warmup"),
            _ => {
                self.last = Some(snap);
                return unavailable(out, "warmup"); // the first window, or one with a gap or a restart
            }
        };
        while self.recent.front().is_some_and(|(t, _)| now - t > IDLE_WINDOW_NS) {
            self.recent.pop_front();
        }
        let idle = self.recent.iter().map(|(_, w)| *w).fold(f64::INFINITY, f64::min);
        let dynamic = (watts - idle).max(0.0);
        out.set("reason", Value::Null);
        out.set("readings", Value::Arr(keys));
        out.set("scope", scope.into());
        out.set("total_w", round_to(watts, 2).into());
        out.set("idle_w", round_to(idle, 2).into());
        out.set("dynamic_w", round_to(dynamic, 2).into());
        out.set("idle_window_s", Value::Float(round_to((now - self.recent.front().map_or(now, |(t, _)| *t)) as f64 / 1e9, 1)));
        let share = |cpu: Option<f64>| match (cpu, cpu_total) {
            (Some(c), Some(t)) if t > 0.0 => Some(dynamic * c / t),
            (Some(_), Some(_)) => Some(0.0),
            _ => None,
        };
        out.set("processes", Value::Arr(rows.iter().map(|(pid, cpu)| {
            let mut p = Value::obj();
            p.set("pid", (*pid).into());
            p.set("watts", share(*cpu).map_or(Value::Null, |w| round_to(w, 2).into()));
            p
        }).collect()));
        out
    }
}

fn unavailable(mut out: Value, reason: &str) -> Value {
    out.set("reason", reason.into());
    for k in ["readings", "scope", "total_w", "idle_w", "dynamic_w", "idle_window_s", "processes"] {
        out.set(k, Value::Null);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;
    use std::sync::{Arc, Mutex};

    const S: i64 = 1_000_000_000;

    fn stats(instance: &str, scope: &str, joules: f64, covered: f64, gaps: i64) -> Value {
        parse(&format!(r#"{{"sample": {{"instance_id": "{}"}}, "power": {{"VDD_IN": 1.0, "VDD_CPU": 1.0}},
            "power_scope": {{"VDD_IN": "{}", "VDD_CPU": "component"}},
            "energy": {{"VDD_IN": {{"joules": {}, "method": "integrated", "since": 1.0, "covered_s": {}, "gaps": {}}},
                        "VDD_CPU": {{"joules": 999, "method": "integrated", "since": 1.0, "covered_s": {}, "gaps": 0}}}}}}"#,
            instance, scope, joules, covered, gaps, covered)).unwrap()
    }

    fn estimator() -> (Estimator, Arc<Mutex<Option<Value>>>) {
        let shared = Arc::new(Mutex::new(None));
        let s = shared.clone();
        (Estimator::new(Box::new(move || s.lock().unwrap().clone())), shared)
    }

    fn show(v: &Value, k: &str) -> String { v.get(k).unwrap().to_string(false) }

    #[test]
    fn idle_is_the_lowest_recent_window_and_the_rest_goes_by_cpu_share() {
        let (mut e, stats_now) = estimator();
        *stats_now.lock().unwrap() = Some(stats("i", "input", 0.0, 0.0, 0));
        assert_eq!(show(&e.estimate(0, None, &[]), "reason"), r#""warmup""#);
        *stats_now.lock().unwrap() = Some(stats("i", "input", 20.0, 5.0, 0)); // 4 W: the idle so far
        let v = e.estimate(5 * S, Some(50.0), &[(1, Some(50.0))]);
        assert_eq!((show(&v, "total_w"), show(&v, "idle_w"), show(&v, "dynamic_w")), ("4.0".into(), "4.0".into(), "0.0".into()));
        *stats_now.lock().unwrap() = Some(stats("i", "input", 50.0, 10.0, 0)); // 6 W
        let v = e.estimate(10 * S, Some(200.0), &[(1, Some(150.0)), (2, Some(50.0)), (3, None)]);
        assert_eq!(v.to_string(false), concat!(r#"{"experimental":true,"method":"cpu_share","reason":null,"readings":["VDD_IN"],"#,
            r#""scope":"input","total_w":6.0,"idle_w":4.0,"dynamic_w":2.0,"idle_window_s":5.0,"#,
            r#""processes":[{"pid":1,"watts":1.5},{"pid":2,"watts":0.5},{"pid":3,"watts":null}]}"#));
        // the 4 W window leaves the last 10 minutes: idle follows the lowest one left
        *stats_now.lock().unwrap() = Some(stats("i", "input", 50.0 + 6.0 * 600.0, 610.0, 0));
        let v = e.estimate(610 * S, Some(100.0), &[]);
        assert_eq!((show(&v, "idle_w"), show(&v, "dynamic_w")), ("6.0".into(), "0.0".into()));
    }

    #[test]
    fn no_reading_a_gap_or_a_restart_is_no_estimate() {
        let (mut e, stats_now) = estimator();
        assert_eq!(show(&e.estimate(0, None, &[]), "reason"), r#""no_power_reading""#); // no snapshot
        *stats_now.lock().unwrap() = Some(stats("i", "component", 0.0, 0.0, 0)); // nothing to make up the total
        assert_eq!(show(&e.estimate(S, None, &[]), "reason"), r#""no_power_reading""#);
        *stats_now.lock().unwrap() = Some(stats("i", "input", 0.0, 0.0, 0));
        e.estimate(2 * S, None, &[]);
        *stats_now.lock().unwrap() = Some(stats("i", "input", 10.0, 2.0, 1)); // a gap in between
        let v = e.estimate(4 * S, Some(1.0), &[(1, Some(1.0))]);
        assert_eq!((show(&v, "reason"), show(&v, "processes"), show(&v, "total_w")), (r#""warmup""#.into(), "null".into(), "null".into()));
        *stats_now.lock().unwrap() = Some(stats("j", "input", 12.0, 3.0, 1)); // a restart
        assert_eq!(show(&e.estimate(6 * S, Some(1.0), &[]), "reason"), r#""warmup""#);
    }

    #[test]
    fn a_total_that_moves_only_at_its_own_reads_is_measured_between_them() {
        // a battery read every 10 s and observations every 5 s: joules and covered_s step together at its reads
        let (mut e, stats_now) = estimator();
        *stats_now.lock().unwrap() = Some(stats("i", "input", 0.0, 0.0, 0));
        e.estimate(0, None, &[]);
        *stats_now.lock().unwrap() = Some(stats("i", "input", 0.0, 0.0, 0)); // not read again yet
        assert_eq!(show(&e.estimate(5 * S, Some(1.0), &[]), "reason"), r#""warmup""#);
        *stats_now.lock().unwrap() = Some(stats("i", "input", 200.0, 10.0, 0));
        assert_eq!(show(&e.estimate(10 * S, Some(1.0), &[]), "total_w"), "20.0");
        let v = e.estimate(15 * S, Some(1.0), &[(1, Some(1.0))]); // the window goes on: the last total stands
        assert_eq!((show(&v, "reason"), show(&v, "total_w"), show(&v, "idle_w")), ("null".into(), "20.0".into(), "20.0".into()));
        *stats_now.lock().unwrap() = Some(stats("i", "input", 500.0, 20.0, 0)); // 300 J over the 10 s since
        let v = e.estimate(20 * S, Some(1.0), &[(1, Some(1.0))]);
        assert_eq!((show(&v, "total_w"), show(&v, "idle_w"), show(&v, "processes")), ("30.0".into(), "20.0".into(), r#"[{"pid":1,"watts":10.0}]"#.into()));
    }

    #[test]
    fn other_readings_start_the_idle_again() {
        let (mut e, stats_now) = estimator();
        for (at, scope, joules, covered) in [(0, "input", 0.0, 0.0), (5, "input", 10.0, 5.0), (10, "package", 0.0, 0.0)] {
            *stats_now.lock().unwrap() = Some(stats("i", scope, joules, covered, 0));
            e.estimate(at * S, Some(1.0), &[]);
        }
        *stats_now.lock().unwrap() = Some(stats("i", "package", 40.0, 5.0, 0)); // 8 W: not compared with the 2 W input
        let v = e.estimate(15 * S, Some(1.0), &[]);
        assert_eq!((show(&v, "scope"), show(&v, "idle_w"), show(&v, "idle_window_s")), (r#""package""#.into(), "8.0".into(), "0.0".into()));
    }

    #[test]
    fn package_readings_when_there_is_no_input() {
        let (mut e, stats_now) = estimator();
        *stats_now.lock().unwrap() = Some(stats("i", "package", 0.0, 0.0, 0));
        e.estimate(0, None, &[]);
        *stats_now.lock().unwrap() = Some(stats("i", "package", 30.0, 5.0, 0));
        let v = e.estimate(5 * S, Some(0.0), &[(1, Some(0.0))]);
        assert_eq!((show(&v, "scope"), show(&v, "total_w"), show(&v, "processes")), (r#""package""#.into(), "6.0".into(), r#"[{"pid":1,"watts":0.0}]"#.into()));
    }
}
