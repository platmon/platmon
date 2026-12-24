//! The NVIDIA GPUs, from nvidia-smi: found once like shutil.which (and WSL's location), run on a thread of its
//! own, at most one bounded, read-only run at a time and one per collection, so a slow driver never holds up
//! the rest of the collection (Query). Its CSV is read like csv.reader(skipinitialspace=True,
//! strict=True) of Python 3.11 and later (3.10 refuses a NUL, these read it as a character).
use std::io::Read;
use std::os::unix::io::AsRawFd;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use crate::json::{round_to, Value};
use crate::metadata::{clock, source, Group, Slot, Span};
use crate::pystr::{py_float, py_space};
use super::sysfs;

const FIELDS: [&str; 7] = ["utilization.gpu", "clocks.current.graphics", "clocks.max.graphics", "power.draw", "power.limit",
                           "memory.used", "memory.total"];
const KEYS: [&str; 7] = ["usage", "freq", "max_freq", "power", "power_limit", "memory_used", "memory_total"];
/// Before FIELDS and after the UUID; an unquoted CSV field, as nvidia-smi writes it.
const NAME: &str = "name";
const TEMPERATURE: &str = "temperature.gpu";
/// A run past this is killed and is an io_error.
const TIMEOUT: Duration = Duration::from_secs(2);
/// How long a collection waits for the run it asked for, unless the last run took longer.
const WAIT: Duration = Duration::from_millis(100);
const WSL: &str = "/usr/lib/wsl/lib/nvidia-smi";
const FIELD_LIMIT: usize = 131072; // csv.field_size_limit()

/// shutil.which("nvidia-smi"), else WSL's copy (not in a systemd service's PATH).
pub fn find() -> Option<String> {
    let path = std::env::var("PATH").unwrap_or_else(|_| "/bin:/usr/bin".into()); // CS_PATH without PATH
    let usable = |p: &str| {
        let Ok(c) = std::ffi::CString::new(p) else { return false };
        std::fs::metadata(p).map_or(false, |m| !m.is_dir()) && unsafe { libc::access(c.as_ptr(), libc::X_OK) } == 0
    };
    if !path.is_empty() {
        let mut seen: Vec<&str> = Vec::new();
        for dir in path.split(':') {
            if seen.contains(&dir) {
                continue;
            }
            seen.push(dir);
            let name = match dir {
                "" => "nvidia-smi".to_string(),
                d if d.ends_with('/') => format!("{}nvidia-smi", d),
                d => format!("{}/nvidia-smi", d),
            };
            if usable(&name) {
                return Some(name);
            }
        }
    }
    let wsl = std::fs::metadata(&*super::sysfs::at(WSL)).map_or(false, |m| m.is_file());
    (wsl && usable(&super::sysfs::at(WSL))).then(|| WSL.to_string())
}

enum Failure {
    Timeout,
    Os(std::io::Error),
}

/// subprocess.run(args, capture_output=True, timeout=0.5): the exit code (negative: the signal), stdout
/// and stderr; past the timeout the child is killed and reaped.
fn expired(child: &mut std::process::Child) -> Result<(i32, Vec<u8>, Vec<u8>), Failure> {
    let _ = child.kill();
    let _ = child.wait();
    Err(Failure::Timeout)
}

fn run(path: &str, args: &[&str], timeout: Duration) -> Result<(i32, Vec<u8>, Vec<u8>), Failure> {
    let deadline = Instant::now() + timeout;
    let mut child = Command::new(path).args(args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(Failure::Os)?;
    let mut pipes = [child.stdout.take().map(|p| Box::new(p) as Box<dyn ReadFd>), child.stderr.take().map(|p| Box::new(p) as Box<dyn ReadFd>)];
    let mut bufs = [Vec::new(), Vec::new()];
    while pipes.iter().any(Option::is_some) {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return expired(&mut child);
        }
        let mut fds: Vec<libc::pollfd> = pipes.iter().flatten().map(|p| libc::pollfd { fd: p.fd(), events: libc::POLLIN, revents: 0 }).collect();
        let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, left.as_millis().max(1) as libc::c_int) };
        if n < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            let _ = child.kill();
            let _ = child.wait();
            return Err(Failure::Os(e));
        }
        let mut k = 0;
        for i in 0..2 {
            let Some(p) = pipes[i].as_mut() else { continue };
            let ready = fds[k].revents != 0;
            k += 1;
            if !ready {
                continue;
            }
            let mut chunk = [0u8; 65536];
            match p.read(&mut chunk) {
                Ok(0) => pipes[i] = None,
                Ok(n) => bufs[i].extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => pipes[i] = None,
            }
        }
    }
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let code = status.code().unwrap_or_else(|| -status.signal().unwrap_or(0));
                let [out, err] = bufs;
                return Ok((code, out, err));
            }
            Ok(None) if Instant::now() >= deadline => return expired(&mut child),
            Ok(None) => std::thread::sleep(Duration::from_millis(1)),
            Err(e) => return Err(Failure::Os(e)),
        }
    }
}

