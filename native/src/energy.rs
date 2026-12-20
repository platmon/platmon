//! Energy totals beside the instantaneous power (docs/reference/api.md, Energy): each power reading's watts
//! integrated over the published collections (trapezoids between two reads), or the difference of its
//! hardware counter where the collector gives one (RAPL), never across a gap.
use crate::json::{round_to, Value};
use crate::metadata;

struct Track {
    /// the reading's sensor_meta source id: another id is another sensor, whose total starts again
    id: Option<String>,
    joules: f64,
    since: f64,
    covered_ns: i64,
    gaps: i64,
    /// the last read (elapsed ns, watts, counter); None after a gap, so the next read starts a new segment
    last: Option<(i64, f64, Option<Counter>)>,
}

/// A collector's running total: its joules, and the seconds they cover where the collector integrated
/// them itself (a battery, which moves only at its own reads); None: the time between collections.
#[derive(Clone, Copy)]
struct Counter {
    joules: f64,
    covered_s: Option<f64>,
}

#[derive(Default)]
pub struct Energy {
    tracks: Vec<(String, Track)>,
}

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Float(f) if f.is_finite() => Some(*f),
        Value::Int(i) => Some(*i as f64),
        _ => None,
    }
}

impl Energy {
    /// A collection failed or was dropped: no total is carried across it.
    pub fn break_all(&mut self) {
        for (_, t) in &mut self.tracks {
            t.last = None;
        }
    }

