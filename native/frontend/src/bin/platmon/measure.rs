//! platmon measure: the energy a command's run used, from a platmon service's energy totals
//! (docs/reference/api.md, Energy). The service is not changed: the command reads /api/stats before and
//! after the run and prints the difference of each total, on stderr (stdout and stdin stay the command's).
//!
//!   platmon measure [host[:port]] [--idle SECONDS] -- command [args ...]
//!
//! The window is the server's: each total's covered_s between the snapshot read before the run and the
//! first snapshot whose collection started after it ended, so either end can add up to one collection's
//! worth around the run. A total whose since or gaps changed in between, or a service restarted in between,
//! is reported as no measurement, never bridged.
use super::{explain, fail};
use platmon_frontend::{json::Value, net, render, screen};
use std::time::{Duration, Instant};

const USAGE: &str = "usage: platmon measure [-h] [--idle SECONDS] [host] -- command [args ...]
";

const HELP: &str = "
The energy a command's run used, from a platmon service's energy totals (this
device by default). The command runs here, with this terminal; the service can
be another device's.

positional arguments:
  host                  host[:port], default localhost:9797
  command               the command to run and its arguments, after --

options:
  -h, --help            show this help message and exit
  --idle SECONDS        first measure SECONDS without the command, and print
                        each reading's joules above that idle power

Printed on stderr, per power reading: joules, average watts and the method
(integrated or counter); the input readings are added up, components never.
The exit code is the command's (128 + the signal when a signal ended it).
";

struct Args {
    host: String,
    idle: Option<f64>,
    command: Vec<String>,
}

fn usage_error(message: &str) -> ! {
    fail(2, &format!("{}platmon measure: error: {}", USAGE, message))
}

/// args: what follows "measure".
fn parse_args(args: &[String]) -> Args {
    let mut out = Args { host: "localhost".into(), idle: None, command: Vec::new() };
    let (mut host, mut i) = (None::<String>, 0);
    while i < args.len() {
        let a = &args[i];
        i += 1;
        match a.as_str() {
            "--" => {
                out.command = args[i..].to_vec();
                break;
            }
            "-h" | "--help" => {
                super::print(&format!("{}{}", USAGE, HELP).trim_end_matches('\n').to_string(), true);
                std::process::exit(0);
            }
            _ if a == "--idle" || a.starts_with("--idle=") => {
                let v = match a.split_once('=') {
                    Some((_, v)) => v.to_string(),
                    None if i < args.len() => { i += 1; args[i - 1].clone() }
                    None => usage_error("argument --idle: expected one argument"),
                };
                let s = super::py_float(&v).unwrap_or_else(|| usage_error(&format!("argument --idle: invalid float value: '{}'", v)));
                if !(s.is_finite() && s > 0.0) {
                    usage_error("--idle must be a number of seconds greater than 0");
                }
                out.idle = Some(s);
            }
            _ if a.starts_with('-') && a != "-" => usage_error(&format!("unrecognized arguments: {}", a)),
            _ if host.is_none() => host = Some(a.clone()),
            _ => usage_error(&format!("unrecognized arguments: {} (the command goes after --)", a)),
        }
    }
    if out.command.is_empty() {
        usage_error("no command: give it after --, as in platmon measure -- make");
    }
    if let Some(h) = host {
        out.host = h;
    }
    out
}

/// One energy total (API: Energy).
#[derive(Clone, PartialEq)]
struct Total {
    joules: f64,
    method: String,
    since: String,
    covered: f64,
    gaps: i64,
}

/// What measure reads of an /api/stats answer.
struct Snapshot {
    instance: String,
    /// when its collection started, on this command's clock (the answer's arrival less cycle_age_ms)
    started: Instant,
    interval: f64,
    /// (name, total, scope): energy's keys and the NVIDIA GPU's as "gpu"
    totals: Vec<(String, Total, Option<String>)>,
}

fn total(v: &Value) -> Option<Total> {
    let num = |k: &str| v.get(k).and_then(|x| render::num(x).ok());
    Some(Total {
        joules: num("joules")?,
        method: v.get("method").map(render::s).unwrap_or_default(),
        since: v.get("since").map(Value::to_py).unwrap_or_default(),
        covered: num("covered_s")?,
        gaps: num("gaps")? as i64,
    })
}

