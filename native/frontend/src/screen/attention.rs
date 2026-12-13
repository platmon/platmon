//! The readings shown first and the Needs attention list, which the tray reads too.

use super::format::{isnum, items, list, mhz, n, size, t};
use super::spec::{label, level, level_of, Limits};
use crate::json::Value;
use crate::render::{f, group, s};
pub struct Metric {
    pub label: String,
    pub value: Option<f64>,
    pub unit: &'static str,
    pub(super) limits: Option<(f64, f64)>,
    pub(super) detail: String,
}

fn hottest_first(st: &Value) -> Vec<(String, f64)> {
    let mut temps: Vec<(String, f64)> = items(st.get("temperature")).iter().filter(|(_, v)| isnum(v)).map(|(k, v)| (k.clone(), n(v))).collect();
    temps.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    temps
}

/// The web Overview's readings.
pub fn metrics(st: &Value, lim: &Limits) -> Vec<Metric> {
    let cpus: Vec<f64> = list(st.get("cpu")).iter().filter(|c| c.get("usage").is_some_and(isnum)).map(|c| n(&c["usage"])).collect();
    let (m, d, gpu, npu) = (&st["memory"], &st["disk"], st.get("gpu"), st.get("npu"));
    let pct = |used: &Value, total: &Value| t(Some(total)).then(|| 100.0 * n(used) / n(total));
    let usage = |x: &Value| x.get("usage").filter(|u| isnum(u)).map(n);
    let mut out = vec![
        Metric { label: label("cpu"), value: (!cpus.is_empty()).then(|| cpus.iter().sum::<f64>() / cpus.len() as f64), unit: "%",
                 limits: lim.get("cpu"), detail: format!("mean of {} cores", cpus.len()) },
        Metric { label: label("memory"), value: pct(&m["used"], &m["total"]), unit: "%", limits: lim.get("memory"),
                 detail: format!("{} / {}", size(n(&m["used"])), size(n(&m["total"]))) }];
    if t(gpu) {
        let g = gpu.unwrap();
        out.push(Metric { label: label("gpu"), value: usage(g), unit: "%", limits: lim.get("gpu"), detail: mhz(g.get("freq")) });
    }
    if t(npu) {
        let x = npu.unwrap();
        out.push(Metric { label: "NPU".into(), value: usage(x), unit: "%", limits: None, detail: mhz(x.get("freq")) });
    }
    out.push(Metric { label: label("filesystem"), value: pct(&d["used"], &d["total"]), unit: "%", limits: lim.get("filesystem"),
                      detail: format!("{} / {}", size(n(&d["used"])), size(n(&d["total"]))) });
    let temps = hottest_first(st);
    if let Some((name, v)) = temps.first() {
        out.push(Metric { label: label("temperature"), value: Some(*v), unit: "°C", limits: lim.temp(),
                          detail: format!("{} · hottest of {}", name, temps.len()) });
    }
    out
}

pub(super) fn fs_pct(fs: &Value) -> Option<f64> {
    t(fs.get("total_bytes")).then(|| 100.0 * n(&fs["used_bytes"]) / n(&fs["total_bytes"]))
}

/// (data, observation) of a current (not stale) observation group.
fn current<'a>(obs: Option<&'a Value>, name: &str) -> Option<&'a Value> {
    group(obs, name).filter(|(_, o)| t(Some(o)) && !t(o.get("stale"))).map(|(d, _)| d)
}

