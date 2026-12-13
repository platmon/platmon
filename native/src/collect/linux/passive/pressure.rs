//! The Pressure group: /proc/pressure's stall averages and totals for cpu, memory and io
//! (docs/reference/pressure.md).
use super::strerror;
use crate::collect::linux::sysfs::{self, ReadError};
use crate::json::Value;
use crate::metadata::{clock, Group, Span};
use crate::pystr::py_strip;

const PRESSURE: &str = "/proc/pressure";
const RESOURCES: [&str; 3] = ["cpu", "memory", "io"];

/// \d+\.\d+ (the file is ASCII, so ASCII digits)
fn decimal(s: &str) -> Option<f64> {
    let (a, b) = s.split_once('.')?;
    let digits = |x: &str| !x.is_empty() && x.bytes().all(|c| c.is_ascii_digit());
    if digits(a) && digits(b) { s.parse().ok() } else { None }
}

/// pressure.parse: [("some", avg10, avg60, avg300, total), ("full", ...)]; None if a line is not the known
/// format, a kind repeats or "some" is missing. A total beyond u128 is not taken (Python's int would be).
fn parse_pressure(text: &str) -> Option<Vec<(&str, [f64; 3], u128)>> {
    let mut out: Vec<(&str, [f64; 3], u128)> = vec![];
    for line in text.split('\n') {
        let line = py_strip(line);
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split(' ').collect();
        let [kind, a10, a60, a300, total] = parts[..] else { return None };
        if !(kind == "some" || kind == "full") || out.iter().any(|(k, ..)| *k == kind) {
            return None;
        }
        let avg = |s: &str, key: &str| s.strip_prefix(key).and_then(decimal);
        let total = total.strip_prefix("total=").filter(|t| !t.is_empty() && t.bytes().all(|c| c.is_ascii_digit()))?;
        out.push((kind, [avg(a10, "avg10=")?, avg(a60, "avg60=")?, avg(a300, "avg300=")?], total.parse().ok()?));
    }
    if out.iter().any(|(k, ..)| *k == "some") { Some(out) } else { None }
}