    /// Adds this snapshot's power readings to their totals and writes `energy` (beside `power`) and
    /// `gpu.energy`. counters: {power key: joules} of the readings read from a hardware counter, whose
    /// difference is taken instead of the watts' trapezoids. started: the collection's start on the elapsed
    /// clock; a read's time is the middle of its sensor_meta read, else the start. Two reads further apart
    /// than gap_ns are a gap.
    pub fn add(&mut self, stats: &mut Value, meta: &Value, counters: &Value, started: i64, started_at: f64, gap_ns: i64) {
        let mut readings: Vec<(String, String, f64)> = Vec::new(); // (track key, pointer, watts)
        if let Some(Value::Obj(power)) = stats.get("power") {
            for (k, v) in power {
                if let Some(w) = number(v) {
                    readings.push((format!("power/{}", k), metadata::pointer(&["power", k]), w));
                }
            }
        }
        if let Some(w) = stats.get("gpu").and_then(|g| g.get("power")).and_then(number) {
            readings.push(("gpu".into(), "/gpu/power".into(), w));
        }
        let seen: Vec<&str> = readings.iter().map(|(k, _, _)| k.as_str()).collect();
        for (k, t) in &mut self.tracks {
            if !seen.contains(&k.as_str()) {
                t.last = None; // missing from this snapshot: a gap for when it comes back
            }
        }
        let mut table = Value::obj();
        let mut gpu = None;
        for (key, ptr, w) in &readings {
            let m = meta.get(ptr);
            let id = m.and_then(|m| m.get("id")).and_then(|v| if let Value::Str(s) = v { Some(s.clone()) } else { None });
            let read = m.and_then(|m| m.get("read")).filter(|r| !r.is_null());
            let mid = read.and_then(|r| Some((number(r.get("started_offset_ms")?)? + number(r.get("completed_offset_ms")?)?) / 2.0));
            let at = started + mid.map_or(0, |ms| (ms * 1e6) as i64);
            // a counter: its joules, or {"joules", "method", "covered_s"} for one the collector integrated
            // itself (a battery), whose joules and covered time move together at its own reads
            let entry = key.strip_prefix("power/").and_then(|k| counters.get(k));
            let counter = entry.and_then(|c| match number(c) {
                Some(joules) => Some(Counter { joules, covered_s: None }),
                None => Some(Counter { joules: number(c.get("joules")?)?, covered_s: c.get("covered_s").and_then(number) }),
            });
            let method = match entry.and_then(|c| c.get("method")) {
                Some(Value::Str(m)) => m.clone(),
                _ if counter.is_some() => "counter".into(),
                _ => "integrated".into(),
            };
            let fresh = Track { id: id.clone(), joules: 0.0, since: started_at, covered_ns: 0, gaps: 0, last: Some((at, *w, counter)) };
            let t = match self.tracks.iter_mut().position(|(k, _)| k == key) {
                Some(i) if self.tracks[i].1.id == id => &mut self.tracks[i].1,
                Some(i) => { self.tracks[i].1 = fresh; &mut self.tracks[i].1 }
                None => { self.tracks.push((key.clone(), fresh)); &mut self.tracks.last_mut().unwrap().1 }
            };
            match t.last {
                Some((t0, _, _)) if t0 == at => {} // this read started the track
                Some((t0, w0, c0)) if at > t0 && at - t0 <= gap_ns => {
                    let (joules, covered_ns) = match (c0, counter) {
                        (Some(c0), Some(c)) => (c.joules - c0.joules, match (c0.covered_s, c.covered_s) {
                            (Some(a), Some(b)) => ((b - a) * 1e9).round() as i64,
                            _ => at - t0,
                        }),
                        _ => ((w0 + w) / 2.0 * (at - t0) as f64 / 1e9, at - t0),
                    };
                    t.joules += joules.max(0.0);
                    t.covered_ns += covered_ns.max(0);
                }
                _ => t.gaps += 1,
            }
            t.last = Some((at, *w, counter));
            let mut e = Value::obj();
            e.set("joules", Value::Float(round_to(t.joules, 3)));
            e.set("method", method.as_str().into());
            e.set("since", Value::Float(t.since));
            e.set("covered_s", Value::Float(round_to(t.covered_ns as f64 / 1e9, 3)));
            e.set("gaps", t.gaps.into());
            match key.strip_prefix("power/") {
                Some(name) => table.set(name, e),
                None => gpu = Some(e),
            }
        }
        if let Value::Obj(items) = stats {
            let after = |name: &str| items.iter().position(|(k, _)| k == name).map(|i| i + 1);
            if let Some(at) = after("power_parent").or_else(|| after("power")) { // stats without power: none
                items.insert(at, ("energy".into(), table));
            }
        }
        if let (Some(e), Some(g @ Value::Obj(_))) = (gpu, stats.get_mut("gpu")) {
            g.set("energy", e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    const S: i64 = 1_000_000_000;

    fn meta(id: &str) -> Value {
        parse(&format!(r#"{{"/power/VDD_IN": {{"id": "{}", "read": {{"started_offset_ms": 4.0, "completed_offset_ms": 6.0}}}}}}"#, id)).unwrap()
    }

    fn step(e: &mut Energy, watts: &str, id: &str, at_s: i64) -> Value {
        let mut stats = parse(&format!(r#"{{"power": {{{}}}, "power_scope": {{}}, "power_parent": {{}}, "fans": []}}"#, watts)).unwrap();
        e.add(&mut stats, &meta(id), &Value::obj(), at_s * S, 1_700_000_000.0 + at_s as f64, 5 * S);
        stats
    }

    fn total(stats: &Value) -> String { stats.get("energy").unwrap().to_string(false) }

    #[test]
    fn trapezoids_between_reads() {
        let mut e = Energy::default();
        let first = step(&mut e, r#""VDD_IN": 4.0"#, "src1:a", 10);
        assert_eq!(total(&first), r#"{"VDD_IN":{"joules":0.0,"method":"integrated","since":1700000010.0,"covered_s":0.0,"gaps":0}}"#);
        // energy right after power_parent, before the rest
        let Value::Obj(items) = &first else { panic!() };
        assert_eq!(items.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["power", "power_scope", "power_parent", "energy", "fans"]);
        step(&mut e, r#""VDD_IN": 6.0"#, "src1:a", 11); // (4 + 6) / 2 × 1 s
        let s = step(&mut e, r#""VDD_IN": 6.0"#, "src1:a", 13); // + 6 × 2 s
        assert_eq!(total(&s), r#"{"VDD_IN":{"joules":17.0,"method":"integrated","since":1700000010.0,"covered_s":3.0,"gaps":0}}"#);
    }

    #[test]
    fn a_gap_is_not_bridged() {
        let mut e = Energy::default();
        step(&mut e, r#""VDD_IN": 5.0"#, "src1:a", 10);
        step(&mut e, r#""VDD_IN": 5.0"#, "src1:a", 11); // 5 J
        e.break_all(); // a failed collection: the next read starts a new segment
        let s = step(&mut e, r#""VDD_IN": 9.0"#, "src1:a", 13);
        assert_eq!(total(&s), r#"{"VDD_IN":{"joules":5.0,"method":"integrated","since":1700000010.0,"covered_s":1.0,"gaps":1}}"#);
        step(&mut e, "", "src1:a", 14); // the rail missing from one snapshot
        let s = step(&mut e, r#""VDD_IN": 9.0"#, "src1:a", 15);
        assert_eq!(total(&s), r#"{"VDD_IN":{"joules":5.0,"method":"integrated","since":1700000010.0,"covered_s":1.0,"gaps":2}}"#);
        let s = step(&mut e, r#""VDD_IN": 9.0"#, "src1:a", 21); // 6 s apart, beyond max(3 × interval, 5 s)
        assert_eq!(total(&s), r#"{"VDD_IN":{"joules":5.0,"method":"integrated","since":1700000010.0,"covered_s":1.0,"gaps":3}}"#);
        let s = step(&mut e, r#""VDD_IN": 9.0"#, "src1:a", 22);
        assert_eq!(total(&s), r#"{"VDD_IN":{"joules":14.0,"method":"integrated","since":1700000010.0,"covered_s":2.0,"gaps":3}}"#);
    }

    #[test]
    fn another_source_starts_again_and_the_gpu_has_its_own() {
        let mut e = Energy::default();
        step(&mut e, r#""VDD_IN": 5.0"#, "src1:a", 10);
        step(&mut e, r#""VDD_IN": 5.0"#, "src1:a", 11);
        let s = step(&mut e, r#""VDD_IN": 5.0"#, "src1:b", 12); // the same name, another sensor
        assert_eq!(total(&s), r#"{"VDD_IN":{"joules":0.0,"method":"integrated","since":1700000012.0,"covered_s":0.0,"gaps":0}}"#);
        let mut stats = parse(r#"{"gpu": {"usage": 1.0, "power": 20.0}, "power": {}}"#).unwrap();
        e.add(&mut stats, &Value::obj(), &Value::obj(), 20 * S, 1.0, 5 * S); // no sensor_meta: the collection start is the read time
        let mut stats2 = parse(r#"{"gpu": {"usage": 1.0, "power": 30.0}, "power": {}}"#).unwrap();
        e.add(&mut stats2, &Value::obj(), &Value::obj(), 22 * S, 3.0, 5 * S);
        assert_eq!(stats2.get("gpu").unwrap().get("energy").unwrap().to_string(false),
                   r#"{"joules":50.0,"method":"integrated","since":1.0,"covered_s":2.0,"gaps":0}"#);
        assert_eq!(total(&stats2), "{}");
        let mut none = parse(r#"{"gpu": {"usage": 1.0, "power": null}, "power": {}}"#).unwrap();
        e.add(&mut none, &Value::obj(), &Value::obj(), 23 * S, 4.0, 5 * S); // no reading: no energy key in the gpu entry
        assert!(none.get("gpu").unwrap().get("energy").is_none());
    }

    #[test]
    fn a_counter_gives_its_difference_not_trapezoids() {
        let mut e = Energy::default();
        let step = |e: &mut Energy, watts: f64, joules: f64, at_s: i64| {
            let mut stats = parse(&format!(r#"{{"power": {{"VDD_IN": {}}}, "power_scope": {{}}, "power_parent": {{}}}}"#, watts)).unwrap();
            let counters = parse(&format!(r#"{{"VDD_IN": {}}}"#, joules)).unwrap();
            e.add(&mut stats, &meta("src1:a"), &counters, at_s * S, at_s as f64, 5 * S);
            stats
        };
        step(&mut e, 4.0, 100.0, 10);
        step(&mut e, 6.0, 107.5, 11); // the counter's 7.5 J, not the trapezoid's 5 J
        let s = step(&mut e, 6.0, 110.0, 12);
        assert_eq!(total(&s), r#"{"VDD_IN":{"joules":10.0,"method":"counter","since":10.0,"covered_s":2.0,"gaps":0}}"#);
        e.break_all();
        step(&mut e, 6.0, 150.0, 14); // after a gap: a new segment from this read
        let s = step(&mut e, 6.0, 151.0, 15);
        assert_eq!(total(&s), r#"{"VDD_IN":{"joules":11.0,"method":"counter","since":10.0,"covered_s":3.0,"gaps":1}}"#);
    }

    #[test]
    fn a_collector_integrated_total_keeps_its_method_and_covered_time() {
        // a battery read every 3 s, collections every second: joules and covered_s move together, at the reads
        let mut e = Energy::default();
        for (at_s, joules, covered, want) in [(10, 0.0, 0.0, (0.0, 0.0)), (11, 0.0, 0.0, (0.0, 0.0)), (12, 0.0, 0.0, (0.0, 0.0)),
                                              (13, 30.0, 3.0, (30.0, 3.0)), (14, 30.0, 3.0, (30.0, 3.0))] {
            let mut stats = parse(r#"{"power": {"battery BAT0": 10.0}, "power_scope": {}, "power_parent": {}}"#).unwrap();
            let counters = parse(&format!(r#"{{"battery BAT0": {{"joules": {}, "method": "integrated", "covered_s": {}}}}}"#, joules, covered)).unwrap();
            e.add(&mut stats, &Value::obj(), &counters, at_s * S, at_s as f64, 5 * S);
            assert_eq!(total(&stats), format!(r#"{{"battery BAT0":{{"joules":{:?},"method":"integrated","since":10.0,"covered_s":{:?},"gaps":0}}}}"#, want.0, want.1));
        }
    }
}