/// The snapshot of an answer that arrived at `got`. Err: why it cannot be measured with.
fn snapshot(s: &Value, got: Instant) -> Result<Snapshot, String> {
    let sample = s.get("sample").filter(|x| matches!(x, Value::Obj(_))).ok_or("its answer has no sample")?;
    let ms = |k: &str| sample.get(k).and_then(|x| render::num(x).ok()).filter(|x| x.is_finite() && *x >= 0.0);
    let age = ms("cycle_age_ms").ok_or("its answer has no sample.cycle_age_ms")?;
    let Some(Value::Obj(energy)) = s.get("energy") else {
        return Err("it reports no energy totals (a platmon release after 1.11.0 does)".into());
    };
    let scope = |k: &str| s.get("power_scope").and_then(|p| p.get(k)).filter(|x| !x.is_null()).map(render::s);
    let mut totals: Vec<(String, Total, Option<String>)> = energy.iter().filter_map(|(k, v)| Some((k.clone(), total(v)?, scope(k)))).collect();
    if let Some(t) = s.get("gpu").and_then(|g| g.get("energy")).and_then(total) {
        totals.push(("gpu".into(), t, None));
    }
    Ok(Snapshot {
        instance: sample.get("instance_id").map(render::s).unwrap_or_default(),
        started: got.checked_sub(Duration::from_secs_f64(age / 1000.0)).unwrap_or(got),
        interval: ms("interval_ms").map_or(1.0, |i| i / 1000.0).max(0.01),
        totals,
    })
}

/// The latest snapshot. Err: the message to fail with.
fn read(addr: &str) -> Result<Snapshot, String> {
    let s = net::get_json(addr, "/api/stats").map_err(|e| explain(addr, &e))?;
    snapshot(&s, Instant::now()).map_err(|why| format!("platmon measure: cannot measure with {}: {}", addr, why))
}

/// The first snapshot whose collection started at `t` or later.
fn after(addr: &str, t: Instant) -> Result<Snapshot, String> {
    let mut s = read(addr)?;
    let limit = Instant::now() + Duration::from_secs_f64((6.0 * s.interval).max(10.0));
    while s.started < t {
        if Instant::now() > limit {
            return Err(format!("platmon measure: {} published no collection after the run", addr));
        }
        std::thread::sleep(Duration::from_secs_f64((s.interval / 4.0).clamp(0.02, 0.25)));
        s = read(addr)?;
    }
    Ok(s)
}

/// One reading over a window: Ok((joules, seconds covered)), Err(why there is none).
fn delta(name: &str, a: &Snapshot, b: &Snapshot) -> Result<(f64, f64), &'static str> {
    let find = |s: &Snapshot| s.totals.iter().find(|(n, _, _)| n == name).map(|(_, t, _)| t.clone());
    let (Some(x), Some(y)) = (find(a), find(b)) else { return Err("not in both readings") };
    if x.since != y.since {
        return Err("its total started again (another sensor)");
    }
    if x.gaps != y.gaps {
        return Err("a gap in its readings");
    }
    if y.covered <= x.covered {
        return Err("no reading in the window");
    }
    Ok((y.joules - x.joules, y.covered - x.covered))
}