/// pressure.Pressure: nothing kept between collections.
pub fn pressure(group: &mut Group) -> (Value, Span) {
    let mut resources = Value::obj();
    let output = |resources: Value| {
        let mut scope = Value::obj();
        scope.set("kind", "host".into());
        let mut out = Value::obj();
        out.set("scope", scope);
        out.set("provider", "proc_pressure".into());
        out.set("resources", resources);
        out.set("read", Value::Null);
        out
    };
    if !sysfs::is_dir(PRESSURE) {
        group.note("pressure", "not_exposed", None);
        return (output(resources), None);
    }
    let (start, mut end) = (clock(), None);
    for name in RESOURCES {
        let path = format!("{}/{}", PRESSURE, name);
        let text = match sysfs::read_ascii(&path) {
            Ok(t) => t,
            Err(ReadError::Os(e)) if e.raw_os_error() == Some(libc::ENOENT) => {
                group.note(name, "not_exposed", None);
                continue;
            }
            Err(ReadError::Os(e)) => {
                group.note(name, sysfs::reason_of(&e), Some(format!("{}: {}", path, strerror(&e))));
                continue;
            }
            Err(ReadError::Utf8) => {
                group.note(name, "invalid_data", Some(path));
                continue;
            }
        };
        end = Some(clock());
        let Some(kinds) = parse_pressure(&text) else {
            group.note(name, "invalid_data", Some(path));
            continue;
        };
        let kind = |k: &str| kinds.iter().find(|(x, ..)| *x == k).map(|(_, a, t)| {
            let mut v = Value::obj();
            v.set("avg10", a[0].into());
            v.set("avg60", a[1].into());
            v.set("avg300", a[2].into());
            v.set("total_us", (*t).into());
            v
        });
        let mut v = Value::obj();
        v.set("some", kind("some").into());
        // "CPU full is undefined at the system level" (psi.rst): reported as 0, not a value
        v.set("full", if name == "cpu" { Value::Null } else { kind("full").into() });
        resources.set(name, group.got(v));
    }
    let span = if matches!(&resources, Value::Obj(r) if !r.is_empty()) { end.map(|e| (start, e)) } else { None };
    (output(resources), span)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tests::{T0};
    use crate::collect::linux::sysfs::fake::Root;

    // tests/collector/test_pressure.py, ported (docs/development/python-test-port.md).
    const SOME: &str = "some avg10=1.25 avg60=0.50 avg300=0.10 total=123456";
    const FULL: &str = "full avg10=0.00 avg60=0.00 avg300=0.00 total=0";

    fn write_pressure(root: &Root, files: &[(&str, &str)]) {
        root.mkdir(PRESSURE);
        for (name, text) in files {
            root.put(&format!("{}/{}", PRESSURE, name), text);
        }
    }

    fn read_pressure(root: &Root) -> (Value, Span, Value) {
        root.at(T0);
        let mut g = Group::new("pressure", false);
        let (out, span) = pressure(&mut g);
        (out, span, g.status())
    }

    fn resource_names(out: &Value) -> Vec<String> {
        match out.get("resources") { Some(Value::Obj(r)) => r.iter().map(|(k, _)| k.clone()).collect(), _ => vec![] }
    }

    #[test]
    fn parse_some_and_full() {
        let text = format!("{}\n{}\n", SOME, FULL);
        let both = parse_pressure(&text).unwrap();
        assert_eq!(both, [("some", [1.25, 0.5, 0.1], 123456), ("full", [0.0, 0.0, 0.0], 0)]);
        assert_eq!(parse_pressure(SOME).unwrap(), [("some", [1.25, 0.5, 0.1], 123456)]); // before full existed
    }

    #[test]
    fn parse_refuses_other_formats() {
        for text in ["".to_string(), FULL.into(), format!("{}\n{}", SOME, SOME), "some avg10=1 avg60=0.00 avg300=0.00 total=1".into(),
                     "some avg10=-1.00 avg60=0.00 avg300=0.00 total=1".into(), "some avg10=1.00 total=1".into(),
                     format!("{} extra=1", SOME), "partial avg10=0.00 avg60=0.00 avg300=0.00 total=0".into()] {
            assert!(parse_pressure(&text).is_none(), "{:?}", text);
        }
    }

    #[test]
    fn all_three_with_cpu_full_left_out() {
        let root = Root::new(T0);
        let both = format!("{}\n{}\n", SOME, FULL);
        write_pressure(&root, &[("cpu", &both), ("memory", &both), ("io", &both)]);
        let (out, span, status) = read_pressure(&root);
        let some = r#"{"avg10":1.25,"avg60":0.5,"avg300":0.1,"total_us":123456}"#;
        let full = r#"{"avg10":0.0,"avg60":0.0,"avg300":0.0,"total_us":0}"#;
        assert_eq!(out.to_string(false), format!(
            r#"{{"scope":{{"kind":"host"}},"provider":"proc_pressure","resources":{{"cpu":{{"some":{s},"full":null}},"memory":{{"some":{s},"full":{f}}},"io":{{"some":{s},"full":{f}}}}},"read":null}}"#,
            s = some, f = full)); // cpu's full is undefined at the system level, not a measured 0
        assert!(span.is_some());
        assert_eq!(status.get("state").unwrap().to_string(false), r#""ok""#);
    }

    #[test]
    fn no_pressure_directory_opens_nothing() {
        let root = Root::new(T0);
        let (out, span, status) = read_pressure(&root);
        assert!(resource_names(&out).is_empty() && span.is_none());
        assert_eq!(status.to_string(false), r#"{"state":"unavailable","reason":"not_exposed","issues":[],"issues_truncated":0}"#);
    }

    #[test]
    fn one_unreadable_file_keeps_the_others() {
        for (case, state, reason) in [("missing", "ok", None), ("unreadable", "partial", Some("permission_denied")),
                                      ("garbage", "partial", Some("invalid_data"))] {
            if case == "unreadable" && unsafe { libc::geteuid() } == 0 {
                continue; // root reads a file of mode 000
            }
            let root = Root::new(T0);
            write_pressure(&root, &[("cpu", SOME), ("io", SOME)]);
            match case {
                "unreadable" => { root.put("/proc/pressure/memory", SOME); root.chmod("/proc/pressure/memory", 0) }
                "garbage" => root.put("/proc/pressure/memory", "garbage"),
                _ => {}
            }
            let (out, _, status) = read_pressure(&root);
            assert_eq!(resource_names(&out), ["cpu", "io"], "{}", case);
            assert_eq!(status.get("state").unwrap().to_string(false), format!("{:?}", state), "{}", case);
            if let Some(reason) = reason {
                assert!(status.get("issues").unwrap().to_string(false).contains(&format!(r#""reason":"{}""#, reason)), "{}", case);
            }
        }
    }

    #[test]
    fn all_unreadable_is_an_error_without_a_read() {
        let root = Root::new(T0);
        write_pressure(&root, &[("cpu", "x"), ("memory", "x"), ("io", "x")]);
        let (out, span, status) = read_pressure(&root);
        assert!(resource_names(&out).is_empty() && span.is_none());
        assert_eq!(status.get("state").unwrap().to_string(false), r#""error""#);
    }

    #[test]
    fn the_read_spans_the_three_files() {
        let root = Root::new(T0);
        write_pressure(&root, &[("cpu", SOME), ("memory", SOME), ("io", SOME)]);
        let (_, span, _) = read_pressure(&root);
        assert_eq!(span, Some((T0, T0 + 3 * crate::metadata::FAKE_TICK))); // before the first read to after the last
    }

    #[test]
    fn disabled_reads_nothing() {
        let root = Root::new(T0);
        root.required();
        write_pressure(&root, &[("cpu", SOME), ("memory", SOME), ("io", SOME)]);
        let stats = crate::collect::linux::Collector::new(5.0, [false, false, false]).collect().ok().unwrap().stats;
        assert!(stats.get("pressure").is_none() && stats.get("collectors").unwrap().get("pressure").is_none());
        root.at(T0);
        let stats = crate::collect::linux::Collector::new(5.0, [false, false, true]).collect().ok().unwrap().stats;
        assert_eq!(stats.get("collectors").unwrap().get("pressure").unwrap().get("state").unwrap().to_string(false), r#""ok""#);
    }

    #[test]
    fn real_host_pressure() {
        let mut g = Group::new("pressure", false);
        let (out, span) = pressure(&mut g);
        let Some(Value::Obj(resources)) = out.get("resources") else { panic!("no resources") };
        if !std::path::Path::new(PRESSURE).is_dir() {
            assert!(resources.is_empty());
            return; // no /proc/pressure on this host (PSI not built in or disabled)
        }
        assert!(span.is_some() && resources.iter().all(|(k, _)| ["cpu", "memory", "io"].contains(&k.as_str())));
        for (_, r) in resources {
            let Some(Value::Float(avg)) = r.get("some").and_then(|s| s.get("avg10")) else { panic!("avg10") };
            assert!((0.0..=100.0).contains(avg));
        }
    }

    #[test]
    fn pressure_lines() {
        let ok = parse_pressure("some avg10=0.12 avg60=1.00 avg300=0.00 total=123\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=0\n");
        assert_eq!(ok.unwrap()[0], ("some", [0.12, 1.0, 0.0], 123));
        assert!(parse_pressure("some avg10=0.12  avg60=1.00 avg300=0.00 total=1").is_none());
        assert!(parse_pressure("full avg10=0.00 avg60=0.00 avg300=0.00 total=0").is_none());
        assert!(parse_pressure("some avg10=1 avg60=1.00 avg300=0.00 total=1").is_none());
    }
}
