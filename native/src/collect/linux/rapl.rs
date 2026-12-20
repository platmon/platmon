//! CPU energy from the powercap interface (RAPL, docs/reference/api.md, Power scope): the energy_uj counter
//! of each zone under /sys/class/powercap, turned into watts between two collections, and kept as a running
//! counter for the energy totals (method `counter`).
use crate::json::{round_to, Value};
use crate::metadata::{clock, source, Group, Slot};
use super::sysfs::{self, entries};

const CLASS: &str = "/sys/class/powercap";

/// One zone's reading of this collection.
pub struct Reading {
    pub key: String,
    pub watts: f64,
    /// the counter's joules since the service started reading it, wraps unrolled
    pub joules: f64,
    pub scope: Option<&'static str>,
    /// a core or uncore zone: its package's key
    pub parent: Option<String>,
}

struct Zone {
    dir: String,
    /// (elapsed ns, energy_uj) of the last read
    last: Option<(i64, u64)>,
    joules: f64,
}

pub struct Rapl {
    max_gap: i64,
    zones: Vec<Zone>,
}

/// A zone directory's name: intel-rapl:0 (a package or psys), intel-rapl:0:1 (one of its subzones), the same
/// with intel-rapl-mmio. None for anything else (the intel-rapl control type itself, other control types).
fn zone_of(name: &str) -> Option<(&str, Vec<&str>)> {
    let (kind, rest) = name.split_once(':')?;
    let ids: Vec<&str> = rest.split(':').collect();
    let numeric = ids.iter().all(|i| !i.is_empty() && i.bytes().all(|b| b.is_ascii_digit()));
    ((kind == "intel-rapl" || kind == "intel-rapl-mmio") && numeric && ids.len() <= 2).then_some((kind, ids))
}

/// What a zone covers, by its name: a package; psys, the platform domain, close to the board's input;
/// core and uncore inside the package; dram outside it and outside nothing platmon knows: null.
fn scope_of(name: &str, top: bool) -> Option<&'static str> {
    match name {
        n if top && n.starts_with("package-") => Some("package"),
        "psys" if top => Some("input"),
        "core" | "uncore" if !top => Some("component"),
        _ => None,
    }
}

/// energy_uj since the last read, through one wrap at max_energy_range_uj. None: it went back without a
/// range to explain it.
fn delta(before: u64, now: u64, range: Option<u64>) -> Option<u64> {
    if now >= before {
        Some(now - before)
    } else {
        range.filter(|r| *r >= before).map(|r| r - before + now)
    }
}

impl Rapl {
    /// max_gap: nanoseconds; two reads further apart give no watts (as the energy totals' gaps).
    pub fn new(max_gap: i64) -> Rapl {
        Rapl { max_gap, zones: Vec::new() }
    }

