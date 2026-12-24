//! The body of each view: Overview, Resources, Network, Storage, Thermal, Power and System.

use super::attention::{fs_pct, metrics};
use super::format::{add, chars, clip, dict, g, isnum, items, list, meter, mhz, n, or, pad, pad_l, per_sec, reading, size, spread,
                    stale_text, strip, t, uptime_text, vlen, wrap, Style};
use super::spec::{col, label, level, level_of, pair, spec, tone, Limits};
use super::{MAX_ROWS, Status};
use crate::json::Value;
use crate::render::{cpu_note, energy, f, gpus, group, pad_right, per_s, process_counts, process_watts, rate_reason, s, watt_hours, PROCESS_ROWS};
use std::collections::HashMap;
fn busiest_first<'a>(interfaces: &'a [Value], traffic: &HashMap<String, f64>) -> Vec<&'a Value> {
    let busy = |i: &Value| -> f64 {
        let r = i.get("rates");
        if !t(r) { return 1.0 }
        let r = r.unwrap();
        -(traffic.get(&s(&i["name"])).copied().unwrap_or_else(|| n(&r["rx_bytes_per_s"]) + n(&r["tx_bytes_per_s"])))
    };
    let mut out: Vec<&Value> = interfaces.iter().collect();
    out.sort_by(|a, b| busy(a).partial_cmp(&busy(b)).unwrap_or(std::cmp::Ordering::Equal));
    out
}

fn core_cell(st: &Style, c: &Value, clock: bool, lim: &Limits) -> String {
    let usage = n(&c["usage"]);
    let lv = tone(level(usage, lim.get("cpu")));
    let bold = if lv.is_empty() { "" } else { "bold" };
    let freq = if t(c.get("freq")) { pad_l(&f(n(&c["freq"]) / 1e6, 0), 4) } else { "    ".into() };
    st.p(&format!("{} ", pad_l(&s(&c["id"]), 4)), &[or(lv, "muted"), bold]) + &meter(st, usage, 8, lim.get("cpu"), false, None)
        + &st.p(&format!(" {:5.1} %", usage), &[lv, bold]) + &if clock { st.p(&format!(" {}", freq), &["muted"]) } else { String::new() }
}

fn detail_widths(width: usize, items: &[&Value], columns: &[usize]) -> Vec<usize> {
    let names = 4 + items.iter().map(|i| s(&i["name"]).chars().count()).chain([6]).max().unwrap() + 2;
    let mut columns = columns.to_vec();
    while columns.len() > 1 && names + columns.iter().sum::<usize>() > width {
        columns.pop();
    }
    let first = (width as i64 - columns.iter().sum::<usize>() as i64).min(names.max(28) as i64).max(8) as usize;
    [vec![first], columns].concat()
}

pub(super) fn joined(width: usize, parts: &[String]) -> String {
    let mut line = String::new();
    for part in parts {
        if vlen(&line) + vlen(part) > width { break }
        line += part;
    }
    line
}

pub(super) struct View<'a> {
    pub(super) s: &'a Value,
    pub(super) obs: Option<&'a Value>,
    pub(super) width: usize,
    pub(super) st: &'a Style,
    pub(super) status: &'a Status,
    pub(super) lim: &'a Limits,
    pub(super) wide: bool,
    pub(super) bar: usize,
}