trait ReadFd: Read {
    fn fd(&self) -> i32;
}

impl<T: Read + AsRawFd> ReadFd for T {
    fn fd(&self) -> i32 { self.as_raw_fd() }
}

/// str.splitlines() of text whose \r and \r\n are already \n (universal newlines).
fn splitlines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, c) in text.char_indices() {
        if matches!(c, '\n' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}') {
            out.push(&text[start..i]);
            start = i + c.len_utf8();
        }
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// list(csv.reader(lines, skipinitialspace=True, strict=True)); Err on what raises csv.Error.
fn csv_rows(lines: &[&str]) -> Result<Vec<Vec<String>>, ()> {
    #[derive(PartialEq)]
    enum State { StartRecord, StartField, InField, InQuoted, QuoteInQuoted }
    struct Field { text: String, chars: usize }
    impl Field {
        fn push(&mut self, c: char) -> Result<(), ()> {
            if self.chars >= FIELD_LIMIT { return Err(()) } // field larger than field limit
            self.chars += 1;
            self.text.push(c);
            Ok(())
        }
        fn take(&mut self) -> String { self.chars = 0; std::mem::take(&mut self.text) }
    }
    let (mut rows, mut row, mut field) = (Vec::new(), Vec::new(), Field { text: String::new(), chars: 0 });
    let mut state = State::StartRecord;
    for line in lines {
        for c in line.chars().map(Some).chain([None]) { // None: the end of the line
            match state {
                State::StartRecord | State::StartField => {
                    if state == State::StartRecord && c.is_none() {
                        break; // an empty line: an empty row
                    }
                    state = State::StartField;
                    match c {
                        None => { row.push(field.take()); state = State::StartRecord; }
                        Some('"') => state = State::InQuoted,
                        Some(' ') => {}
                        Some(',') => row.push(field.take()),
                        Some(c) => { field.push(c)?; state = State::InField; }
                    }
                }
                State::InField => match c {
                    None => { row.push(field.take()); state = State::StartRecord; }
                    Some(',') => { row.push(field.take()); state = State::StartField; }
                    Some(c) => field.push(c)?,
                },
                State::InQuoted => match c {
                    None => {} // the field goes on in the next line
                    Some('"') => state = State::QuoteInQuoted,
                    Some(c) => field.push(c)?,
                },
                State::QuoteInQuoted => match c {
                    Some('"') => { field.push('"')?; state = State::InQuoted; }
                    Some(',') => { row.push(field.take()); state = State::StartField; }
                    None => { row.push(field.take()); state = State::StartRecord; }
                    Some(_) => return Err(()), // ',' expected after '"'
                },
            }
        }
        if state == State::StartRecord {
            rows.push(std::mem::take(&mut row));
        }
    }
    if state != State::StartRecord {
        return Err(()); // unexpected end of data (inside quotes)
    }
    Ok(rows)
}

