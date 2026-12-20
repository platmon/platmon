//! A battery's draw as a power reading (docs/reference/battery.md, Battery power): the battery observation's
//! latest reading, copied into each core collection while the battery discharges, and its energy integrated
//! between the observation's own reads (never in the 1 s cycle: an ACPI read is a firmware call). Also the
//! observation's `power_changed_at`.
use crate::collect::{Collected, Reader};
use crate::json::{round_to, Value};
use crate::metadata::{self, pointer, source};
use crate::slow::Observation;

fn batteries(data: &Value) -> &[Value] {
    match data.get("batteries") {
        Some(Value::Arr(b)) => b,
        _ => &[],
    }
}

fn int(v: &Value, k: &str) -> Option<i64> {
    match v.get(k) {
        Some(Value::Int(i)) => Some(*i),
        _ => None,
    }
}

/// The value whose changes are tracked: power_uw, else current_ua.
fn power_value(b: &Value) -> Option<i64> {
    int(b, "power_uw").or_else(|| int(b, "current_ua"))
}

/// The battery reader, with each battery's `power_changed_at`: the wall time (Unix s) of the reading in which
/// its power value (`power_uw`, else `current_ua`) differed from the reading before; null until a change is
/// seen, or without a value. Two equal readings may be a held value or a real repeat: this says which reading
/// last changed, not whether a value is fresh.
pub fn reader(mut read: Reader) -> Reader {
    let mut last: Vec<(String, Option<i64>, Option<f64>)> = Vec::new(); // name, value, changed_at
    Box::new(move |g| {
        let mut data = read(g)?;
        mark(&mut data, &mut last, metadata::wall());
        Ok(data)
    })
}

fn mark(data: &mut Value, last: &mut Vec<(String, Option<i64>, Option<f64>)>, now: f64) {
    let Some(Value::Arr(items)) = data.get_mut("batteries") else { return };
    let mut seen = Vec::new();
    for b in items.iter_mut() {
        let Some(Value::Str(name)) = b.get("name").cloned() else { continue };
        let value = power_value(b);
        let changed = match last.iter().find(|(n, _, _)| *n == name) {
            Some((_, before, at)) if value.is_some() => if *before != value && before.is_some() { Some(now) } else { *at },
            _ => None,
        };
        b.set("power_changed_at", changed.map_or(Value::Null, Value::Float));
        seen.push((name, value, changed));
    }
    *last = seen;
}

/// The watts a battery supplies now, from an observation's entry: only while it is present and
/// `Discharging`; |power_uw|, else |current_ua| × voltage_uv (the drivers' signs differ).
fn watts(b: &Value) -> Option<f64> {
    if b.get("status") != Some(&Value::from("Discharging")) || b.get("present") == Some(&Value::Bool(false)) {
        return None;
    }
    match (int(b, "power_uw"), int(b, "current_ua"), int(b, "voltage_uv")) {
        (Some(p), _, _) => Some(p.unsigned_abs() as f64 / 1e6),
        (None, Some(a), Some(v)) => Some(a.unsigned_abs() as f64 * v as f64 / 1e12),
        _ => None,
    }
}

struct Track {
    key: String,
    observation: i64,
    /// (middle of the observation's read on the elapsed clock, watts); None: the next read starts a segment
    last: Option<(i64, f64)>,
    joules: f64,
    /// the seconds the joules cover: they move together, at the battery's reads
    covered_s: f64,
}

/// Each core collection's battery readings from the battery group's latest observation.
pub struct BatteryPower {
    /// the battery group's stale threshold: an older observation is not copied, and two reads further
    /// apart are not integrated across
    stale_ns: i64,
    tracks: Vec<Track>,
}

impl BatteryPower {
    pub fn new(stale_ns: i64) -> BatteryPower {
        BatteryPower { stale_ns, tracks: Vec::new() }
    }

