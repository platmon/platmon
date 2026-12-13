//! The Network group: /proc/self/net/dev's counters per interface, their rates over the observed window
//! and the network namespace they belong to (docs/reference/network.md).
use super::{counter, strerror, timed_read};
use crate::collect::linux::sysfs::{self, ReadError};
use crate::collect::{rate, reason_value, window_ms};
use crate::json::Value;
use crate::metadata::{Group, Span};
use crate::pystr::{py_printable, py_space, py_split, py_strip};
use std::io;

const NET_DEV: &str = "/proc/self/net/dev";
const NETNS: &str = "/proc/self/ns/net";
const IFNAMSIZ: usize = 16;
const RX: [&str; 8] = ["bytes", "packets", "errs", "drop", "fifo", "frame", "compressed", "multicast"];
const TX: [&str; 8] = ["bytes", "packets", "errs", "drop", "fifo", "colls", "carrier", "compressed"];
const COUNTERS: [&str; 4] = ["bytes", "packets", "errors", "dropped"];

/// network.valid_name: 1-15 bytes, not . or .., printable, no /, : or whitespace.
pub fn valid_ifname(name: &str) -> bool {
    !name.is_empty() && name.len() < IFNAMSIZ && name != "." && name != ".."
        && name.chars().all(|c| py_printable(c) && c != '/' && c != ':' && !py_space(c))
}

type NetRow = [u64; 8];