/// The lines measure prints for the window a..b (run_s: the command's own time).
fn report(addr: &str, run_s: f64, a: &Snapshot, b: &Snapshot, idle: Option<&Snapshot>, idle_end: Option<&Snapshot>) -> Vec<String> {
    let interval = screen::g(b.interval);
    let mut out = vec![format!("platmon measure: the run took {:.1} s; {} collects every {} s", run_s, addr, interval)];
    if a.instance != b.instance {
        out.push("no measurement: the service restarted during the run".into());
        return out;
    }
    if run_s < 2.0 * b.interval {
        out.push(format!("no measurement: the run was shorter than two collections ({} s)", screen::g(2.0 * b.interval)));
        return out;
    }
    let idle_w = |name: &str| -> Option<f64> {
        let (i0, i1) = (idle?, idle_end?);
        if i0.instance != a.instance { return None; }
        delta(name, i0, i1).ok().map(|(j, s)| j / s)
    };
    let width = a.totals.iter().map(|(n, _, _)| n.chars().count()).max().unwrap_or(0).max(6);
    let mut header = format!("{:<width$}  {:>12}  {:>9}  {:>8}", "reading", "joules", "window s", "avg W");
    if idle.is_some() {
        header.push_str(&format!("  {:>12}", "above idle J"));
    }
    header.push_str("  method      scope");
    out.push(header);
    let mut sum: Option<f64> = None;
    let (mut inputs, mut unmeasured) = (0, 0);
    for (name, t, scope) in &b.totals {
        let scope_text = scope.clone().unwrap_or_else(|| "-".into());
        match delta(name, a, b) {
            Ok((j, s)) => {
                let mut line = format!("{:<width$}  {:>12.3}  {:>9.1}  {:>8.2}", name, j, s, j / s);
                if idle.is_some() {
                    line.push_str(&match idle_w(name) {
                        Some(w) => format!("  {:>12.3}", ((j - w * s) * 1000.0).round() / 1000.0 + 0.0), // + 0.0: no "-0.000"
                        None => format!("  {:>12}", "-"),
                    });
                }
                out.push(format!("{}  {:<10}  {}", line, t.method, scope_text));
                if scope.as_deref() == Some("input") {
                    inputs += 1;
                    sum = Some(sum.unwrap_or(0.0) + j);
                }
            }
            Err(why) => {
                out.push(format!("{:<width$}  no measurement: {}", name, why));
                if scope.as_deref() == Some("input") {
                    unmeasured += 1;
                }
            }
        }
    }
    match sum {
        // a sum without one of the inputs would read as the device's total, which it is not
        Some(_) if unmeasured > 0 => out.push(format!(
            "input readings not added up: {} of {} measured", inputs, inputs + unmeasured)),
        Some(j) if inputs > 1 => out.push(format!("input readings added up: {:.3} J", j)),
        Some(_) => {}
        None => out.push("no input reading measured: the readings are not added up (each covers part of the device)".into()),
    }
    out
}

#[cfg(unix)]
fn ignore_interrupt() {
    // after the child started (an ignored signal is inherited across exec): Ctrl+C reaches the command,
    // and measure stays to report what its run used
    unsafe { libc::signal(libc::SIGINT, libc::SIG_IGN) };
}

#[cfg(windows)]
fn ignore_interrupt() {
    unsafe extern "system" fn handled(_: u32) -> windows_sys::core::BOOL { 1 }
    // a handler, not SetConsoleCtrlHandler(None, TRUE), which the command would inherit
    unsafe { windows_sys::Win32::System::Console::SetConsoleCtrlHandler(Some(handled), 1) };
}

/// The command's exit code; a signal: 128 + its number, as a shell gives it.
fn exit_code(status: std::process::ExitStatus) -> i32 {
    #[cfg(unix)]
    if let Some(sig) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return 128 + sig;
    }
    status.code().unwrap_or(1)
}

fn say(lines: &[String]) {
    let text: String = lines.iter().map(|l| format!("{}\n", l)).collect();
    let _ = std::io::Write::write_all(&mut std::io::stderr(), &super::encoded(&text, true));
}