    /// The zones' readings. A zone shows from its second read; an unreadable counter is noted (with
    /// permission_denied where it is root-only) and left out, never 0.
    pub fn sample(&mut self, g: &mut Group) -> Vec<Reading> {
        let names: Vec<String> = entries(CLASS, &mut [g], false);
        // (dir, kind, ids, zone name)
        let mut found: Vec<(String, &str, Vec<String>, String)> = Vec::new();
        for n in &names {
            let Some((kind, ids)) = zone_of(n) else { continue };
            let dir = format!("{}/{}", CLASS, n);
            let Some(name) = g.read_str(&format!("{}/name", dir), &format!("{}.name", n), Some(&dir)) else { continue };
            found.push((dir, kind, ids.iter().map(|s| s.to_string()).collect(), name));
        }
        // the same package through MSR and MMIO (some Intel laptops list both): the MSR one is kept
        let top_name = |kind: &str, ids: &[String]| found.iter()
            .find(|(_, k, i, _)| *k == kind && i.len() == 1 && i[0] == ids[0]).map(|(_, _, _, n)| n.clone());
        let msr_tops: Vec<String> = found.iter().filter(|(_, k, i, _)| *k == "intel-rapl" && i.len() == 1).map(|(_, _, _, n)| n.clone()).collect();
        let kept: Vec<(String, String, Option<String>)> = found.iter().filter_map(|(dir, kind, ids, name)| {
            let top = top_name(kind, ids)?; // a subzone whose package was not read: left out with it
            if *kind == "intel-rapl-mmio" && msr_tops.contains(&top) {
                return None;
            }
            Some(if ids.len() == 1 {
                (dir.clone(), name.clone(), None)
            } else {
                (dir.clone(), name.clone(), Some(top))
            })
        }).collect();
        self.zones.retain(|z| kept.iter().any(|(d, _, _)| *d == z.dir));
        let mut out = Vec::new();
        for (dir, name, top) in kept {
            let key = match &top {
                None => format!("RAPL {}", name),
                Some(t) => format!("RAPL {} {}", t, name),
            };
            let target = dir.rsplit('/').next().unwrap_or(&dir).to_string();
            let path = format!("{}/energy_uj", dir);
            let uj = g.read_with(&path, &format!("{}.energy_uj", target), Some(&dir), false, |t| t.trim().parse::<u64>().ok());
            let span = g.span;
            let now = span.map_or_else(clock, |(a, b)| a + (b - a) / 2);
            let Some(uj) = uj else {
                if let Some(z) = self.zones.iter_mut().find(|z| z.dir == dir) {
                    z.last = None;
                }
                continue;
            };
            let range = sysfs::read(&format!("{}/max_energy_range_uj", dir)).ok().flatten().and_then(|t| t.trim().parse::<u64>().ok());
            let zone = match self.zones.iter().position(|z| z.dir == dir) {
                Some(i) => &mut self.zones[i],
                None => {
                    self.zones.push(Zone { dir: dir.clone(), last: None, joules: 0.0 });
                    self.zones.last_mut().unwrap()
                }
            };
            let max_gap = self.max_gap;
            let watts = zone.last.and_then(|(t0, c0)| {
                let elapsed = now - t0;
                let d = delta(c0, uj, range)?;
                (0 < elapsed && elapsed <= max_gap).then(|| {
                    zone.joules += d as f64 / 1e6;
                    d as f64 / 1e6 / (elapsed as f64 / 1e9)
                })
            });
            zone.last = Some((now, uj));
            if g.trace {
                let rel = sysfs::canonical(&path, "/sys");
                let basis = if rel.is_some() { "resolved_path" } else { "unresolved" };
                g.sensor(Slot::Key(key.clone()), Some(source("powercap", "watt", basis, vec![("path", rel.into())])), span);
            }
            let Some(w) = watts else {
                g.note(&target, "no_data", None); // the first read, or one after a gap: watts need two
                continue;
            };
            let scope = scope_of(&name, top.is_none());
            let parent = top.filter(|_| scope == Some("component")).map(|t| format!("RAPL {}", t));
            out.push(Reading { key, watts: g.got(round_to(w, 2)), joules: zone.joules, scope, parent });
        }
        out
    }
}