/// network.parse: ({name: rx bytes, packets, errors, dropped, tx ...}, [(target, why)]); None for a header
/// that is not the known one.
fn parse_net_dev(text: &str) -> Option<(Vec<(String, NetRow)>, Vec<(String, &'static str)>)> {
    let lines: Vec<&str> = text.split('\n').collect();
    if lines.len() < 2 {
        return None;
    }
    let header: Vec<Vec<&str>> = lines[1].split('|').skip(1).map(py_split).collect();
    if header != [RX.to_vec(), TX.to_vec()] {
        return None;
    }
    let (mut rows, mut bad, mut seen): (Vec<(String, NetRow)>, Vec<(String, &'static str)>, Vec<String>) = (vec![], vec![], vec![]);
    for (n, line) in lines.iter().enumerate().skip(2) {
        if py_strip(line).is_empty() {
            continue;
        }
        let (name, rest) = match line.split_once(':') {
            Some((a, b)) => (py_strip(a), Some(b)),
            None => (py_strip(line), None),
        };
        let Some(rest) = rest.filter(|_| valid_ifname(name)) else {
            bad.push((format!("line{}", n + 1), "invalid_data"));
            continue;
        };
        if seen.iter().any(|s| s == name) {
            rows.retain(|(r, _)| r != name);
            bad.push((name.to_string(), "invalid_data"));
            continue;
        }
        seen.push(name.to_string());
        let fields = py_split(rest);
        let values: Option<Vec<u64>> = if fields.len() == 16 { fields.iter().map(|f| counter(f)).collect() } else { None };
        match values {
            Some(v) => rows.push((name.to_string(), [v[0], v[1], v[2], v[3], v[8], v[9], v[10], v[11]])),
            None => bad.push((name.to_string(), "invalid_data")),
        }
    }
    Some((rows, bad))
}

/// network.namespace_id from the device and inode /proc/self/ns/net resolves to.
pub fn namespace_id(dev: u64, ino: u64) -> String {
    let text = format!(r#"{{"dev":{},"ino":{},"v":1}}"#, dev, ino);
    format!("netns1:{}", crate::sha256::hex(text.as_bytes()))
}

/// socket.if_nameindex(): (index, name) of every interface.
pub fn if_indexes() -> io::Result<Vec<(u32, String)>> {
    #[cfg(test)]
    if let Some(answer) = sysfs::fake::indexed() {
        return answer;
    }
    let mut out = Vec::new();
    unsafe {
        let list = libc::if_nameindex();
        if list.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut p = list;
        while (*p).if_index != 0 && !(*p).if_name.is_null() {
            out.push(((*p).if_index, std::ffi::CStr::from_ptr((*p).if_name).to_string_lossy().into_owned()));
            p = p.add(1);
        }
        libc::if_freenameindex(list);
    }
    Ok(out)
}

/// network.NetworkCounters, kept between collections.
pub struct Network {
    max_gap: Option<i64>,
    last: Option<(i64, Option<String>, Vec<((u32, String), NetRow)>)>,
    ns: Option<((u64, u64), String)>,
}

impl Network {
    pub fn new(max_gap: Option<f64>) -> Network {
        Network { max_gap: max_gap.map(|g| (g * 1e9).round() as i64), last: None, ns: None }
    }

    fn output(ns: Option<String>, interfaces: Vec<Value>) -> Value {
        let mut scope = Value::obj();
        scope.set("kind", "process_network_namespace".into());
        scope.set("id", ns.into());
        let mut out = Value::obj();
        out.set("scope", scope);
        out.set("provider", "proc_net_dev".into());
        out.set("interfaces", Value::Arr(interfaces));
        out.set("read", Value::Null);
        out
    }

    pub fn sample(&mut self, group: &mut Group) -> (Value, Span) {
        use std::os::unix::fs::MetadataExt;
        let mut ns = None;
        match std::fs::metadata(&*sysfs::at(NETNS)) {
            Ok(st) => {
                let key = (st.dev(), st.ino());
                if self.ns.as_ref().map_or(true, |(k, _)| *k != key) {
                    self.ns = Some((key, namespace_id(key.0, key.1)));
                }
                ns = self.ns.as_ref().map(|(_, id)| id.clone());
            }
            Err(e) => group.note("netns", sysfs::reason_of(&e), Some(format!("{}: {}", NETNS, strerror(&e)))),
        }
        let (start, read) = timed_read(NET_DEV, sysfs::read_utf8);
        let parsed = match read {
            Ok((text, end)) => parse_net_dev(&text).map(|p| (p, end)).ok_or(None),
            Err(ReadError::Os(e)) => Err(Some(e)),
            Err(ReadError::Utf8) => Err(None),
        };
        let ((rows, bad), end) = match parsed {
            Ok(p) => p,
            Err(e) => {
                self.last = None;
                match e {
                    Some(e) if e.raw_os_error() == Some(libc::ENOENT) => group.note("net_dev", "not_exposed", None),
                    Some(e) => group.note("net_dev", sysfs::reason_of(&e), Some(format!("{}: {}", NET_DEV, strerror(&e)))),
                    None => group.note("net_dev", "invalid_data", Some(NET_DEV.into())),
                }
                return (Network::output(ns, vec![]), None);
            }
        };
        for (target, why) in &bad {
            group.note(target, why, Some(NET_DEV.into()));
        }
        let mut index: Vec<(String, u32)> = Vec::new();
        match if_indexes() {
            Ok(list) => {
                for (i, name) in list {
                    match index.iter_mut().find(|(n, _)| *n == name) {
                        Some(slot) => slot.1 = i, // a dict: the last one wins
                        None => index.push((name, i)),
                    }
                }
            }
            Err(e) => group.note("ifindex", sysfs::reason_of(&e), Some(format!("if_nameindex: {}", strerror(&e)))),
        }

        let last = self.last.take();
        let now = start;
        let window = last.as_ref().map(|l| now - l.0);
        let mut kept = Vec::new();
        let mut interfaces = Vec::new();
        let mut rows = rows;
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, row) in rows {
            let i = index.iter().find(|(n, _)| *n == name).map(|(_, i)| *i);
            let before = last.as_ref().and_then(|l| i.and_then(|i| l.2.iter().find(|(k, _)| k.0 == i && k.1 == name)));
            let mut rates = Value::Null;
            let reason = if ns.is_none() || i.is_none() {
                Some("identity_unavailable")
            } else if last.as_ref().map_or(false, |l| l.1.is_some() && l.1 != ns) {
                Some("namespace_changed")
            } else if before.is_none() {
                Some("warmup")
            } else if window.unwrap() <= 0 {
                Some("invalid_interval")
            } else if self.max_gap.map_or(false, |g| window.unwrap() > g) {
                Some("gap")
            } else if row.iter().zip(before.unwrap().1.iter()).any(|(a, b)| a < b) {
                Some("counter_regressed")
            } else {
                let b = before.unwrap().1;
                let d: Vec<u128> = row.iter().zip(b.iter()).map(|(a, b)| (a - b) as u128).collect();
                let w = window.unwrap();
                let mut r = Value::obj();
                r.set("rx_bytes_per_s", rate(d[0], w).into());
                r.set("tx_bytes_per_s", rate(d[4], w).into());
                r.set("rx_packets_per_s", rate(d[1], w).into());
                r.set("tx_packets_per_s", rate(d[5], w).into());
                rates = r;
                None
            };
            if let (Some(_), Some(i)) = (&ns, i) {
                kept.push(((i, name.clone()), row));
            }
            let dir = |v: &[u64]| {
                let mut o = Value::obj();
                for (k, x) in COUNTERS.iter().zip(v) {
                    o.set(k, (*x).into());
                }
                o
            };
            let mut v = Value::obj();
            v.set("name", name.as_str().into());
            v.set("ifindex", i.map(|i| i as i64).into());
            v.set("rx", dir(&row[..4]));
            v.set("tx", dir(&row[4..]));
            v.set("rates", rates);
            v.set("window_ms", window_ms(window, reason));
            v.set("reason", reason_value(reason));
            interfaces.push(group.got(v));
        }
        self.last = Some((now, ns.clone(), kept));
        (Network::output(ns, interfaces), Some((start, end)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tests::{T0, S};
    use crate::collect::linux::sysfs::fake::{self, Root};

    #[test]
    fn names_like_python() {
        assert!(valid_ifname("eth0") && valid_ifname("wlé0") && !valid_ifname("a:b") && !valid_ifname("a b"));
        assert!(!valid_ifname(".") && !valid_ifname("0123456789abcdef") && !valid_ifname("ab\u{7f}"));
    }

    #[test]
    fn netns_id_matches_python() {
        // python3 -c 'import hashlib;print(hashlib.sha256(b"{\"dev\":4,\"ino\":4026531840,\"v\":1}").hexdigest())'
        assert_eq!(namespace_id(4, 4026531840), format!("netns1:{}", crate::sha256::hex(br#"{"dev":4,"ino":4026531840,"v":1}"#)));
    }

    // tests/collector/test_network.py, ported. The interface indexes are injected (fake::indexes); the
    // namespace is the file /proc/self/ns/net links to in the test tree.
    const HEAD: &str = "Inter-|   Receive                                                |  Transmit\n \
                        face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n";

    /// One /proc/net/dev line: rx/tx = (bytes, packets, errors, dropped); the other counters 7.
    fn net_row(name: &str, rx: [u64; 4], tx: [u64; 4]) -> String {
        format!("{:>6}: {} {} {} {} 7 7 7 7 {} {} {} {} 7 7 7 7", name, rx[0], rx[1], rx[2], rx[3], tx[0], tx[1], tx[2], tx[3])
    }

    struct Net {
        root: Root,
        ifaces: Vec<(String, u32, [u64; 4], [u64; 4])>,
    }

    impl Net {
        fn new(ifaces: &[(&str, u32, [u64; 4], [u64; 4])]) -> Net {
            let root = Root::new(T0);
            root.put("/ns/a", "");
            root.put("/ns/b", "");
            root.link(NETNS, &root.path("/ns/a").to_string_lossy());
            let n = Net { root, ifaces: ifaces.iter().map(|(a, b, c, d)| (a.to_string(), *b, *c, *d)).collect() };
            n.write();
            n
        }

        fn write(&self) {
            self.root.put(NET_DEV, format!("{}{}", HEAD, self.ifaces.iter().map(|(n, _, rx, tx)| net_row(n, *rx, *tx) + "\n").collect::<String>()));
            fake::indexes(Some(Ok(self.ifaces.iter().map(|(n, i, _, _)| (*i, n.as_str())).collect())));
        }

        fn set(&mut self, name: &str, index: u32, rx: [u64; 4], tx: [u64; 4]) {
            self.ifaces.retain(|(n, ..)| n != name);
            self.ifaces.push((name.into(), index, rx, tx));
            self.write();
        }

        fn namespace(&self, file: &str) {
            self.root.remove(NETNS);
            self.root.link(NETNS, &self.root.path(file).to_string_lossy());
        }
    }

    fn sample_net(n: &mut Network, root: &Root, t: i64) -> (Value, Span, Value) {
        root.at(t);
        let mut g = Group::new("network", false);
        let (out, span) = n.sample(&mut g);
        (out, span, g.status())
    }

    fn iface(out: &Value, name: &str) -> Value {
        match out.get("interfaces") { Some(Value::Arr(d)) => d.iter().find(|x| x.get("name") == Some(&Value::from(name))).cloned().unwrap_or(Value::Null), _ => Value::Null }
    }

    fn iface_names(out: &Value) -> Vec<String> {
        match out.get("interfaces") { Some(Value::Arr(d)) => d.iter().map(|x| x.get("name").unwrap().to_string(false)).collect(), _ => vec![] }
    }

    fn why(out: &Value, name: &str) -> String {
        iface(out, name).get("reason").map_or("absent".into(), |r| r.to_string(false))
    }

    fn ns_id(out: &Value) -> String {
        out.get("scope").unwrap().get("id").unwrap().to_string(false)
    }

    const Z: [u64; 4] = [0; 4];

    #[test]
    fn warmup_then_rates_over_the_observed_window() {
        let mut h = Net::new(&[("eth0", 2, [1000, 10, 0, 0], [2000, 20, 0, 0]), ("lo", 1, [5, 1, 0, 0], [5, 1, 0, 0])]);
        let mut n = Network::new(Some(5.0));
        let (out, span, status) = sample_net(&mut n, &h.root, T0);
        assert_eq!(iface_names(&out), [r#""eth0""#, r#""lo""#]); // deterministic: by name
        for name in ["eth0", "lo"] {
            let i = iface(&out, name);
            assert_eq!(["rates", "reason", "window_ms"].map(|k| i.get(k).unwrap().to_string(false)), ["null", r#""warmup""#, "null"]);
        }
        assert!(ns_id(&out).starts_with(r#""netns1:"#));
        assert_eq!(out.get("scope").unwrap().get("kind").unwrap().to_string(false), r#""process_network_namespace""#);
        assert_eq!((out.get("provider").unwrap().to_string(false), out.get("read").unwrap().to_string(false)), (r#""proc_net_dev""#.into(), "null".into()));
        assert_eq!(span, Some((T0, T0 + crate::metadata::FAKE_TICK)));
        assert_eq!(status.to_string(false), r#"{"state":"ok","reason":null,"issues":[],"issues_truncated":0}"#); // warmup counts as values
        h.set("eth0", 2, [1200, 14, 1, 2], [2600, 26, 0, 3]);
        let (out, _, _) = sample_net(&mut n, &h.root, T0 + 2 * S); // 2 s actually passed, whatever the configured interval
        assert_eq!(iface(&out, "eth0").to_string(false), concat!(r#"{"name":"eth0","ifindex":2,"rx":{"bytes":1200,"packets":14,"errors":1,"dropped":2},"#,
            r#""tx":{"bytes":2600,"packets":26,"errors":0,"dropped":3},"rates":{"rx_bytes_per_s":100.0,"tx_bytes_per_s":300.0,"#,
            r#""rx_packets_per_s":2.0,"tx_packets_per_s":3.0},"window_ms":2000.0,"reason":null}"#));
        let lo = iface(&out, "lo"); // counters did not move: measured 0, not missing
        assert_eq!(lo.get("rates").unwrap().to_string(false), r#"{"rx_bytes_per_s":0.0,"tx_bytes_per_s":0.0,"rx_packets_per_s":0.0,"tx_packets_per_s":0.0}"#);
        assert!(lo.get("reason").unwrap().is_null());
    }

    #[test]
    fn rate_uses_the_read_start_and_integer_ns() {
        let mut h = Net::new(&[("eth0", 2, Z, Z)]);
        let mut n = Network::new(Some(5.0));
        sample_net(&mut n, &h.root, T0);
        h.set("eth0", 2, [3, 0, 0, 0], Z);
        let eth = iface(&sample_net(&mut n, &h.root, T0 + 3).0, "eth0"); // 3 ns: no float rounding of the window
        assert_eq!((eth.get("rates").unwrap().get("rx_bytes_per_s").unwrap().to_string(false), eth.get("window_ms").unwrap().to_string(false)),
                   ("1000000000.0".into(), "0.0".into()));
    }

    #[test]
    fn wall_clock_is_not_used() {
        for step in [0, -5_000_000, 3_600_000_000] {
            let mut h = Net::new(&[("eth0", 2, Z, Z)]);
            let mut n = Network::new(Some(5.0));
            sample_net(&mut n, &h.root, T0);
            h.set("eth0", 2, [100, 0, 0, 0], Z);
            h.root.at(T0 + S);
            crate::metadata::set_clocks(T0 + S, 1_000_000_000_000_000 + step); // the wall clock jumps; the elapsed one does not
            let mut g = Group::new("network", false);
            let (out, _) = n.sample(&mut g);
            assert_eq!(iface(&out, "eth0").get("rates").unwrap().get("rx_bytes_per_s").unwrap().to_string(false), "100.0");
        }
    }

    #[test]
    fn any_counter_going_down_gives_no_rate_and_a_new_baseline() {
        for field in 0..8 {
            let start = [100u64; 8];
            let mut h = Net::new(&[("eth0", 2, [100; 4], [100; 4])]);
            let mut n = Network::new(Some(5.0));
            sample_net(&mut n, &h.root, T0);
            let mut lower = start;
            lower[field] = 99;
            h.set("eth0", 2, [lower[0], lower[1], lower[2], lower[3]], [lower[4], lower[5], lower[6], lower[7]]);
            let eth = iface(&sample_net(&mut n, &h.root, T0 + S).0, "eth0");
            assert_eq!(["rates", "reason", "window_ms"].map(|k| eth.get(k).unwrap().to_string(false)), ["null", r#""counter_regressed""#, "1000.0"]);
            assert_eq!(eth.get("rx").unwrap().get("bytes").unwrap().to_string(false), lower[0].to_string()); // as read, not clamped
            let up: Vec<u64> = lower.iter().map(|v| v + 10).collect();
            h.set("eth0", 2, [up[0], up[1], up[2], up[3]], [up[4], up[5], up[6], up[7]]);
            let eth = iface(&sample_net(&mut n, &h.root, T0 + 2 * S).0, "eth0");
            assert_eq!(eth.get("rates").unwrap().get("rx_bytes_per_s").unwrap().to_string(false), "10.0"); // from the regressed reading
        }
    }

    #[test]
    fn network_gap_boundary_and_bad_intervals() {
        for (window, reason) in [(5 * S, "null"), (5 * S + 1, r#""gap""#), (0, r#""invalid_interval""#), (-S, r#""invalid_interval""#)] {
            let h = Net::new(&[("eth0", 2, Z, Z)]);
            let mut n = Network::new(Some(5.0));
            sample_net(&mut n, &h.root, T0);
            let eth = iface(&sample_net(&mut n, &h.root, T0 + window).0, "eth0");
            assert_eq!(eth.get("reason").unwrap().to_string(false), reason);
            assert_eq!(eth.get("rates").unwrap().is_null(), reason != "null");
            assert_eq!(why(&sample_net(&mut n, &h.root, T0 + window + S).0, "eth0"), "null"); // every valid reading is the next baseline
        }
    }

    #[test]
    fn interfaces_come_go_and_are_renamed_or_reindexed() {
        let mut h = Net::new(&[("eth0", 2, Z, Z), ("wlan0", 3, Z, Z)]);
        let mut n = Network::new(Some(5.0));
        sample_net(&mut n, &h.root, T0);
        h.ifaces.retain(|(x, ..)| x != "wlan0");
        h.set("usb0", 4, Z, Z);
        let out = sample_net(&mut n, &h.root, T0 + S).0;
        assert_eq!(iface_names(&out), [r#""eth0""#, r#""usb0""#]);
        assert_eq!((why(&out, "usb0"), why(&out, "eth0")), (r#""warmup""#.into(), "null".into()));
        h.set("wlan0", 3, [5, 0, 0, 0], Z); // back after one reading without it: no old baseline
        h.set("eth0", 9, Z, Z); // same name, another device
        h.ifaces.retain(|(x, ..)| x != "usb0");
        h.set("usb1", 4, Z, Z); // same index, renamed
        let out = sample_net(&mut n, &h.root, T0 + 2 * S).0;
        assert_eq!(["eth0", "usb1", "wlan0"].map(|x| why(&out, x)), [r#""warmup""#; 3]);
        assert_eq!(n.last.as_ref().unwrap().2.len(), 3); // only what the last reading saw
    }

    #[test]
    fn namespace_change_restarts_every_baseline() {
        let h = Net::new(&[("eth0", 2, Z, Z)]);
        let mut n = Network::new(Some(5.0));
        let first = ns_id(&sample_net(&mut n, &h.root, T0).0);
        h.namespace("/ns/b");
        let out = sample_net(&mut n, &h.root, T0 + S).0;
        assert!(ns_id(&out) != first && why(&out, "eth0") == r#""namespace_changed""#);
        assert_eq!(why(&sample_net(&mut n, &h.root, T0 + 2 * S).0, "eth0"), "null");
    }

    #[test]
    fn identity_lookup_failures_keep_counters_without_rates() {
        if unsafe { libc::geteuid() } == 0 {
            return; // root passes a directory of mode 000
        }
        let mut h = Net::new(&[("eth0", 2, [1, 0, 0, 0], Z)]);
        let mut n = Network::new(Some(5.0));
        sample_net(&mut n, &h.root, T0);
        h.root.chmod("/proc/self/ns", 0);
        let (out, _, status) = sample_net(&mut n, &h.root, T0 + S);
        h.root.chmod("/proc/self/ns", 0o755);
        let eth = iface(&out, "eth0");
        assert_eq!((ns_id(&out), eth.get("rx").unwrap().get("bytes").unwrap().to_string(false), eth.get("rates").unwrap().to_string(false)),
                   ("null".into(), "1".into(), "null".into()));
        assert_eq!(why(&out, "eth0"), r#""identity_unavailable""#);
        assert_eq!(status.to_string(false), r#"{"state":"partial","reason":"some_unreadable","issues":[{"target":"netns","reason":"permission_denied"}],"issues_truncated":0}"#);
        fake::indexes(Some(Err(libc::EIO)));
        let (out, _, status) = sample_net(&mut n, &h.root, T0 + 2 * S);
        assert_eq!((iface(&out, "eth0").get("ifindex").unwrap().to_string(false), why(&out, "eth0")), ("null".into(), r#""identity_unavailable""#.into()));
        assert_eq!(status.get("issues").unwrap().to_string(false), r#"[{"target":"ifindex","reason":"io_error"}]"#);
        h.write();
        assert_eq!(why(&sample_net(&mut n, &h.root, T0 + 3 * S).0, "eth0"), r#""warmup""#); // unknown identity was no baseline
        h.ifaces.clear(); // in the file but gone from the index list: unknown, not an error
        h.write();
        h.root.put(NET_DEV, format!("{}{}\n", HEAD, net_row("eth0", Z, Z)));
        let (out, _, status) = sample_net(&mut n, &h.root, T0 + 4 * S);
        assert_eq!((why(&out, "eth0"), status.get("state").unwrap().to_string(false)), (r#""identity_unavailable""#.into(), r#""ok""#.into()));
    }

    #[test]
    fn network_bad_rows_are_left_out_and_others_kept() {
        let lines = [net_row("eth0", [10, 1, 0, 0], Z), net_row("lo", Z, Z), "  bad: 1 2 3".into(), // short row
                     net_row("neg", Z, Z).replacen(" 0 ", " -1 ", 1), net_row("dec", Z, Z).replacen(" 0 ", " 1.5 ", 1),
                     net_row("big", Z, Z).replacen(" 0 ", &format!(" {} ", 1u128 << 64), 1),
                     net_row("max", Z, Z).replacen(" 0 ", &format!(" {} ", u64::MAX), 1),
                     net_row("uni", Z, Z).replacen(" 0 ", " \u{663} ", 1), // an Arabic-Indic digit is not a counter
                     net_row("dup", Z, Z), net_row("dup", Z, Z), net_row("x/y", Z, Z), "eth1 1 2 3".into(),
                     format!("\x1b[2J: {}", ["0"; 16].join(" ")), net_row(&"long".repeat(4), Z, Z), net_row("toolong", Z, Z) + " 0", "".into()];
        let (rows, bad) = parse_net_dev(&format!("{}{}", HEAD, lines.join("\n"))).unwrap();
        let mut names: Vec<&str> = rows.iter().map(|(n, _)| n.as_str()).collect();
        names.sort();
        assert_eq!(names, ["eth0", "lo", "max"]);
        assert_eq!(rows.iter().find(|(n, _)| n == "eth0").unwrap().1[..2], [10, 1]);
        assert_eq!(rows.iter().find(|(n, _)| n == "max").unwrap().1[0], u64::MAX);
        assert!(bad.iter().all(|(_, r)| *r == "invalid_data"));
        assert_eq!(bad.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>(),
                   ["bad", "neg", "dec", "big", "uni", "dup", "line13", "line14", "line15", "line16", "toolong"]); // never a path or control character
    }

    #[test]
    fn a_malformed_duplicate_still_makes_the_name_ambiguous() {
        let (rows, bad) = parse_net_dev(&format!("{}  dup: 1 2\n{}\n", HEAD, net_row("dup", Z, Z))).unwrap();
        assert!(rows.is_empty());
        assert_eq!(bad.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>(), ["dup", "dup"]);
    }

    #[test]
    fn bad_rows_in_the_counters_report_and_keep_the_rest() {
        let h = Net::new(&[("eth0", 2, Z, Z)]);
        h.root.put(NET_DEV, format!("{}{}\n{}\n{}\n", HEAD, net_row("eth0", Z, Z), net_row("dup", Z, Z), net_row("dup", Z, Z)));
        let (out, span, status) = sample_net(&mut Network::new(Some(5.0)), &h.root, T0);
        assert_eq!(iface_names(&out), [r#""eth0""#]);
        assert!(span.is_some());
        assert_eq!(status.to_string(false), r#"{"state":"partial","reason":"some_unreadable","issues":[{"target":"dup","reason":"invalid_data"}],"issues_truncated":0}"#);
    }

    #[test]
    fn network_a_broken_file_gives_nothing_and_clears_baselines() {
        for text in [[&b"\xff\xfe"[..], HEAD.as_bytes()].concat(), b"Inter-|\n face |bytes packets\n".to_vec(), vec![]] {
            let h = Net::new(&[("eth0", 2, Z, Z)]);
            let mut n = Network::new(Some(5.0));
            sample_net(&mut n, &h.root, T0);
            h.root.put(NET_DEV, &text);
            let (out, span, status) = sample_net(&mut n, &h.root, T0 + S);
            assert!(iface_names(&out).is_empty() && span.is_none());
            assert_eq!(status.to_string(false), r#"{"state":"error","reason":"invalid_data","issues":[{"target":"net_dev","reason":"invalid_data"}],"issues_truncated":0}"#);
            h.write();
            assert_eq!(why(&sample_net(&mut n, &h.root, T0 + 2 * S).0, "eth0"), r#""warmup""#);
        }
    }

    #[test]
    fn network_unreadable_file() {
        for (errno, state, reason) in [(libc::ENOENT, "unavailable", "not_exposed"), (libc::EACCES, "error", "permission_denied"), (libc::EIO, "error", "io_error")] {
            let h = Net::new(&[("eth0", 2, Z, Z)]);
            let mut n = Network::new(Some(5.0));
            sample_net(&mut n, &h.root, T0);
            fake::answers(NET_DEV, vec![Err(errno)]);
            let (out, span, status) = sample_net(&mut n, &h.root, T0 + S);
            assert!(iface_names(&out).is_empty() && span.is_none() && n.last.is_none());
            assert_eq!((status.get("state").unwrap().to_string(false), status.get("reason").unwrap().to_string(false)),
                       (format!("{:?}", state), format!("{:?}", reason)));
        }
    }

    #[test]
    fn an_empty_list_is_not_a_broken_file() {
        let h = Net::new(&[]);
        let (out, span, status) = sample_net(&mut Network::new(Some(5.0)), &h.root, T0);
        assert!(iface_names(&out).is_empty() && span.is_some());
        assert_eq!(status.to_string(false), r#"{"state":"unavailable","reason":"not_detected","issues":[],"issues_truncated":0}"#);
    }

    #[test]
    fn many_interfaces_and_capped_issues() {
        let ifaces: Vec<(String, u32)> = (0..300).map(|n| (format!("veth{}", n), n + 10)).collect();
        let list: Vec<(&str, u32, [u64; 4], [u64; 4])> = ifaces.iter().map(|(n, i)| (n.as_str(), *i, [*i as u64, *i as u64, 0, 0], [*i as u64, *i as u64, 0, 0])).collect();
        let h = Net::new(&list);
        let text = std::fs::read_to_string(h.root.path(NET_DEV)).unwrap() + &(0..100).map(|n| format!("  bad{}: 1\n", n)).collect::<String>();
        h.root.put(NET_DEV, text);
        let (out, _, status) = sample_net(&mut Network::new(Some(5.0)), &h.root, T0);
        assert_eq!(iface_names(&out).len(), 300); // nothing left out for being virtual or many
        assert!(status.get("issues").unwrap().get_index(31).is_some() && status.get("issues").unwrap().get_index(32).is_none());
        assert_eq!(status.get("issues_truncated").unwrap().to_string(false), "68");
    }

    #[test]
    fn network_changing_the_output_does_not_touch_the_baseline() {
        let h = Net::new(&[("eth0", 2, [100, 0, 0, 0], Z)]);
        let mut n = Network::new(Some(5.0));
        let (mut out, _, _) = sample_net(&mut n, &h.root, T0);
        *out.get_mut("interfaces").unwrap() = Value::Arr(vec![]);
        assert_eq!(iface(&sample_net(&mut n, &h.root, T0 + S).0, "eth0").get("rates").unwrap().get("rx_bytes_per_s").unwrap().to_string(false), "0.0");
    }

    #[test]
    fn network_real_host_reading() {
        let mut g = Group::new("network", false);
        let (out, span) = Network::new(None).sample(&mut g);
        let names = iface_names(&out);
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted);
        assert!(["\"ok\"", "\"partial\"", "\"unavailable\""].contains(&g.status().get("state").unwrap().to_string(false).as_str()));
        if std::path::Path::new(NET_DEV).exists() {
            assert!(names.contains(&r#""lo""#.to_string()) && span.is_some());
        }
    }

    #[test]
    fn namespace_a_b_a_and_a_failure_in_between() {
        use std::os::unix::fs::MetadataExt;
        if unsafe { libc::geteuid() } == 0 {
            return; // root passes a directory of mode 000
        }
        let h = Net::new(&[("eth0", 2, Z, Z)]);
        let mut n = Network::new(Some(5.0));
        let a = ns_id(&sample_net(&mut n, &h.root, T0).0);
        h.namespace("/ns/b");
        let out = sample_net(&mut n, &h.root, T0 + S).0;
        let st = std::fs::metadata(h.root.path("/ns/b")).unwrap();
        assert_eq!(ns_id(&out), format!("{:?}", namespace_id(st.dev(), st.ino())));
        assert!(ns_id(&out) != a && why(&out, "eth0") == r#""namespace_changed""#);
        h.namespace("/ns/a");
        let out = sample_net(&mut n, &h.root, T0 + 2 * S).0;
        assert!(ns_id(&out) == a && why(&out, "eth0") == r#""namespace_changed""#);
        h.root.chmod("/proc/self/ns", 0);
        let (out, _, status) = sample_net(&mut n, &h.root, T0 + 3 * S);
        h.root.chmod("/proc/self/ns", 0o755);
        assert_eq!((ns_id(&out), why(&out, "eth0")), ("null".into(), r#""identity_unavailable""#.into())); // never the old id
        assert_eq!(status.get("issues").unwrap().to_string(false), r#"[{"target":"netns","reason":"permission_denied"}]"#);
        let (out, _, status) = sample_net(&mut n, &h.root, T0 + 4 * S);
        assert_eq!((ns_id(&out), why(&out, "eth0"), status.get("state").unwrap().to_string(false)), (a, r#""warmup""#.into(), r#""ok""#.into()));
        assert_eq!(why(&sample_net(&mut n, &h.root, T0 + 5 * S).0, "eth0"), "null");
    }

    #[test]
    fn the_namespace_id_is_kept_per_instance() {
        let h = Net::new(&[]);
        let (mut one, mut two) = (Network::new(None), Network::new(None));
        let a = ns_id(&sample_net(&mut one, &h.root, T0).0);
        h.namespace("/ns/b");
        let b = ns_id(&sample_net(&mut two, &h.root, T0).0);
        h.namespace("/ns/a");
        assert!(a != b && ns_id(&sample_net(&mut one, &h.root, T0 + S).0) == a && one.ns != two.ns);
    }

    // tests/collector/test_network_integration.py, ported: the network in the collection. Its checks in the
    // Sampler are runtime_fixture.py's provenance scenario.
    #[test]
    fn network_on_unless_disabled_and_never_read_when_off() {
        let h = Net::new(&[("eth0", 2, Z, Z)]);
        h.root.required();
        h.root.at(T0);
        let stats = crate::collect::linux::Collector::new(5.0, [false, false, false]).collect().ok().unwrap().stats;
        assert!(stats.get("network").is_none() && stats.get("collectors").unwrap().get("network").is_none());
        let mut c = crate::collect::linux::Collector::new(5.0, [true, false, false]);
        assert_eq!(c.network.as_ref().unwrap().max_gap, Some(5 * S));
        h.root.at(T0);
        let stats = c.collect().ok().unwrap().stats;
        assert_eq!(stats.get("network").unwrap().get("read").unwrap().to_string(false), "null"); // no read time outside the Sampler
        assert_eq!(stats.get("collectors").unwrap().get("network").unwrap().get("state").unwrap().to_string(false), r#""ok""#);
    }

    #[test]
    fn a_core_failure_reads_no_network() {
        let h = Net::new(&[("eth0", 2, Z, Z)]);
        h.root.required();
        h.root.put("/proc/meminfo", "garbage");
        fake::answers(NET_DEV, vec![Err(libc::EIO)]);
        h.root.at(T0);
        assert!(crate::collect::linux::Collector::new(5.0, [true, false, false]).collect().is_err());
        assert!(sysfs::fake::answer_left(NET_DEV)); // the collection failed before the network part: nothing read
    }

    #[test]
    fn a_lasting_failure_is_logged_once() {
        let mut logged = Vec::new();
        let mut g = Group::new("network", false);
        g.note("net_dev", "permission_denied", Some("/proc/self/net/dev: Permission denied".into()));
        crate::metadata::summarize(std::slice::from_ref(&g), &mut logged);
        let first = logged.clone();
        crate::metadata::summarize(std::slice::from_ref(&g), &mut logged); // the same details: not logged again
        assert_eq!(logged, first);
        assert_eq!(logged, [("network".to_string(), vec!["net_dev: permission_denied (/proc/self/net/dev: Permission denied)".to_string()])]);
        crate::metadata::summarize(&[Group::new("network", false)], &mut logged); // readable again: logged once, then quiet
        assert_eq!(logged, [("network".to_string(), vec![])]);
    }

    #[test]
    fn real_service_reading() {
        let mut c = crate::collect::linux::Collector::new(5.0, [true, false, false]);
        let col = c.collect().ok().unwrap();
        assert!(col.passive[0].is_some()); // the read the Sampler checks
        if std::path::Path::new(NET_DEV).exists() {
            assert!(iface_names(col.stats.get("network").unwrap()).contains(&r#""lo""#.to_string()));
        }
    }
}