/// args: what follows "measure".
pub fn main(args: &[String]) -> ! {
    let a = parse_args(args);
    let addr = if a.host.contains(':') { a.host.clone() } else { format!("{}:{}", a.host, super::PORT) };
    let first = read(&addr).unwrap_or_else(|m| fail(1, &m));
    if first.totals.is_empty() {
        fail(1, &format!("platmon measure: {} has no power reading to measure with (its energy table is empty)", addr));
    }
    let (mut idle0, mut idle1) = (None, None);
    if let Some(seconds) = a.idle {
        say(&[format!("platmon measure: {} s idle first", screen::g(seconds))]);
        let s0 = after(&addr, Instant::now()).unwrap_or_else(|m| fail(1, &m));
        std::thread::sleep(Duration::from_secs_f64(seconds));
        idle1 = Some(after(&addr, Instant::now()).unwrap_or_else(|m| fail(1, &m)));
        idle0 = Some(s0);
    }
    let start = read(&addr).unwrap_or_else(|m| fail(1, &m));
    let t0 = Instant::now();
    let mut child = std::process::Command::new(&a.command[0]).args(&a.command[1..]).spawn().unwrap_or_else(|e| {
        let code = if e.kind() == std::io::ErrorKind::NotFound { 127 } else { 126 };
        fail(code, &format!("platmon measure: cannot run {}: {}", a.command[0], net::reason(&e)))
    });
    ignore_interrupt();
    let status = child.wait().unwrap_or_else(|e| fail(1, &format!("platmon measure: {}", net::reason(&e))));
    let t1 = Instant::now();
    let code = exit_code(status);
    match after(&addr, t1) {
        Ok(end) => say(&report(&addr, (t1 - t0).as_secs_f64(), &start, &end, idle0.as_ref(), idle1.as_ref())),
        Err(m) => say(&[m, "no measurement".into()]),
    }
    std::process::exit(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use platmon_frontend::json::parse;

    fn snap(body: &str, age_ms: f64) -> Snapshot {
        let now = Instant::now() + Duration::from_secs(100);
        snapshot(&parse(body).unwrap(), now - Duration::from_secs_f64(age_ms / 1000.0)).unwrap_or_else(|e| panic!("{}", e))
    }

    fn stats(instance: &str, vin: (f64, f64, i64), cpu: (f64, f64)) -> String {
        format!(r#"{{"sample": {{"instance_id": "{}", "cycle_age_ms": 0, "interval_ms": 1000}},
            "power_scope": {{"VDD_IN": "input", "VDD_CPU": "component"}},
            "energy": {{"VDD_IN": {{"joules": {}, "method": "integrated", "since": 100.0, "covered_s": {}, "gaps": {}}},
                        "VDD_CPU": {{"joules": {}, "method": "integrated", "since": 100.0, "covered_s": {}, "gaps": 0}}}}}}"#,
                instance, vin.0, vin.1, vin.2, cpu.0, cpu.1)
    }

    #[test]
    fn the_difference_of_each_total_over_its_own_window() {
        let a = snap(&stats("i", (100.0, 10.0, 0), (20.0, 10.0)), 0.0);
        let b = snap(&stats("i", (150.0, 15.0, 0), (30.0, 15.0)), 0.0);
        let lines = report("h:1", 4.5, &a, &b, None, None);
        assert!(lines[2].starts_with("VDD_IN") && lines[2].contains("50.000") && lines[2].contains("5.0") && lines[2].contains("10.00"), "{:?}", lines);
        assert!(lines[2].ends_with("integrated  input"), "{:?}", lines);
        assert!(lines[3].starts_with("VDD_CPU") && lines[3].contains("2.00") && lines[3].ends_with("component"), "{:?}", lines);
        assert_eq!(lines.len(), 4); // one input reading: nothing to add up
    }

    #[test]
    fn a_gap_a_restart_or_a_short_run_is_no_measurement() {
        let a = snap(&stats("i", (100.0, 10.0, 0), (20.0, 10.0)), 0.0);
        let gap = snap(&stats("i", (150.0, 15.0, 1), (30.0, 15.0)), 0.0);
        let lines = report("h:1", 4.5, &a, &gap, None, None);
        assert_eq!(lines[2].split_whitespace().collect::<Vec<_>>().join(" "), "VDD_IN no measurement: a gap in its readings");
        assert!(lines.last().unwrap().starts_with("no input reading measured"));
        let other = snap(&stats("j", (150.0, 15.0, 0), (30.0, 15.0)), 0.0);
        assert_eq!(report("h:1", 4.5, &a, &other, None, None)[1], "no measurement: the service restarted during the run");
        let same = snap(&stats("i", (150.0, 15.0, 0), (30.0, 15.0)), 0.0);
        assert_eq!(report("h:1", 1.5, &a, &same, None, None)[1], "no measurement: the run was shorter than two collections (2 s)");
    }

    #[test]
    fn above_idle_takes_off_the_idle_power_over_the_window() {
        let i0 = snap(&stats("i", (0.0, 0.0, 0), (0.0, 0.0)), 0.0);
        let i1 = snap(&stats("i", (40.0, 10.0, 0), (5.0, 10.0)), 0.0); // 4 W and 0.5 W idle
        let a = snap(&stats("i", (40.0, 10.0, 0), (5.0, 10.0)), 0.0);
        let b = snap(&stats("i", (100.0, 20.0, 0), (25.0, 20.0)), 0.0); // 60 J over 10 s
        let lines = report("h:1", 9.0, &a, &b, Some(&i0), Some(&i1));
        assert!(lines[1].contains("above idle J"));
        assert!(lines[2].contains("  20.000  "), "{:?}", lines); // 60 - 4 W x 10 s
        assert!(lines[3].contains("  15.000  "), "{:?}", lines); // 20 - 0.5 W x 10 s
    }

    #[test]
    fn input_readings_are_added_up_and_components_never() {
        let body = |j: f64, c: f64| format!(r#"{{"sample": {{"instance_id": "i", "cycle_age_ms": 0, "interval_ms": 500}},
            "power_scope": {{"PSU1": "input", "PSU2": "input", "CPU": "component"}},
            "energy": {{"PSU1": {{"joules": {j}, "method": "counter", "since": 1, "covered_s": {c}, "gaps": 0}},
                        "PSU2": {{"joules": {j}, "method": "counter", "since": 1, "covered_s": {c}, "gaps": 0}},
                        "CPU": {{"joules": {j}, "method": "counter", "since": 1, "covered_s": {c}, "gaps": 0}}}},
            "gpu": {{"energy": {{"joules": {j}, "method": "integrated", "since": 1, "covered_s": {c}, "gaps": 0}}}}}}"#);
        let (a, b) = (snap(&body(1.0, 1.0), 0.0), snap(&body(11.0, 3.0), 0.0));
        let lines = report("h:1", 2.0, &a, &b, None, None);
        assert_eq!(lines.iter().filter(|l| l.contains("10.000")).count(), 4, "{:?}", lines); // the gpu's too
        assert_eq!(lines.last().unwrap(), "input readings added up: 20.000 J");
    }

    #[test]
    fn inputs_are_not_added_up_when_one_is_not_measured() {
        let body = |gaps: i64| format!(r#"{{"sample": {{"instance_id": "i", "cycle_age_ms": 0, "interval_ms": 500}},
            "power_scope": {{"PSU1": "input", "PSU2": "input", "PSU3": "input"}},
            "energy": {{"PSU1": {{"joules": 1, "method": "counter", "since": 1, "covered_s": 1, "gaps": 0}},
                        "PSU2": {{"joules": 1, "method": "counter", "since": 1, "covered_s": 1, "gaps": 0}},
                        "PSU3": {{"joules": 1, "method": "counter", "since": 1, "covered_s": 1, "gaps": {gaps}}}}}}}"#);
        let b = body(1).replace(r#""joules": 1, "#, r#""joules": 11, "#).replace(r#""covered_s": 1"#, r#""covered_s": 3"#);
        let lines = report("h:1", 2.0, &snap(&body(0), 0.0), &snap(&b, 0.0), None, None);
        assert!(lines.iter().any(|l| l.starts_with("PSU3") && l.contains("no measurement: a gap")), "{:?}", lines);
        assert_eq!(lines.last().unwrap(), "input readings not added up: 2 of 3 measured");
    }

    #[test]
    fn a_server_without_energy_or_sample_cannot_be_measured_with() {
        let now = Instant::now();
        assert!(snapshot(&parse(r#"{"sample": {"cycle_age_ms": 1}, "power": {}}"#).unwrap(), now).err().unwrap().contains("no energy totals"));
        assert!(snapshot(&parse(r#"{"energy": {}}"#).unwrap(), now).err().unwrap().contains("no sample"));
    }

    #[test]
    fn the_collection_start_is_the_arrival_less_the_cycle_age() {
        let got = Instant::now() + Duration::from_secs(10);
        let s = snapshot(&parse(r#"{"sample": {"cycle_age_ms": 1500, "interval_ms": 250}, "energy": {}}"#).unwrap(), got).unwrap();
        assert_eq!(got - s.started, Duration::from_millis(1500));
        assert_eq!(s.interval, 0.25);
    }

    #[test]
    fn arguments() {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let a = parse_args(&v(&["orin:9797", "--idle", "5", "--", "make", "-j2"]));
        assert_eq!((a.host.as_str(), a.idle, a.command), ("orin:9797", Some(5.0), v(&["make", "-j2"])));
        let a = parse_args(&v(&["--idle=0.5", "--", "sleep", "--", "x"]));
        assert_eq!((a.host.as_str(), a.idle, a.command), ("localhost", Some(0.5), v(&["sleep", "--", "x"])));
    }
}