fn uuid_ok(text: &str) -> bool {
    text.strip_prefix("GPU-").map_or(false, |r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

type Output = Result<(i32, Vec<u8>, Vec<u8>), Failure>;

/// The last run's answer: started and, when it came within the collection that asked, completed (elapsed ns).
struct Answer {
    started: i64,
    completed: Option<i64>,
    output: Output,
}

/// nvidia-smi on its own thread. A collection asks for a run and waits up to `wait` for it; an answer that
/// takes longer is used by the collections after it (`held`: not a read of theirs) until the next one, so
/// they lag behind but are never delayed.
pub struct Query {
    ask: Sender<()>,
    answers: Receiver<(Output, Duration)>,
    /// the start of the run now under way
    running: Option<i64>,
    latest: Option<Answer>,
    /// the last run took longer than `wait`: do not wait for the next one either
    slow: bool,
    wait: Duration,
    /// ns: an older answer is not used (the runs' TIMEOUT normally replaces it long before)
    max_age: i64,
}

/// One GPU of an answer.
pub struct Card {
    /// the `gpu` entry's fields
    pub entry: Value,
    /// its key in `temperature` and °C
    pub temperature: Option<(String, Value)>,
    pub gpu: Group,
}

impl Query {
    /// None where the thread cannot be started.
    pub fn new(path: String, max_age: i64) -> Option<Query> {
        let (ask, asked) = channel::<()>();
        let (send, answers) = channel();
        std::thread::Builder::new().name("nvidia-smi".into()).stack_size(256 * 1024).spawn(move || {
            let query = format!("--query-gpu=uuid,{},{},{}", NAME, FIELDS.join(","), TEMPERATURE);
            while asked.recv().is_ok() {
                let start = Instant::now();
                let output = run(&path, &[&query, "--format=csv,noheader,nounits"], TIMEOUT);
                if send.send((output, start.elapsed())).is_err() {
                    return;
                }
            }
        }).ok()?;
        Some(Query { ask, answers, running: None, latest: None, slow: false, wait: WAIT, max_age })
    }

    /// Waits longer for each run (the fixture's runs, whose answers must not depend on the machine's load).
    pub fn wait_for(&mut self, wait: Duration) {
        self.wait = wait;
    }

    fn take(&mut self, wait: Option<Duration>) {
        let Some(started) = self.running else { return };
        let got = match wait {
            Some(w) => self.answers.recv_timeout(w).ok(),
            None => self.answers.try_recv().ok(),
        };
        if let Some((output, took)) = got {
            self.running = None;
            self.slow = took > self.wait;
            self.latest = Some(Answer { started, completed: wait.map(|_| clock()), output });
        }
    }

    /// Every GPU, by UUID, or none with the reason noted in g. The first one's reads and problems are g's
    /// (`gpu`), the temperatures' are t's. A failed run never reuses an old value; unavailable fields stay null.
    pub fn sample(&mut self, g: &mut Group, t: &mut Group) -> Vec<Card> {
        self.take(None); // a run an earlier collection did not wait for
        if self.running.is_none() {
            self.running = Some(clock());
            if self.ask.send(()).is_err() {
                g.note("nvidia-smi", "internal_error", Some("query thread ended".into()));
                return Vec::new();
            }
            if !self.slow {
                self.take(Some(self.wait));
            }
        }
        let Some(answer) = &self.latest else {
            g.note("nvidia-smi", "no_data", None); // the first run is still under way
            return Vec::new();
        };
        if answer.completed.is_none() && clock() - answer.started > self.max_age {
            g.note("nvidia-smi", "io_error", Some("no recent answer".into()));
            return Vec::new();
        }
        let span = answer.completed.map(|end| (answer.started, end));
        let cards = cards(&answer.output, span, g, t);
        if let Some(a) = &mut self.latest {
            a.completed = None; // from the next collection on, held
        }
        cards
    }
}

/// The GPUs in one run's output; span: its read in this collection, None for a held answer.
fn cards(output: &Output, span: Span, g: &mut Group, t: &mut Group) -> Vec<Card> {
    let (code, out, err) = match output {
        Ok(r) => r,
        Err(Failure::Timeout) => {
            g.note("nvidia-smi", "io_error", Some(format!("query timed out after {} s", TIMEOUT.as_secs())));
            return Vec::new();
        }
        Err(Failure::Os(e)) => { g.note("nvidia-smi", sysfs::reason_of(e), Some(e.to_string())); return Vec::new(); }
    };
    let (Ok(out), Ok(_)) = (std::str::from_utf8(out), std::str::from_utf8(err)) else {
        g.note("nvidia-smi", "invalid_data", Some("query is not UTF-8".into()));
        return Vec::new();
    };
    if *code != 0 {
        g.note("nvidia-smi", "io_error", Some(format!("query exit code {}", code)));
        return Vec::new();
    }
    let out = out.replace("\r\n", "\n").replace('\r', "\n");
    let mut rows = match csv_rows(&splitlines(&out)) {
        Ok(rows) if rows.is_empty() => { g.note("nvidia-smi", "not_detected", None); return Vec::new(); }
        Ok(rows) if rows.iter().all(|r| r.len() == 3 + FIELDS.len() && uuid_ok(r[0].trim_matches(py_space))) => rows,
        _ => { g.note("nvidia-smi", "invalid_data", Some("malformed query response".into())); return Vec::new(); }
    };
    rows.sort_by(|a, b| a[0].trim_matches(py_space).cmp(b[0].trim_matches(py_space)));
    let mut out: Vec<Card> = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let mut own = Group::new(&g.name, g.trace);
        let entry = entry(row, span, &mut own);
        let name = name_of(row).unwrap_or("NVIDIA GPU");
        let taken = |key: &str| out.iter().any(|c| c.temperature.as_ref().is_some_and(|(k, _)| k == key));
        let key = if taken(name) { format!("{} (gpu{})", name, i) } else { name.to_string() };
        let temperature = temperature(row, key, span, t);
        out.push(Card { entry, temperature, gpu: own });
    }
    out
}

fn missing(text: &str) -> bool {
    matches!(text.trim_matches(py_space), "N/A" | "[N/A]" | "[Not Supported]" | "Not Supported")
}

fn name_of(row: &[String]) -> Option<&str> {
    Some(row[1].trim_matches(py_space)).filter(|n| !n.is_empty() && !missing(n))
}

/// Where a field was read; `held` where it was not read in this collection (runtime.rs, check).
fn record(unit: &str, uuid: &str, attr: &str, held: bool) -> Value {
    let mut src = source("nvidia-smi", unit, "device_channel", vec![("device", uuid.into()), ("channel", attr.into())]);
    if held {
        src.set("held", Value::Bool(true));
    }
    src
}

fn temperature(row: &[String], key: String, span: Span, t: &mut Group) -> Option<(String, Value)> {
    let text = &row[2 + FIELDS.len()];
    if missing(text) {
        t.note(TEMPERATURE, "not_exposed", None);
        return None;
    }
    let Some(v) = py_float(text).filter(|v| (-273.15..1000.0).contains(v)) else {
        t.note(TEMPERATURE, "invalid_data", None);
        return None;
    };
    let v = t.got(Value::Float(round_to(v, 1)));
    t.sensor(Slot::Key(key.clone()), Some(record("celsius", row[0].trim_matches(py_space), TEMPERATURE, span.is_none())), span);
    Some((key, v))
}

fn entry(row: &[String], span: Span, g: &mut Group) -> Value {
    let uuid = row[0].trim_matches(py_space);
    let mut entry = Value::obj();
    entry.set("name", name_of(row).into());
    entry.set("driver", "nvidia".into());
    entry.set("provider", "nvidia-smi".into());
    for ((key, attr), text) in KEYS.into_iter().zip(FIELDS).zip(&row[2..]) {
        let value = if missing(text) {
            g.note(attr, "not_exposed", None);
            None
        } else {
            let value = py_float(text).filter(|v| v.is_finite() && *v >= 0.0).and_then(|v| match key {
                "usage" => (v <= 100.0).then(|| Value::Float(round_to(v, 1))),
                "power" | "power_limit" => Some(Value::Float(round_to(v, 2))),
                "memory_used" | "memory_total" => Some(v * 1048576.0).filter(|b| *b < 9223372036854775808.0) // MiB
                    .map(|b| Value::Int(b.round_ties_even() as i64)),
                _ => hertz(v),
            });
            if value.is_none() {
                g.note(attr, "invalid_data", None);
            }
            value
        };
        let unit = match key {
            "usage" => "percent",
            "power" | "power_limit" => "watt",
            "memory_used" | "memory_total" => "byte",
            _ => "hertz",
        };
        let read = value.is_some();
        entry.set(key, value.map_or(Value::Null, |v| g.got(v)));
        g.sensor(Slot::Key(key.into()), Some(record(unit, uuid, attr, read && span.is_none())), if read { span } else { None });
    }
    entry
}

/// round(MHz × 10**6) as Python's int, exact beyond i64 too; None from 2**128 Hz (over 3.4 × 10**32 MHz) on,
/// where Python still gives an int: refused here as invalid_data (README, Support scope), never saturated.
fn hertz(mhz: f64) -> Option<Value> {
    let x = (mhz * 1e6).round_ties_even();
    if !(x < 340282366920938463463374607431768211456.0) { // 2**128, exact as a double; also inf and nan
        return None;
    }
    Some(if x < 9223372036854775808.0 { Value::Int(x as i64) } else { Value::Big(x as u128) })
}

#[cfg(test)]
mod tests {
    #[test]
    fn nvidia_wsl_discovery_without_path() {
        // tests/collector/test_gpu.py: WSL's copy is found where PATH has none
        if find().is_some_and(|p| p != WSL) {
            return; // this host has nvidia-smi on its PATH, which comes first
        }
        let root = crate::collect::linux::sysfs::fake::Root::new(0);
        root.put(WSL, "#!/bin/sh\n");
        root.chmod(WSL, 0o755);
        assert_eq!(find().as_deref(), Some(WSL));
        root.chmod(WSL, 0o644); // not executable: not used
        assert_eq!(find(), None);
    }

    use super::*;

    fn rows(lines: &[&str]) -> Option<Vec<Vec<String>>> { csv_rows(lines).ok() }

    #[test]
    fn csv_reads_like_python() {
        // the cases of python3 -c 'csv.reader(lines, skipinitialspace=True, strict=True)' on 3.10, 3.13, 3.14
        let v = |x: &[&str]| Some(vec![x.iter().map(|s| s.to_string()).collect::<Vec<_>>()]);
        assert_eq!(rows(&["GPU-a, 1, 2, 3"]), v(&["GPU-a", "1", "2", "3"]));
        assert_eq!(rows(&["GPU-a,  ,2,3"]), v(&["GPU-a", "", "2", "3"]));
        assert_eq!(rows(&["GPU-a, \"1", "2\", 3, 4"]), v(&["GPU-a", "12", "3", "4"]));
        assert_eq!(rows(&["GPU-a, \"1\" ,2,3"]), None);
        assert_eq!(rows(&["GPU-a,\"1\"x,2,3"]), None);
        assert_eq!(rows(&["GPU-a,1\0,2,3"]), v(&["GPU-a", "1\0", "2", "3"]));
        assert_eq!(rows(&[""]), Some(vec![vec![]]));
        assert_eq!(rows(&["GPU-a, a\"b, 2, 3"]), v(&["GPU-a", "a\"b", "2", "3"]));
        assert_eq!(rows(&["\"GPU-a\",1,2,3 "]), v(&["GPU-a", "1", "2", "3 "]));
        assert_eq!(rows(&["GPU-a, \"x", "y"]), None);
        assert_eq!(rows(&["GPU-a,1,2,3,"]), v(&["GPU-a", "1", "2", "3", ""]));
        assert_eq!(rows(&["GPU-a, \" 1\",2,3"]), v(&["GPU-a", " 1", "2", "3"]));
        assert_eq!(rows(&["a\"\"b", "\"a\"\"b\""]), Some(vec![vec!["a\"\"b".into()], vec!["a\"b".into()]]));
        assert_eq!(rows(&[&"x".repeat(FIELD_LIMIT)]).map(|r| r[0][0].len()), Some(FIELD_LIMIT));
        assert_eq!(rows(&[&"x".repeat(FIELD_LIMIT + 1)]), None);
    }

    #[test]
    fn clocks_in_hertz_like_python_or_refused() {
        // python3 -c 'print(round(1410 * 10**6), round(5e-7 * 10**6), round(9223372036854.775807 * 10**6), round(1e30 * 10**6), round(3.4e32 * 10**6))'
        assert_eq!(hertz(1410.0), Some(Value::Int(1_410_000_000)));
        assert_eq!(hertz(0.0000005), Some(Value::Int(0))); // 0.5 Hz: ties to even
        assert_eq!(hertz(9223372036854.775807), Some(Value::Big(9223372036854775808)));
        assert_eq!(hertz(1e30), Some(Value::Big(1000000000000000042420637374017961984)));
        assert_eq!(hertz(3.4e32), Some(Value::Big(339999999999999996123846586046231871488)));
        assert_eq!(hertz(340282366920938.463463374607431768211456e18), None); // 2**128 Hz
        assert_eq!(hertz(1e40), None);
        assert_eq!(hertz(f64::MAX), None); // × 10**6 is inf
    }

    /// A fake nvidia-smi with this shell text, in a directory of its own.
    fn fake(name: &str, script: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("platmon-nvidia-{}-{}", name, std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // written by a child: a write descriptor of this process could be inherited by another test's fork
        // until its exec, and executing the script then fails with ETXTBSY
        let made = Command::new("/bin/sh").args(["-c", "printf '#!/bin/sh\n%s\n' \"$1\" > \"$2.new\" && chmod 755 \"$2.new\" && mv \"$2.new\" \"$2\"", "sh", script])
            .arg(dir.join("nvidia-smi")).status().unwrap();
        assert!(made.success());
        dir
    }

    fn query(dir: &std::path::Path, wait_ms: u64) -> Query {
        let mut q = Query::new(dir.join("nvidia-smi").to_str().unwrap().into(), 5_000_000_000).unwrap();
        q.wait_for(Duration::from_millis(wait_ms));
        q
    }

    fn groups() -> (Group, Group) {
        (Group::new("gpu", true), Group::new("temperature", true))
    }

    /// The first GPU of a fake nvidia-smi that prints `line`.
    fn answer(name: &str, line: &str) -> (Value, Group) {
        let dir = fake(name, &format!("echo '{}'", line));
        let (mut g, mut t) = groups();
        let card = query(&dir, 10_000).sample(&mut g, &mut t).remove(0);
        std::fs::remove_dir_all(&dir).unwrap();
        (card.entry, card.gpu)
    }

    #[test]
    fn a_slow_query_delays_no_collection_and_its_answer_is_held() {
        let row = |usage: i32| format!("echo 'GPU-a, RTX, {}, 210, 2100, 17.85, 170, 512, 8188, 41'", usage);
        let dir = fake("slow", &format!("sleep 0.4; {}", row(1)));
        let mut q = query(&dir, 20);
        let collect = |q: &mut Query| {
            let (mut g, mut t) = groups();
            let start = Instant::now();
            let cards = q.sample(&mut g, &mut t);
            assert!(start.elapsed() < Duration::from_millis(300), "{:?}", start.elapsed());
            (cards, g, t)
        };
        let (cards, g, _) = collect(&mut q);
        assert!(cards.is_empty());
        assert_eq!(g.status().get("reason"), Some(&Value::from("no_data"))); // under way: neither a failure nor "no GPU"
        std::thread::sleep(Duration::from_millis(1000));
        for _ in 0..2 { // the same answer until the next run completes
            let (cards, _, t) = collect(&mut q);
            assert_eq!(cards[0].entry.get("usage"), Some(&Value::Float(1.0)));
            for (_, r) in cards[0].gpu.sensors.iter().chain(&t.sensors) {
                assert_eq!((r.get("held"), r.get("span")), (Some(&Value::Bool(true)), Some(&Value::Null)));
            }
        }
        std::fs::remove_dir_all(fake("slow", "exit 3")).unwrap();
        std::thread::sleep(Duration::from_millis(1000));
        let (cards, _, _) = collect(&mut q); // the second run's answer; the third finds no command
        assert_eq!(cards.len(), 1);
        std::thread::sleep(Duration::from_millis(300));
        let (cards, g, _) = collect(&mut q);
        assert!(cards.is_empty(), "a failed run must not reuse an old value");
        assert_eq!(g.status().get("state"), Some(&Value::from("error")));
    }

    #[test]
    fn an_answer_in_time_is_a_read_of_its_collection() {
        let dir = fake("fast", "echo 'GPU-a, RTX, 1, 210, 2100, 17.85, 170, 512, 8188, 41'");
        let mut q = query(&dir, 10_000);
        for _ in 0..2 {
            let (mut g, mut t) = groups();
            let before = clock();
            let cards = q.sample(&mut g, &mut t);
            let Some(Value::Arr(span)) = cards[0].gpu.sensors[0].1.get("span") else { panic!("no read") };
            assert!(matches!((&span[0], &span[1]), (Value::Int(a), Value::Int(b)) if before <= *a && a <= b && *b <= clock()));
            assert!(cards[0].gpu.sensors[0].1.get("held").is_none());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn every_gpu_with_its_memory_and_temperature() {
        let dir = fake("two", "echo 'GPU-b, NVIDIA RTX A2000, 5, 210, 2100, 17.85, 70, 1, 12282, 60'\n\
echo 'GPU-a, NVIDIA RTX A2000, 7, 210, 2100, 20, 70, 1024.5, 12282, 41'\necho 'GPU-c, [N/A], 9, 1, 2, 3, 4, [N/A], -1, [N/A]'");
        let (mut g, mut t) = groups();
        let cards = query(&dir, 10_000).sample(&mut g, &mut t);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(cards.iter().map(|c| c.entry.get("usage").unwrap().to_string(false)).collect::<Vec<_>>(), ["7.0", "5.0", "9.0"]);
        assert_eq!(cards.iter().map(|c| c.temperature.as_ref().map(|(k, v)| format!("{} {}", k, v.to_string(false)))).collect::<Vec<_>>(),
                   [Some("NVIDIA RTX A2000 41.0".into()), Some("NVIDIA RTX A2000 (gpu1) 60.0".into()), None]);
        assert_eq!((cards[0].entry.get("memory_used"), cards[0].entry.get("memory_total")),
                   (Some(&Value::Int(1_074_266_112)), Some(&Value::Int(12_282 << 20)))); // MiB
        assert_eq!((cards[2].entry.get("name"), cards[2].entry.get("memory_used"), cards[2].entry.get("memory_total")),
                   (Some(&Value::Null), Some(&Value::Null), Some(&Value::Null)));
        assert_eq!(cards[2].gpu.issues, [("memory.total".to_string(), "invalid_data")]);
        assert_eq!(t.values, 2);
    }

    #[test]
    fn a_clock_beyond_2_128_hz_is_null_and_invalid() {
        let (entry, g) = answer("clock", "GPU-review, RTX, 10, 1e40, 1980, 31.456, [N/A], 1, 2, 3");
        assert_eq!(entry.get("usage"), Some(&Value::Float(10.0)));
        assert_eq!(entry.get("freq"), Some(&Value::Null));
        assert_eq!(entry.get("max_freq"), Some(&Value::Int(1_980_000_000)));
        assert_eq!(entry.get("power"), Some(&Value::Float(31.46)));
        assert_eq!(entry.get("power_limit"), Some(&Value::Null));
        assert_eq!(g.issues, [("clocks.current.graphics".to_string(), "invalid_data")]); // not_exposed is a reason, not a problem
        assert!(g.reasons.contains(&"not_exposed"));
        assert_eq!(g.values, 5);
    }

    #[test]
    fn power_draw_and_limit_in_watts() {
        // the shape of `nvidia-smi --query-gpu=... --format=csv,noheader,nounits` on a desktop GPU
        let (entry, g) = answer("power", "GPU-5f3c1a2e-0b7d-4e19-9c55-1d2e3f4a5b6c, RTX, 3, 210, 2100, 17.85, 170.00, 1, 2, 3");
        assert_eq!((entry.get("power"), entry.get("power_limit")), (Some(&Value::Float(17.85)), Some(&Value::Float(170.0))));
        assert!(g.issues.is_empty());
        assert_eq!(g.values, 7);
        // a GPU without a power sensor: null with the reason; a negative or non-numeric watt is invalid
        let (entry, g) = answer("nopower", "GPU-a, RTX, 3, 210, 2100, [Not Supported], -5, 1, 2, 3");
        assert_eq!((entry.get("power"), entry.get("power_limit")), (Some(&Value::Null), Some(&Value::Null)));
        assert_eq!(entry.get("usage"), Some(&Value::Float(3.0)));
        assert_eq!((g.issues.as_slice(), g.reasons.as_slice()), (&[("power.limit".to_string(), "invalid_data")][..], &["not_exposed", "invalid_data"][..]));
    }

    #[test]
    fn lines_split_like_python() {
        assert_eq!(splitlines("a\nb\x0bc\u{2028}d\n"), ["a", "b", "c", "d"]);
        assert_eq!(splitlines("\n"), [""]);
        assert!(splitlines("").is_empty());
    }

    #[test]
    fn a_slow_query_is_killed_and_reaped() {
        let t = Instant::now();
        assert!(matches!(run("/bin/sleep", &["5"], Duration::from_millis(200)), Err(Failure::Timeout)));
        assert!(t.elapsed() < Duration::from_secs(2));
        match run("/bin/sh", &["-c", "printf 'a\\n'; echo b >&2; exit 3"], TIMEOUT) {
            Ok((3, out, err)) => assert_eq!((out.as_slice(), err.as_slice()), (&b"a\n"[..], &b"b\n"[..])),
            _ => panic!("sh"),
        }
        assert!(matches!(run("/nonexistent/nvidia-smi", &[], TIMEOUT), Err(Failure::Os(e)) if e.raw_os_error() == Some(libc::ENOENT)));
    }
}