/// attention(s, obs, views=True): (name, value, level, view) of the readings at their warning level or
/// worse, critical first.
pub fn attention(st: &Value, obs: Option<&Value>, lim: &Limits) -> Vec<(String, String, &'static str, &'static str)> {
    let disk = label("filesystem");
    let mut out = Vec::new();
    for m in metrics(st, lim) {
        let Some(v) = m.value else { continue };
        if m.label == label("temperature") { continue }
        let view = if m.label == disk { "storage" } else { "resources" };
        out.push((if m.label == disk { "/".to_string() } else { m.label.clone() }, format!("{} {}", f(v, 1), m.unit), level(v, m.limits), view));
    }
    for (k, v) in hottest_first(st) {
        out.push((k, format!("{} °C", f(v, 1)), level(v, lim.temp()), "thermal"));
    }
    for fs in current(obs, "storage").map_or(&[][..], |d| list(d.get("filesystems").filter(|v| t(Some(v))))) {
        let mps = list(fs.get("mount_points"));
        if let Some(pct) = fs_pct(fs) {
            if !mps.iter().any(|p| matches!(p.get("path"), Some(Value::Str(x)) if x == "/")) {
                out.push((s(&mps.first().unwrap_or(&Value::Null)["path"]), format!("{} %", f(pct, 0)), level(pct, lim.get("filesystem")), "storage"));
            }
        }
    }
    for b in current(obs, "battery").map_or(&[][..], |d| list(d.get("batteries").filter(|v| t(Some(v))))) {
        if b.get("present") != Some(&Value::Bool(false)) && b.get("percent").is_some_and(isnum) {
            out.push((s(&b["name"]), format!("{} %", s(&b["percent"])), level_of(lim, "battery", n(&b["percent"])), "power"));
        }
    }
    for i in current(obs, "wifi").map_or(&[][..], |d| list(d.get("interfaces").filter(|v| t(Some(v))))) {
        if i.get("connected") == Some(&Value::Bool(true)) && i.get("signal_dbm").is_some_and(isnum) {
            out.push((s(&i["name"]), format!("{} dBm", s(&i["signal_dbm"])), level_of(lim, "wifi", n(&i["signal_dbm"])), "network"));
        }
    }
    out.retain(|a| a.2 != "ok");
    out.sort_by_key(|a| a.2 != "crit");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    // Kept from what tests/frontends/test_cli_screen.py checked of cli.py's attention() and use_levels() when
    // cli.py was removed; that file still checks the screens, through the binary's --screen-script.

    const FULL: &str = r#"{"platform": "Jetson Orin", "model": "Test Board", "uptime": 90061, "power_mode": "MAXN_SUPER",
        "system": {"os": "Ubuntu 22.04.5 LTS", "kernel": "5.15.199-tegra", "arch": "aarch64", "hostname": "orin", "l4t": "R36.5.2"},
        "cpu": [{"id": 0, "usage": 12.5, "freq": 1728000000}, {"id": 7, "usage": 91.4, "freq": 1728000000}],
        "gpu": {"usage": 50.0, "freq": 306000000, "max_freq": 1020000000},
        "memory": {"total": 8589934592, "used": 2147483648, "swap_total": 4294967296, "swap_used": 0},
        "disk": {"total": 107374182400, "used": 26843545600},
        "temperature": {"cpu": 51.2, "tj": 86.2}, "power": {"VDD_IN": 4.82},
        "fans": [{"name": "pwmfan", "rpm": null, "percent": 31}, {"name": "pwm_tach", "rpm": 1741, "percent": null}]}"#;

    /// test_cli_screen.py's HOT: CPU7 at 91.4 %, tj at 86.2 °C.
    fn hot() -> Value {
        parse(FULL).unwrap()
    }

    fn found(a: Vec<(String, String, &'static str, &'static str)>) -> Vec<(String, String, &'static str)> {
        a.into_iter().map(|(name, value, lv, _)| (name, value, lv)).collect()
    }

    fn one(name: &str, value: &str, lv: &'static str) -> (String, String, &'static str) {
        (name.into(), value.into(), lv)
    }

    #[test]
    fn attention_follows_the_web_levels() {
        // the CPU mean, 52 %, is fine; tj at 86.2 °C is a warning by the generic level (85/95), not critical
        assert_eq!(found(attention(&hot(), None, &Limits::new())), [one("tj", "86.2 °C", "warn")]);
    }

    #[test]
    fn server_levels_replace_the_defaults() {
        // /api/status "levels" ([thresholds]) as the web page uses them; bad or missing ones keep the defaults
        let mut lim = Limits::new();
        lim.use_levels(Some(&parse(r#"{"temperature": [80, 90], "memory": [10, 20], "cpu": [90, 80], "gpu": "x", "swap": [1, 2]}"#).unwrap()));
        assert_eq!((lim.get("memory"), lim.get("cpu"), lim.get("gpu")), (Some((10.0, 20.0)), Some((80.0, 90.0)), Some((80.0, 90.0))));
        assert!(!lim.0.iter().any(|(k, _)| k == "swap"));
        assert_eq!(found(attention(&hot(), None, &lim)), [one("RAM", "25.0 %", "crit"), one("tj", "86.2 °C", "warn")]);
        lim.use_levels(Some(&parse(r#"{"temperature": null}"#).unwrap()));
        assert_eq!(found(attention(&hot(), None, &lim))[1], one("tj", "86.2 °C", "warn")); // null: the generic level again
        lim.use_levels(None); // an older server
        assert_eq!(lim.get("memory"), Some((10.0, 20.0)));
    }

    #[test]
    fn low_levels() {
        // battery charge and Wi-Fi signal: at or below a level, the opposite of the other readings; only from a
        // current observation, and never from an empty bay or a disconnected interface
        let calm = parse(r#"{"model": "M", "platform": "P", "uptime": 1, "power_mode": null, "cpu": [], "gpu": null,
                             "memory": {"total": 100, "used": 1, "swap_total": 0, "swap_used": 0}, "disk": {"total": 10, "used": 1},
                             "temperature": {}, "power": {}, "fans": []}"#).unwrap();
        let obs = |percent: i64, dbm: i64, stale: bool| parse(&format!(r#"{{"groups": {{
            "battery": {{"observation": {{"data_age_ms": 4200, "stale": {stale}}}, "data": {{"batteries": [
                {{"name": "BAT1", "present": true, "percent": {percent}}}, {{"name": "BAT2", "present": false, "percent": 3}}], "external": []}}}},
            "wifi": {{"observation": {{"data_age_ms": 4200, "stale": {stale}}}, "data": {{"interfaces": [
                {{"name": "wlan0", "connected": true, "signal_dbm": {dbm}}}, {{"name": "wlan1", "connected": false, "signal_dbm": -99}}]}}}}}}}}"#)).unwrap();
        let lim = Limits::new();
        assert!(attention(&calm, Some(&obs(89, -47, false)), &lim).is_empty());
        assert_eq!(found(attention(&calm, Some(&obs(20, -70, false)), &lim)), [one("BAT1", "20 %", "warn"), one("wlan0", "-70 dBm", "warn")]);
        assert_eq!(found(attention(&calm, Some(&obs(10, -81, false)), &lim)), [one("BAT1", "10 %", "crit"), one("wlan0", "-81 dBm", "crit")]);
        assert!(attention(&calm, Some(&obs(10, -81, true)), &lim).is_empty()); // not a current reading
        // the server's levels: low ones arrive warning above critical; the wrong order keeps the default
        let mut lim = Limits::new();
        let wifi = lim.get("wifi");
        lim.use_levels(Some(&parse(r#"{"battery": [30, 15], "wifi": [-80, -70]}"#).unwrap()));
        assert_eq!((lim.get("battery"), lim.get("wifi")), (Some((30.0, 15.0)), wifi));
        assert_eq!(wifi, Some((-70.0, -80.0)));
    }
}