/// Adds the readings to stats' power, power_scope and power_parent (a key already in power, from hwmon,
/// keeps its own); counters: {key: joules} for the energy totals.
pub fn merge(stats: &mut Value, readings: Vec<Reading>, counters: &mut Value) {
    for r in readings {
        let taken = stats.get("power").map_or(true, |p| p.contains(&r.key));
        if taken {
            continue;
        }
        if let Some(p @ Value::Obj(_)) = stats.get_mut("power") {
            p.set(&r.key, Value::Float(r.watts));
        }
        if let Some(s @ Value::Obj(_)) = stats.get_mut("power_scope") {
            s.set(&r.key, r.scope.map_or(Value::Null, Value::from));
        }
        if let (Some(parent), Some(p @ Value::Obj(_))) = (r.parent, stats.get_mut("power_parent")) {
            p.set(&r.key, parent.into());
        }
        counters.set(&r.key, Value::Float(r.joules));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::sysfs::fake::Root;

    const S: i64 = 1_000_000_000;

    fn zone(root: &Root, dir: &str, name: &str, uj: u64) {
        root.put(&format!("{}/{}/name", CLASS, dir), format!("{}\n", name));
        root.put(&format!("{}/{}/energy_uj", CLASS, dir), format!("{}\n", uj));
        root.put(&format!("{}/{}/max_energy_range_uj", CLASS, dir), "1000000000\n");
    }

    fn uj(root: &Root, dir: &str, uj: u64) {
        root.put(&format!("{}/{}/energy_uj", CLASS, dir), format!("{}\n", uj));
    }

    fn run(r: &mut Rapl, root: &Root, at_s: i64) -> (Vec<Reading>, Group) {
        root.at(at_s * S);
        let mut g = Group::new("power", false);
        (r.sample(&mut g), g)
    }

    fn shown(readings: &[Reading]) -> Vec<(String, f64, f64, Option<&'static str>, Option<String>)> {
        readings.iter().map(|r| (r.key.clone(), r.watts, round_to(r.joules, 3), r.scope, r.parent.clone())).collect()
    }

    #[test]
    fn watts_and_joules_from_the_counter_with_scopes() {
        let root = Root::new(0);
        root.mkdir(&format!("{}/intel-rapl", CLASS)); // the control type: not a zone
        zone(&root, "intel-rapl:0", "package-0", 1_000_000);
        zone(&root, "intel-rapl:0:0", "core", 500_000);
        zone(&root, "intel-rapl:0:1", "dram", 0);
        zone(&root, "intel-rapl:1", "psys", 2_000_000);
        let mut r = Rapl::new(5 * S);
        let (first, g) = run(&mut r, &root, 10);
        assert!(first.is_empty()); // one read: no watts yet, never 0
        assert!(g.reasons.contains(&"no_data") && g.issues.is_empty());
        uj(&root, "intel-rapl:0", 16_000_000); // 15 J over 2 s
        uj(&root, "intel-rapl:0:0", 10_500_000);
        uj(&root, "intel-rapl:0:1", 2_000_000);
        uj(&root, "intel-rapl:1", 32_000_000);
        let (second, g) = run(&mut r, &root, 12);
        assert_eq!(shown(&second), vec![
            ("RAPL package-0".into(), 7.5, 15.0, Some("package"), None),
            ("RAPL package-0 core".into(), 5.0, 10.0, Some("component"), Some("RAPL package-0".into())),
            ("RAPL package-0 dram".into(), 1.0, 2.0, None, None),
            ("RAPL psys".into(), 15.0, 30.0, Some("input"), None),
        ]);
        assert_eq!(g.values, 4);
    }

    #[test]
    fn a_wrap_is_unrolled_with_the_range() {
        let root = Root::new(0);
        zone(&root, "intel-rapl:0", "package-0", 999_000_000);
        let mut r = Rapl::new(5 * S);
        run(&mut r, &root, 10);
        uj(&root, "intel-rapl:0", 3_000_000); // past 1000 J: 1 J to the range, 3 J after it
        let (second, _) = run(&mut r, &root, 11);
        assert_eq!(shown(&second), vec![("RAPL package-0".into(), 4.0, 4.0, Some("package"), None)]);
        uj(&root, "intel-rapl:0", 5_000_000);
        let (third, _) = run(&mut r, &root, 12);
        assert_eq!(round_to(third[0].joules, 3), 6.0); // the running counter goes on across the wrap
    }

    #[test]
    fn a_gap_gives_no_watts_and_adds_nothing() {
        let root = Root::new(0);
        zone(&root, "intel-rapl:0", "package-0", 0);
        let mut r = Rapl::new(5 * S);
        run(&mut r, &root, 10);
        uj(&root, "intel-rapl:0", 2_000_000);
        assert_eq!(run(&mut r, &root, 11).0[0].joules, 2.0);
        uj(&root, "intel-rapl:0", 100_000_000);
        assert!(run(&mut r, &root, 20).0.is_empty()); // 9 s apart: beyond the gap
        uj(&root, "intel-rapl:0", 103_000_000);
        let (after, _) = run(&mut r, &root, 21);
        assert_eq!((after[0].watts, after[0].joules), (3.0, 5.0));
    }

    #[test]
    fn the_mmio_copy_of_a_package_is_dropped() {
        let root = Root::new(0);
        zone(&root, "intel-rapl:0", "package-0", 0);
        zone(&root, "intel-rapl-mmio:0", "package-0", 0);
        let mut r = Rapl::new(5 * S);
        run(&mut r, &root, 10);
        uj(&root, "intel-rapl:0", 1_000_000);
        uj(&root, "intel-rapl-mmio:0", 1_000_000);
        let (second, _) = run(&mut r, &root, 11);
        assert_eq!(second.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["RAPL package-0"]);
        // MMIO alone (no MSR zones) is read
        root.remove(&format!("{}/intel-rapl:0", CLASS));
        run(&mut r, &root, 12);
        uj(&root, "intel-rapl-mmio:0", 3_000_000);
        assert_eq!(run(&mut r, &root, 13).0.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["RAPL package-0"]);
    }

    #[test]
    fn a_root_only_counter_is_permission_denied_and_left_out() {
        let root = Root::new(0);
        zone(&root, "intel-rapl:0", "package-0", 0);
        let path = format!("{}/intel-rapl:0/energy_uj", CLASS);
        super::super::sysfs::fake::answers(&path, vec![Err(libc::EACCES), Err(libc::EACCES)]); // root-only on recent kernels
        let mut r = Rapl::new(5 * S);
        for at in [10, 11] {
            let (readings, g) = run(&mut r, &root, at);
            assert!(readings.is_empty());
            assert!(g.details[0].starts_with("intel-rapl:0.energy_uj: permission_denied"), "{:?}", g.details);
            assert_eq!(g.status().to_string(false),
                       r#"{"state":"error","reason":"permission_denied","issues":[{"target":"intel-rapl:0.energy_uj","reason":"permission_denied"}],"issues_truncated":0}"#);
        }
        assert!(!super::super::sysfs::fake::answer_left(&path));
    }

    #[test]
    fn no_powercap_notes_nothing() {
        let root = Root::new(0);
        let mut r = Rapl::new(5 * S);
        let (readings, g) = run(&mut r, &root, 10);
        assert!(readings.is_empty() && g.reasons.is_empty());
    }

    #[test]
    fn merge_keeps_hwmon_keys_and_writes_scope_and_parent() {
        let mut stats = crate::json::parse(r#"{"power": {"RAPL psys": 1.0}, "power_scope": {"RAPL psys": null}, "power_parent": {}}"#).unwrap();
        let mut counters = Value::obj();
        let r = |k: &str, scope, parent: Option<&str>| Reading { key: k.into(), watts: 2.0, joules: 3.0, scope, parent: parent.map(String::from) };
        merge(&mut stats, vec![r("RAPL psys", Some("input"), None), r("RAPL package-0", Some("package"), None),
                               r("RAPL package-0 core", Some("component"), Some("RAPL package-0"))], &mut counters);
        assert_eq!(stats.to_string(false), concat!(r#"{"power":{"RAPL psys":1.0,"RAPL package-0":2.0,"RAPL package-0 core":2.0},"#,
            r#""power_scope":{"RAPL psys":null,"RAPL package-0":"package","RAPL package-0 core":"component"},"#,
            r#""power_parent":{"RAPL package-0 core":"RAPL package-0"}}"#));
        assert_eq!(counters.to_string(false), r#"{"RAPL package-0":3.0,"RAPL package-0 core":3.0}"#);
    }
}