impl View<'_> {
    fn title(&self, name: &str, right: &str) -> String {
        let left = self.st.p(&format!("  {}", name), &["muted", "bold"]);
        if right.is_empty() || name.chars().count() + right.chars().count() + 5 > self.width { return left }
        spread(&left, &self.st.p(&format!("{} ", right), &["muted"]), self.width)
    }

    fn row(&self, widths: &[usize], cells: &[String], tones: &[&str]) -> String {
        cells.iter().zip(widths).zip(tones).enumerate().map(|(i, ((c, w), tn))| {
            let names: Vec<&str> = tn.split_whitespace().collect();
            self.st.p(&pad(&chars(c, *w), *w, i > 0), &names)
        }).collect()
    }

    fn no_rate(&self, widths: &[usize], name: &str, item: &Value) -> String {
        self.st.p(&(pad(&format!("    {}", name), widths[0], false) + &rate_reason(item.get("reason").unwrap_or(&Value::Null))), &["muted"])
    }

    fn net_row(&self, widths: &[usize], i: &Value) -> String {
        let r = i.get("rates");
        if !t(r) { return self.no_rate(widths, &s(&i["name"]), i) }
        let r = r.unwrap();
        let get = |side: &str, k: &str| dict(i.get(side)).get(k).cloned().unwrap_or(Value::Int(0));
        let (err, drop) = (add(&get("rx", "errors"), &get("tx", "errors")), add(&get("rx", "dropped"), &get("tx", "dropped")));
        let idle = !t(r.get("rx_bytes_per_s")) && !t(r.get("tx_bytes_per_s"));
        let bad = n(&get("rx", "errors")) + n(&get("tx", "errors")) != 0.0 || n(&get("rx", "dropped")) + n(&get("tx", "dropped")) != 0.0;
        self.row(widths, &[format!("    {}", s(&i["name"])), per_s(n(&r["rx_bytes_per_s"])), per_s(n(&r["tx_bytes_per_s"])),
                           format!("{} · {}", per_sec(n(&r["rx_packets_per_s"])), per_sec(n(&r["tx_packets_per_s"]))), format!("{} · {}", err, drop)],
                 &if idle { ["muted"; 5] } else { ["", "", "", "muted", if bad { "warn" } else { "muted" }] })
    }

    fn disk_rows(&self, widths: &[usize], disks: &[Value]) -> Vec<String> {
        let mut out = Vec::new();
        for d in disks.iter().take(MAX_ROWS) {
            let r = d.get("rates");
            if !t(r) {
                out.push(self.no_rate(widths, &s(&d["name"]), d));
                continue;
            }
            let r = r.unwrap();
            let idle = !t(r.get("read_bytes_per_s")) && !t(r.get("write_bytes_per_s"));
            out.push(self.row(widths, &[format!("    {}", s(&d["name"])), per_s(n(&r["read_bytes_per_s"])), per_s(n(&r["write_bytes_per_s"])),
                                        format!("{} · {}", per_sec(n(&r["reads_per_s"])), per_sec(n(&r["writes_per_s"]))),
                                        format!("{} %", f(100.0 * n(&r["io_time_ratio"]), 1))],
                              &if idle { ["muted"; 5] } else { ["", "", "", "muted", ""] }));
        }
        if disks.len() > MAX_ROWS {
            out.push(self.st.p(&format!("    +{} more disks (all in /api/stats)", disks.len() - MAX_ROWS), &["muted"]));
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn meter_row(&self, label: &str, pct: Option<f64>, limits: Option<(f64, f64)>, detail: &str, label_w: usize, indent: usize, unit: &str) -> String {
        let head = self.st.p(&format!("{}{}", " ".repeat(indent), pad_right(label, label_w)), &["muted"]);
        let Some(pct) = pct else { return head + &self.st.p("unavailable", &["muted"]) };
        let lv = if limits.is_some() { level(pct, limits) } else { "ok" };
        clip(self.st, &(head + &reading(self.st, pct, unit, lv) + " " + &meter(self.st, pct, self.bar, limits, true, None)
                        + &if detail.is_empty() { String::new() } else { self.st.p(&format!("  {}", detail), &["muted"]) }), self.width)
    }

    fn meter4(&self, label: &str, pct: Option<f64>, limits: Option<(f64, f64)>, detail: &str) -> String {
        self.meter_row(label, pct, limits, detail, 6, 4, "%")
    }

    fn empty(&self, text: &str) -> Vec<String> {
        vec![self.st.p(&format!("  {}", text), &["muted"])]
    }
}

fn usage_of(x: &Value) -> Option<f64> {
    x.get("usage").filter(|u| !u.is_null()).map(n)
}

pub(super) fn body_overview(v: &View) -> Vec<String> {
    let (st, width) = (v.st, v.width);
    let mut body = Vec::new();
    let cpus: Vec<&Value> = list(v.s.get("cpu")).iter().filter(|c| c.get("usage").is_some_and(isnum)).collect();
    for m in metrics(v.s, v.lim) {
        if m.label == "NPU" { continue }
        let detail = if m.label == label("cpu") && !cpus.is_empty() {
            let mut busy = cpus[0];
            for c in &cpus[1..] {
                if n(&c["usage"]) > n(&busy["usage"]) { busy = c }
            }
            let lv = tone(level(n(&busy["usage"]), m.limits));
            let more = cpus.iter().filter(|c| !std::ptr::eq(**c, busy) && level(n(&c["usage"]), m.limits) != "ok").count();
            st.p(&format!("max CPU{} {} %", s(&busy["id"]), f(n(&busy["usage"]), 1)), &[or(lv, "muted"), if lv.is_empty() { "" } else { "bold" }])
                + &if more > 0 { st.p(&format!("  +{} {}{} %", more, st.ge, g(m.limits.map_or(0.0, |l| l.0))), &["muted"]) } else { String::new() }
        } else {
            st.p(&m.detail, &["muted"])
        };
        body.push(match m.value {
            None => v.meter_row(&m.label, None, m.limits, "", 6, 2, m.unit),
            Some(value) => clip(st, &(st.p(&format!("  {}", pad_right(&m.label, 6)), &["muted"]) + &reading(st, value, m.unit, level(value, m.limits))
                                      + " " + &meter(st, value, v.bar, m.limits, true, None) + "  " + &detail), width),
        });
    }
    let note = cpu_note(v.s).unwrap_or_default();
    if !note.is_empty() {
        body.push(st.p(&format!("  {}", note), &["muted"]));
    }
    body.push(String::new());

    let net = dict(v.s.get("network"));
    let ifaces: Vec<&Value> = busiest_first(list(net.get("interfaces")), &v.status.traffic).into_iter()
        .filter(|i| !matches!(i.get("name"), Some(Value::Str(x)) if x == "lo")).collect();
    if !ifaces.is_empty() {
        let block = |i: &Value| -> String {
            let r = i.get("rates");
            if !t(r) { return st.p(&format!("{} {}", s(&i["name"]), rate_reason(i.get("reason").unwrap_or(&Value::Null))), &["muted"]) }
            let r = r.unwrap();
            let idle = !t(r.get("rx_bytes_per_s")) && !t(r.get("tx_bytes_per_s"));
            let text = format!("{} ", s(&i["name"])) + &st.p(st.darr, &["muted"]) + &pad(&per_s(n(&r["rx_bytes_per_s"])), 11, true)
                + "  " + &st.p(st.uarr, &["muted"]) + &pad(&per_s(n(&r["tx_bytes_per_s"])), 11, true);
            if idle { st.p(&strip(&text), &["muted", "dim"]) } else { text }
        };
        let (mut line, mut shown) = (st.p("  NET   ", &["muted"]), 0);
        for i in &ifaces {
            let rest = ifaces.len() - shown - 1;
            let candidate = line.clone() + if shown > 0 { "    " } else { "" } + &block(i);
            if shown > 0 && vlen(&candidate) + if rest > 0 { format!("   +{}", rest).len() } else { 0 } > width { break }
            line = candidate;
            shown += 1;
        }
        if shown < ifaces.len() {
            line += &st.p(&format!("   +{}", ifaces.len() - shown), &["muted"]);
        }
        body.push(clip(st, &line, width));
    }
    body
}

pub(super) fn body_resources(v: &View) -> Vec<String> {
    let (s_, st) = (v.s, v.st);
    let mut body = Vec::new();
    let cpus = list(s_.get("cpu"));
    if !cpus.is_empty() {
        let mut clocks: Vec<&Value> = Vec::new();
        for c in cpus {
            let fq = c.get("freq").unwrap_or(&Value::Null);
            if !clocks.iter().any(|x| x == &fq || isnum(x) && isnum(fq) && n(x) == n(fq)) { clocks.push(fq) }
        }
        let same = clocks.len() == 1 && !clocks[0].is_null() && !(isnum(clocks[0]) && n(clocks[0]) == 0.0);
        body.push(v.title("CPU CORES", &if same { format!("{} measured · all at {}", cpus.len(), mhz(Some(clocks[0]))) }
                                         else { format!("%  ·  MHz  ·  {} measured", cpus.len()) }));
        let cells: Vec<String> = cpus.iter().map(|c| core_cell(st, c, !same, v.lim)).collect();
        let cols = ((v.width as i64 + 3).div_euclid(if same { 23 } else { 28 })).max(1) as usize;
        body.extend(cells.chunks(cols).map(|row| row.join("   ")));
    }
    let note = cpu_note(s_).unwrap_or_default();
    if !note.is_empty() {
        body.push(st.p(&format!("  {}", note), &["muted"]));
    }
    let (cards, npu) = (gpus(s_), s_.get("npu"));
    if !cards.is_empty() || t(npu) {
        body.extend([String::new(), v.title("ACCELERATORS", "")]);
        for (label, g) in &cards {
            let clocks = if t(g.get("freq")) && t(g.get("max_freq")) { format!("{} / {}", f(n(&g["freq"]) / 1e6, 0), mhz(g.get("max_freq"))) }
                         else { mhz(g.get("freq")) };
            let name = if cards.len() > 1 { ["name", "driver"].iter().find_map(|k| g.get(k).filter(|x| t(Some(x)))).map(s) } else { None };
            let detail = [Some(clocks).filter(|c| !c.is_empty()), name].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            body.push(v.meter4(label, usage_of(g), v.lim.get("gpu"), &detail));
            if let (Some(used), Some(total)) = (g.get("memory_used").filter(|x| isnum(x)), g.get("memory_total").filter(|x| t(Some(x)))) {
                // no levels: a program that fills the GPU's memory is not by itself a problem
                body.push(v.meter4(" MEM", Some(100.0 * n(used) / n(total)), None, &format!("{} / {}", size(n(used)), size(n(total)))));
            }
        }
        if t(npu) {
            let x = npu.unwrap();
            body.push(v.meter4("NPU", usage_of(x), None, &mhz(x.get("freq"))));
        }
    }
    let m = &s_["memory"];
    body.extend([String::new(), v.title("MEMORY", "")]);
    let (used, total) = (n(&m["used"]), n(&m["total"]));
    body.push(v.meter4("RAM", t(m.get("total")).then(|| 100.0 * used / total), v.lim.get("memory"),
                       &format!("{} / {} · {} free", size(used), size(total), size(total - used))));
    if t(m.get("swap_total")) {
        let (su, stt) = (n(&m["swap_used"]), n(&m["swap_total"]));
        body.push(v.meter4("SWAP", Some(100.0 * su / stt), v.lim.get("memory"), &format!("{} / {}", size(su), size(stt))));
    }
    let res = items(dict(s_.get("pressure")).get("resources"));
    if !res.is_empty() {
        body.extend([String::new(), v.title("RESOURCE PRESSURE", "some / full · avg10, time stalled")]);
        for (name, r) in res {
            let full = if t(r.get("full")) { format!(" / {}", f(n(&r["full"]["avg10"]), 1)) } else { String::new() };
            body.push(st.p(&format!("    {}", pad_right(name, 10)), &["muted"]) + &format!("{}{} %", f(n(&r["some"]["avg10"]), 1), full));
        }
    }
    body.extend(processes(v));
    body
}

/// The processes observation ([processes] enabled), in the server's order: by CPU, then by memory.
fn processes(v: &View) -> Vec<String> {
    let Some((data, o)) = group(v.obs, "processes") else { return vec![] };
    let rows: Vec<&Value> = list(data.get("processes")).iter().collect();
    if rows.is_empty() { return vec![] }
    let shown = &rows[..rows.len().min(PROCESS_ROWS)];
    let estimate = t(data.get("power_estimate"));
    let mut columns = vec![(10, "CPU"), (9, "RAM")];
    if estimate { columns.push((10, "EST. W")) }
    columns.push((9, "PID"));
    let widths = detail_widths(v.width, shown, &columns.iter().map(|(w, _)| *w).collect::<Vec<_>>());
    let stale = stale_text(Some(o));
    let right = [Some(process_counts(data)), Some("% of one core".into()), Some(stale).filter(|x| !x.is_empty())];
    let head: Vec<String> = std::iter::once(String::new()).chain(columns.iter().map(|(_, c)| c.to_string())).collect();
    let mut out = vec![String::new(), v.title("PROCESSES", &right.into_iter().flatten().collect::<Vec<_>>().join(" · ")),
                       v.row(&widths, &head, &["muted"; 5])];
    for p in shown {
        let cpu = p.get("cpu_percent").filter(|c| isnum(c)).map_or("n/a".into(), |c| format!("{} %", f(n(c), 1)));
        let mut cells = vec![format!("    {}", s(&p["name"])), cpu, size(n(&p["rss_bytes"]))];
        if estimate { cells.push(process_watts(data, p.get("pid")).map_or("n/a".into(), |w| f(w, 2))) }
        cells.push(s(&p["pid"]));
        out.push(v.row(&widths, &cells, &["", "", "", "muted", "muted"]));
    }
    if rows.len() > shown.len() {
        out.push(v.st.p(&format!("    +{} more processes (all in /api/observations)", rows.len() - shown.len()), &["muted"]));
    }
    out
}

fn wifi_signal(i: &Value) -> (String, Vec<String>) {
    let val = |k: &str| i.get(k).filter(|v| !v.is_null());
    let signal = if let Some(d) = val("signal_dbm") { format!("{} dBm", s(d)) }
                 else if let Some(r) = val("signal_raw") { format!("signal {} (unit not reported)", s(r)) } else { "signal n/a".into() };
    let extra = [val("link_quality").map(|q| format!("link quality {}", s(q))), val("noise_dbm").map(|x| format!("noise {} dBm", s(x)))];
    (signal, extra.into_iter().flatten().collect())
}

fn target_text(tg: &Value) -> String {
    let address = s(&tg["address"]);
    if address.contains(':') { format!("[{}]:{}", address, s(&tg["port"])) } else { format!("{}:{}", address, s(&tg["port"])) }
}

pub(super) fn body_network(v: &View) -> Vec<String> {
    let st = v.st;
    let net = dict(v.s.get("network"));
    let mut ifaces: Vec<&Value> = list(net.get("interfaces")).iter().collect();
    ifaces.sort_by_key(|i| matches!(i.get("name"), Some(Value::Str(x)) if x == "lo"));
    let (wifi, probe) = (group(v.obs, "wifi"), group(v.obs, "probe"));
    let wlans = wifi.map_or(&[][..], |(d, _)| list(d.get("interfaces")));
    let targets = probe.map_or(&[][..], |(d, _)| list(d.get("targets")));
    if ifaces.is_empty() && wlans.is_empty() && targets.is_empty() {
        return v.empty("No interface, Wi-Fi or TCP connect readings · they appear here when collected");
    }
    let mut body = Vec::new();
    if !ifaces.is_empty() {
        let shown = &ifaces[..ifaces.len().min(MAX_ROWS)];
        let widths = detail_widths(v.width, shown, &[13, 13, 17, 12]);
        body.push(v.row(&widths, &["  INTERFACES".into(), col("rx"), col("tx"), col("packets"), col("errors")],
                        &["muted bold", "muted", "muted", "muted", "muted"]));
        body.extend(shown.iter().map(|i| v.net_row(&widths, i)));
        if ifaces.len() > shown.len() {
            body.push(st.p(&format!("    +{} more interfaces (all in /api/stats)", ifaces.len() - shown.len()), &["muted"]));
        }
        body.push(st.p(&pad("this netns · err/drop = totals", v.width.min(widths.iter().sum::<usize>().max(32)), true), &["muted"]));
    }
    if !wlans.is_empty() {
        body.extend([String::new(), v.title("WI-FI", &stale_text(wifi.map(|(_, o)| o)))]);
        let names = wlans.iter().map(|i| s(&i["name"]).chars().count()).max().unwrap_or(0);
        for i in wlans {
            let name = format!("    {}  ", pad_right(&s(&i["name"]), names));
            if i.get("connected") != Some(&Value::Bool(true)) {
                let state = if i.get("connected") == Some(&Value::Bool(false)) { "not connected".to_string() }
                            else { i.get("connection_state").map_or("unknown".into(), s) };
                body.push(st.p(&(name + &state), &["muted"]));
                continue;
            }
            let (signal, extra) = wifi_signal(i);
            let extra: Vec<String> = extra.iter().map(|e| st.p(&format!("   {}", e), &["muted"])).collect();
            let dbm = i.get("signal_dbm").filter(|d| !d.is_null());
            let Some(dbm) = dbm.map(n) else {
                body.push(joined(v.width, &[vec![st.p(&name, &["muted"]), signal], extra].concat()));
                continue;
            };
            let lv = level_of(v.lim, "wifi", dbm);
            let (weak, strong) = pair(&spec()["scales"]["wifi_dbm"]).unwrap();
            body.push(joined(v.width, &[vec![st.p(&name, &["muted"]), st.p(&pad(&signal, 9, false), &[tone(lv), "bold"]),
                                             " ".to_string() + &meter(st, 100.0 * (dbm - weak) / (strong - weak), if v.wide { 20 } else { 11 }, None, false, Some(lv))],
                                        extra].concat()));
        }
    }
    if !targets.is_empty() {
        body.extend([String::new(), v.title("TCP CONNECT", &stale_text(probe.map(|(_, o)| o)))]);
        let where_w = targets.iter().map(|tg| target_text(tg).chars().count()).max().unwrap() + 2;
        for tg in targets {
            let ms = tg.get("connect_ms").filter(|m| !m.is_null());
            let now = ms.map_or_else(|| s(tg.get("reason").unwrap_or(&Value::Null)), |m| format!("{} ms", f(n(m), 1)));
            body.push(joined(v.width, &[st.p(&pad(&format!("    {}", target_text(tg)), 4 + where_w, false), &["muted"]), pad(&now, 10, true),
                                        st.p(&format!("   failed {}/{} recent", s(&tg["failures"]), s(&tg["attempts"])),
                                             &[if t(tg.get("failures")) { "warn" } else { "muted" }])]));
        }
    }
    body
}

pub(super) fn body_storage(v: &View) -> Vec<String> {
    let st = v.st;
    let storage = group(v.obs, "storage");
    let disks = list(dict(v.s.get("disk_io")).get("disks"));
    let data = storage.map(|(d, _)| d);
    let fss = data.map_or(&[][..], |d| list(d.get("filesystems")));
    let parts = data.map_or(&[][..], |d| list(d.get("partitions")));
    if fss.is_empty() && parts.is_empty() && disks.is_empty() {
        return v.empty("No filesystem or disk I/O readings · they appear here when collected");
    }
    let mut body = Vec::new();
    let first = |fs: &Value| list(fs.get("mount_points")).first().cloned().unwrap_or_default();
    if !fss.is_empty() {
        body.push(v.title("FILESYSTEMS", &stale_text(storage.map(|(_, o)| o))));
        let path_w = fss.iter().map(|fs| s(&first(fs)["path"]).chars().count()).max().unwrap() + 2;
        let caps: Vec<usize> = fss.iter().filter(|fs| !fs["total_bytes"].is_null())
            .map(|fs| format!("{} / {}", size(n(&fs["used_bytes"])), size(n(&fs["total_bytes"]))).chars().count()).collect();
        let cap_w = caps.into_iter().max().unwrap_or(0);
        let bw = (if v.wide { 20 } else { 11 }).min((v.width as i64 - 20 - path_w as i64).max(6) as usize);
        for fs in fss {
            let m = list(fs.get("mount_points"));
            let m0 = first(fs);
            let where_ = pad(&s(&m0["path"]), path_w, false) + if t(m0.get("read_only")) { "(ro) " } else { "" };
            let more = if m.len() > 1 { st.p(&format!("+{} ", m.len() - 1), &["muted"]) } else { String::new() };
            let dev_name = if t(fs.get("device")) { s(&fs["device"]) } else { format!("{}:{}", s(&fs["major"]), s(&fs["minor"])) };
            let dev = st.p(&format!("   {} {}", s(&fs["fstype"]), dev_name), &["muted"]);
            let Some(pct) = fs_pct(fs) else {
                body.push(joined(v.width, &[st.p(&format!("    {}", where_), &["muted"]), more, st.p("capacity unknown", &["muted"]), dev]));
                continue;
            };
            let lim = v.lim.get("filesystem");
            body.push(joined(v.width, &[st.p(&format!("    {}", where_), &["muted"]), more, meter(st, pct, bw, lim, true, None),
                                        st.p(&pad(&format!("{} %", f(pct, 0)), 7, true), &[tone(level(pct, lim))]),
                                        format!("   {}", pad(&format!("{} / {}", size(n(&fs["used_bytes"])), size(n(&fs["total_bytes"]))), cap_w, false)),
                                        st.p(&format!("   {} free", size(n(&fs["available_bytes"]))), &["muted"]), dev]));
        }
    }
    if !parts.is_empty() {
        let mut by_disk: Vec<(String, Vec<&Value>)> = Vec::new();
        for p in parts {
            let d = s(&p["disk"]);
            match by_disk.iter_mut().find(|(k, _)| *k == d) { Some(x) => x.1.push(p), None => by_disk.push((d, vec![p])) }
        }
        body.extend([String::new(), v.title("PARTITIONS", "")]);
        for (disk, items) in by_disk {
            let mounted = items.iter().filter(|p| t(p.get("mount_points"))).count();
            body.push(st.p(&format!("    {}", pad_right(&disk, 12)), &["muted"])
                      + &format!("{} partition{}, {} mounted", items.len(), if items.len() != 1 { "s" } else { "" }, mounted));
        }
    }
    if !disks.is_empty() {
        let all: Vec<&Value> = disks.iter().collect();
        let widths = detail_widths(v.width, &all, &[13, 13, 17, 12]);
        body.extend([String::new(), v.row(&widths, &["  DISK I/O".into(), col("read"), col("write"), col("ops"), col("io_time")],
                                          &["muted bold", "muted", "muted", "muted", "muted"])]);
        body.extend(v.disk_rows(&widths, disks));
        body.push(st.p(&pad("I/O time = share of window with I/O in flight", v.width.min(widths.iter().sum::<usize>().max(46)), true), &["muted"]));
    }
    body
}

pub(super) fn body_thermal(v: &View) -> Vec<String> {
    let st = v.st;
    let temps: Vec<(&String, f64)> = items(v.s.get("temperature")).iter().filter(|(_, x)| isnum(x)).map(|(k, x)| (k, n(x))).collect();
    let limits = v.lim.temp();
    if temps.is_empty() {
        return v.empty("No temperature readings · this board reports none");
    }
    let mut body = vec![v.title("TEMPERATURE", &limits.map_or("0-100 °C".into(), |(w, c)| format!("0-100 °C · warning {} · critical {}", g(w), g(c))))];
    let name_w = temps.iter().map(|(k, _)| k.chars().count()).max().unwrap() + 2;
    let bw = 20.min((v.width as i64 - 13 - name_w as i64).max(6) as usize);
    for (k, x) in temps {
        let lv = tone(level(x, limits));
        body.push(clip(st, &(st.p(&format!("    {}", pad_right(k, name_w)), &[or(lv, "muted"), if lv.is_empty() { "" } else { "bold" }])
                             + &reading(st, x, "°C", level(x, limits)) + " " + &meter(st, x, bw, limits, true, None)), v.width));
    }
    body
}

fn battery_readings(b: &Value) -> Vec<String> {
    let val = |k: &str| b.get(k).filter(|v| !v.is_null());
    let either = |a: &str, c: &str| b.get(a).filter(|v| t(Some(v))).or_else(|| b.get(c).filter(|v| t(Some(v))));
    let (full, design) = (either("charge_full_uah", "energy_full_uwh"), either("charge_full_design_uah", "energy_full_design_uwh"));
    let parts = [b.get("status").filter(|v| t(Some(v))).map(s),
                 val("voltage_uv").map(|x| format!("{} V", f(n(x) / 1e6, 2))),
                 val("current_ua").map(|x| format!("{:+.2} A", n(x) / 1e6)),
                 val("power_uw").map(|x| format!("{} W", f(n(x) / 1e6, 2))),
                 val("cycle_count").map(|x| format!("{} cycles", s(x))),
                 val("temp_c").map(|x| format!("{} °C", f(n(x), 1))),
                 full.zip(design).map(|(a, d)| format!("{} % of design", f(n(a) * 100.0 / n(d), 0)))];
    parts.into_iter().flatten().filter(|p| !p.is_empty()).collect()
}

pub(super) fn body_power(v: &View) -> Vec<String> {
    let st = v.st;
    let power = items(v.s.get("power"));
    let fans = list(v.s.get("fans"));
    let battery = group(v.obs, "battery");
    let cells = battery.map_or(&[][..], |(d, _)| list(d.get("batteries")));
    let supplies = battery.map_or(&[][..], |(d, _)| list(d.get("external")));
    let cards: Vec<(String, &Value)> = gpus(v.s).into_iter().filter(|(_, g)| g.get("power").is_some_and(isnum)).collect();
    if power.is_empty() && cards.is_empty() && fans.is_empty() && cells.is_empty() && supplies.is_empty() {
        return v.empty("No power rail, fan or battery readings · this board reports none");
    }
    let mode = if t(v.s.get("power_mode")) { format!("mode {}", s(&v.s["power_mode"])) } else { String::new() };
    let mut body = Vec::new();
    // the running totals (Wh) beside the watts, since the service started reading each value
    let used = |e: Option<String>| e.map_or(String::new(), |e| st.p(&pad(&e, 12, true), &["muted"]));
    let totals = v.s.get("energy");
    if !power.is_empty() {
        body.push(v.title("POWER RAILS", &mode));
        // only `input` readings add up (power_scope, docs/reference/api.md): a component rail is inside one; where
        // no reading's scope is known the rails are summed as before; a server older than power_scope gets a
        // Jetson's input rail by name (#246)
        let scope_of = |k: &str| match v.s.get("power_scope") {
            Some(Value::Obj(m)) => m.iter().find(|(x, _)| x == k).and_then(|(_, v)| match v { Value::Str(x) => Some(x.clone()), _ => None }),
            _ => ["VDD_IN", "POM_5V_IN"].iter().any(|r| k == *r || k.starts_with(&format!("{r} ("))).then(|| "input".to_string()),
        };
        let inputs: Vec<&(String, Value)> = power.iter().filter(|(k, _)| scope_of(k).as_deref() == Some("input")).collect();
        let known = power.iter().any(|(k, _)| scope_of(k).is_some());
        let total = match () {
            _ if power.len() < 2 => None,
            _ if !inputs.is_empty() => Some(("total input", inputs)),
            _ if known => None,
            _ => Some(("sum of rails", power.iter().collect())),
        };
        let name_w = power.iter().map(|(k, _)| k.chars().count()).chain(["sum of rails".len()]).max().unwrap() + 2;
        for (k, p) in power {
            body.push(st.p(&format!("    {}", pad_right(k, name_w)), &["muted"]) + &format!("{:6.2} W", n(p))
                      + &used(energy(totals.and_then(|e| e.get(k)))));
        }
        if let Some((label, rails)) = total {
            let watts: f64 = rails.iter().map(|(_, p)| n(p)).sum();
            let joules: Option<f64> = rails.iter().map(|(k, _)| totals.and_then(|e| e.get(k)).and_then(|e| e.get("joules")).map(n)).sum();
            body.push(st.p(&format!("    {}", st.rule.repeat(name_w + 8)), &["muted"]));
            body.push(st.p(&format!("    {}", pad_right(label, name_w)), &["muted"]) + &st.p(&format!("{:6.2} W", watts), &["bold"])
                      + &used(joules.map(watt_hours)));
        }
    }
    if !cards.is_empty() { // beside the rails, not added to them: whether an input includes the GPU is not known
        if !body.is_empty() { body.push(String::new()) }
        body.push(v.title("GPU POWER", if power.is_empty() { &mode } else { "" }));
        for (label, g) in &cards {
            let limit = g.get("power_limit").filter(|x| isnum(x)).map_or(String::new(), |l| st.p(&format!("  of {} W", f(n(l), 0)), &["muted"]));
            body.push(clip(st, &(st.p(&format!("    {}", pad_right(label, 6)), &["muted"]) + &format!("{:6.2} W", n(&g["power"])) + &limit
                                 + &used(energy(g.get("energy")))), v.width));
        }
    }
    if !fans.is_empty() {
        if !body.is_empty() { body.push(String::new()) }
        body.push(v.title("FANS", if power.is_empty() && cards.is_empty() { &mode } else { "" }));
        let name_w = fans.iter().map(|fan| s(&fan["name"]).chars().count()).max().unwrap() + 2;
        for fan in fans {
            let rpm = fan.get("rpm").filter(|r| !r.is_null());
            let head = st.p(&format!("    {}", pad_right(&s(&fan["name"]), name_w)), &["muted"]);
            match fan.get("percent").filter(|p| !p.is_null()) {
                Some(pct) => body.push(clip(st, &(head + &st.p(&format!("{:3.0} %  ", n(pct)), &["bold"]) + &meter(st, n(pct), v.bar, None, true, None)
                                                  + &rpm.map_or(String::new(), |r| st.p(&format!("  {} rpm", s(r)), &["muted"]))), v.width)),
                None => body.push(head + &rpm.map_or("n/a".into(), |r| format!("{} rpm", s(r)))),
            }
        }
    }
    if !cells.is_empty() || !supplies.is_empty() {
        if !body.is_empty() { body.push(String::new()) }
        body.push(v.title("BATTERY", &stale_text(battery.map(|(_, o)| o))));
        let name_w = cells.iter().map(|b| s(&b["name"]).chars().count()).chain([0]).max().unwrap() + 2;
        for b in cells {
            let name = st.p(&format!("    {}", pad_right(&s(&b["name"]), name_w)), &["muted"]);
            if b.get("present") == Some(&Value::Bool(false)) {
                body.push(name + "not present");
                continue;
            }
            let pct = b.get("percent").filter(|p| !p.is_null());
            let charge = match pct { Some(p) => format!("{} %", s(p)), None => b.get("capacity_level").filter(|c| t(Some(c))).map_or("charge n/a".into(), s) };
            let detail = battery_readings(b).join(" · ");
            let lv = pct.map_or("ok", |p| level_of(v.lim, "battery", n(p)));
            let head = vec![name, st.p(&pad(&charge, 7, false), &[or(tone(lv), "bold"), if tone(lv).is_empty() { "" } else { "bold" }])];
            let bw = (if v.wide { 14 } else { 8 }).min((v.width as i64 - 10 - name_w as i64 - vlen(&charge) as i64 - vlen(&detail) as i64).max(6) as usize);
            let bar: Vec<String> = pct.map(|p| "  ".to_string() + &meter(st, n(p), bw, v.lim.get("battery"), true, Some(lv))).into_iter().collect();
            let inline = vlen(&head.concat()) + vlen(&detail) + 2 <= v.width;
            let shown_detail = if !detail.is_empty() && inline { vec![st.p(&detail, &["muted"])] } else { vec![] };
            body.push(joined(v.width, &[head, shown_detail, bar].concat()));
            if !detail.is_empty() && !inline {
                for part in wrap(&detail, 12.max(v.width as i64 - 6) as usize) {
                    body.push(st.p(&format!("      {}", part), &["muted"]));
                }
            }
        }
        if !supplies.is_empty() {
            let sup_w = supplies.iter().map(|e| s(&e["name"]).chars().count()).max().unwrap() + 2;
            for e in supplies {
                let online = e.get("online").unwrap_or(&Value::Null);
                let state = if t(Some(online)) { "on" } else if *online == Value::Bool(false) { "off" } else { "n/a" };
                body.push(joined(v.width, &[st.p(&format!("    {}", pad_right(&s(&e["name"]), sup_w)), &["muted"]), state.into(),
                                            st.p(&format!("   {} power", s(&e["type"])), &["muted"])]));
            }
        }
    }
    body
}

const SYSTEM_ROWS: [(&str, &str); 5] = [("os", "OS"), ("kernel", "Kernel"), ("arch", "Architecture"), ("hostname", "Hostname"), ("l4t", "L4T")];

pub(super) fn body_system(v: &View) -> Vec<String> {
    let st = v.st;
    let system = items(v.s.get("system"));
    let get = |k: &str| system.iter().find(|(x, _)| x == k).map(|(_, v)| v);
    let mut rows: Vec<(String, String)> = vec![("Model".into(), s(&v.s["model"])), ("Platform".into(), s(&v.s["platform"])),
                                               ("Uptime".into(), uptime_text(&v.s["uptime"]))];
    rows.extend(SYSTEM_ROWS.iter().filter(|(k, _)| t(get(k))).map(|(k, label)| (label.to_string(), s(get(k).unwrap()))));
    rows.extend(system.iter().filter(|(k, x)| t(Some(x)) && !SYSTEM_ROWS.iter().any(|(r, _)| r == k)).map(|(k, x)| (k.clone(), s(x))));
    let own = [("Version".to_string(), crate::version().to_string()),
               ("Service".to_string(), format!("{} · every {} s", v.status.addr, g(v.status.interval)))];
    let label_w = rows.iter().chain(own.iter()).map(|(l, _)| l.chars().count()).max().unwrap() + 3;
    let line = |(l, x): &(String, String)| st.p(&format!("  {}", pad_right(l, label_w)), &["muted"]) + x;
    rows.iter().map(line).chain([String::new(), v.title("PLATMON", "")]).chain(own.iter().map(line)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    // Kept from what tests/frontends/test_cli_screen.py checked of cli.py's busiest_first() when cli.py was removed;
    // that file still checks the screens, through the binary's --screen-script.

    #[test]
    fn busiest_interfaces_first() {
        let rate = |name: &str, rx: f64, tx: f64| parse(&format!(r#"{{"name": "{name}", "rates": {{"rx_bytes_per_s": {rx}, "tx_bytes_per_s": {tx},
            "rx_packets_per_s": 0, "tx_packets_per_s": 0}}}}"#)).unwrap();
        let items = [rate("br0", 0.0, 0.0), parse(r#"{"name": "wlan1", "rates": null, "reason": "warmup"}"#).unwrap(),
                     rate("eth0", 10.0, 5.0), rate("can0", 0.0, 0.0)];
        let order: Vec<String> = busiest_first(&items, &HashMap::new()).into_iter().map(|i| s(&i["name"])).collect();
        assert_eq!(order, ["eth0", "br0", "can0", "wlan1"]);
    }
}