    /// Adds to col each discharging battery of obs (the battery group's latest observation, now on the
    /// elapsed clock): its watts to `power` as `battery NAME`, its scope (`input`, unless the device already
    /// has an input reading: null, so the two are not added up), a record without a read of this collection
    /// (`held`), and its running joules for the energy totals.
    pub fn add(&mut self, col: &mut Collected, obs: Option<&Observation>, now: i64) {
        let fresh = obs.filter(|o| now - o.started <= self.stale_ns);
        let mut current: Vec<(String, f64)> = Vec::new(); // key, watts
        if let Some(o) = fresh {
            let at = o.started + (o.completed - o.started) / 2;
            for b in batteries(&o.data) {
                let (Some(Value::Str(name)), Some(w)) = (b.get("name"), watts(b)) else { continue };
                let key = format!("battery {}", name);
                let i = match self.tracks.iter().position(|t| t.key == key) {
                    Some(i) => i,
                    None => {
                        self.tracks.push(Track { key: key.clone(), observation: 0, last: None, joules: 0.0, covered_s: 0.0 });
                        self.tracks.len() - 1
                    }
                };
                let t = &mut self.tracks[i];
                if t.observation != o.id { // a new read of the battery: the segment since the last one
                    if let Some((t0, w0)) = t.last.filter(|(t0, _)| at > *t0 && at - *t0 <= self.stale_ns) {
                        t.joules += (w0 + w) / 2.0 * (at - t0) as f64 / 1e9;
                        t.covered_s += (at - t0) as f64 / 1e9;
                    }
                    t.last = Some((at, w));
                    t.observation = o.id;
                }
                current.push((key, w));
            }
        }
        for t in &mut self.tracks {
            if !current.iter().any(|(k, _)| *k == t.key) {
                t.last = None; // not discharging, gone, or no fresh observation: no energy across it
            }
        }
        if current.is_empty() {
            return;
        }
        let has_input = matches!(col.stats.get("power_scope"), Some(Value::Obj(s)) if s.iter().any(|(_, v)| *v == Value::from("input")));
        for (key, w) in current {
            if col.stats.get("power").map_or(true, |p| p.contains(&key)) {
                continue; // no power table, or the name is taken
            }
            if let Some(p @ Value::Obj(_)) = col.stats.get_mut("power") {
                p.set(&key, Value::Float(round_to(w, 2)));
            }
            if let Some(s @ Value::Obj(_)) = col.stats.get_mut("power_scope") {
                s.set(&key, if has_input { Value::Null } else { "input".into() });
            }
            let name = key.trim_start_matches("battery ");
            let mut record = source("power_supply", "watt", "device_channel", vec![("supply", name.into())]);
            record.set("span", Value::Null);
            record.set("held", Value::Bool(true));
            col.sensors.push((pointer(&["power", &key]), record));
            let (joules, covered_s) = self.tracks.iter().find(|t| t.key == key).map_or((0.0, 0.0), |t| (t.joules, t.covered_s));
            let mut c = Value::obj();
            c.set("joules", Value::Float(joules));
            c.set("method", "integrated".into());
            c.set("covered_s", Value::Float(covered_s));
            if !matches!(col.counters, Value::Obj(_)) {
                col.counters = Value::obj();
            }
            col.counters.set(&key, c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    const S: i64 = 1_000_000_000;

    fn obs(id: i64, at_s: i64, batteries: &str) -> Observation {
        Observation { id, started: at_s * S, completed: at_s * S, started_at: at_s as f64, completed_at: at_s as f64,
                      collector: Value::obj(), data: parse(&format!(r#"{{"batteries": [{}], "external": []}}"#, batteries)).unwrap() }
    }

    fn bat(status: &str, power_uw: i64) -> String {
        format!(r#"{{"name": "BAT0", "present": true, "status": "{}", "power_uw": {}, "current_ua": null, "voltage_uv": 12000000}}"#, status, power_uw)
    }

    fn col(scope: &str) -> Collected {
        Collected { stats: parse(&format!(r#"{{"power": {{}}, "power_scope": {{{}}}, "power_parent": {{}}}}"#, scope)).unwrap(),
                    sensors: Vec::new(), required: Vec::new(), passive: [None; 3], counters: Value::obj() }
    }

    fn step(bp: &mut BatteryPower, o: Option<&Observation>, now_s: i64) -> Collected {
        let mut c = col("");
        bp.add(&mut c, o, now_s * S);
        c
    }

    #[test]
    fn discharging_watts_are_copied_and_integrated_between_reads() {
        let mut bp = BatteryPower::new(30 * S);
        let o1 = obs(1, 100, &bat("Discharging", -10_000_000));
        let c = step(&mut bp, Some(&o1), 100);
        assert_eq!(c.stats.to_string(false), r#"{"power":{"battery BAT0":10.0},"power_scope":{"battery BAT0":"input"},"power_parent":{}}"#);
        assert_eq!(c.counters.to_string(false), r#"{"battery BAT0":{"joules":0.0,"method":"integrated","covered_s":0.0}}"#);
        let (ptr, rec) = &c.sensors[0];
        assert_eq!((ptr.as_str(), rec.get("held"), rec.get("span")), ("/power/battery BAT0", Some(&Value::Bool(true)), Some(&Value::Null)));
        // the same observation in the next collections: copied, nothing added
        assert_eq!(step(&mut bp, Some(&o1), 105).counters.to_string(false), r#"{"battery BAT0":{"joules":0.0,"method":"integrated","covered_s":0.0}}"#);
        let o2 = obs(2, 110, &bat("Discharging", 14_000_000)); // positive while discharging on another driver
        let c = step(&mut bp, Some(&o2), 110);
        assert_eq!(c.counters.to_string(false), r#"{"battery BAT0":{"joules":120.0,"method":"integrated","covered_s":10.0}}"#); // (10 + 14) / 2 x 10 s
        assert_eq!(c.stats.get("power").unwrap().to_string(false), r#"{"battery BAT0":14.0}"#);
    }

    #[test]
    fn charging_stale_or_gone_is_left_out_and_ends_the_segment() {
        let mut bp = BatteryPower::new(30 * S);
        step(&mut bp, Some(&obs(1, 100, &bat("Discharging", -10_000_000))), 100);
        let charging = step(&mut bp, Some(&obs(2, 110, &bat("Charging", 20_000_000))), 110);
        assert_eq!(charging.stats.to_string(false), r#"{"power":{},"power_scope":{},"power_parent":{}}"#);
        assert!(charging.sensors.is_empty() && charging.counters.to_string(false) == "{}");
        let c = step(&mut bp, Some(&obs(3, 120, &bat("Discharging", -10_000_000))), 120);
        assert_eq!(c.counters.to_string(false), r#"{"battery BAT0":{"joules":0.0,"method":"integrated","covered_s":0.0}}"#); // not across the charge
        let o = obs(4, 130, &bat("Discharging", -10_000_000));
        assert_eq!(step(&mut bp, Some(&o), 130).counters.to_string(false), r#"{"battery BAT0":{"joules":100.0,"method":"integrated","covered_s":10.0}}"#);
        assert!(step(&mut bp, Some(&o), 161).stats.get("power").unwrap().to_string(false) == "{}"); // stale
        assert!(step(&mut bp, None, 162).sensors.is_empty()); // the group is off
        let empty = obs(5, 163, r#"{"name": "BAT0", "present": false, "status": "Discharging", "power_uw": 1}"#);
        assert!(step(&mut bp, Some(&empty), 163).sensors.is_empty());
    }

    #[test]
    fn current_times_voltage_without_power_and_no_scope_beside_another_input() {
        let mut bp = BatteryPower::new(30 * S);
        let o = obs(1, 100, r#"{"name": "BAT1", "present": true, "status": "Discharging", "power_uw": null, "current_ua": -1500000, "voltage_uv": 12000000}"#);
        let mut c = col(r#""RAPL psys": "input""#);
        bp.add(&mut c, Some(&o), 100 * S);
        assert_eq!(c.stats.get("power").unwrap().to_string(false), r#"{"battery BAT1":18.0}"#);
        assert_eq!(c.stats.get("power_scope").unwrap().to_string(false), r#"{"RAPL psys":"input","battery BAT1":null}"#);
    }

    #[test]
    fn power_changed_at_is_the_reading_that_changed() {
        let mut last = Vec::new();
        let mut at = |p: &str, now: f64| {
            let mut d = parse(&format!(r#"{{"batteries": [{{"name": "BAT0", "power_uw": {}, "current_ua": null}}]}}"#, p)).unwrap();
            mark(&mut d, &mut last, now);
            let Some(Value::Arr(b)) = d.get("batteries") else { panic!() };
            b[0].get("power_changed_at").unwrap().clone()
        };
        assert_eq!(at("-5000000", 10.0), Value::Null); // the first reading: unknown
        assert_eq!(at("-5000000", 20.0), Value::Null); // held, still unknown
        assert_eq!(at("-6000000", 30.0), Value::Float(30.0));
        assert_eq!(at("-6000000", 40.0), Value::Float(30.0)); // a held value keeps the time it changed
        assert_eq!(at("null", 50.0), Value::Null);
    }
}
