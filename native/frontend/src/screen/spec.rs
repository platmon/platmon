//! The design tokens the terminal draws with: its copy of frontends/ui-spec.json (UI_SPEC), what it reads
//! from it (the views, labels and columns), the server's levels (Limits) and a reading's level.

use crate::json::{parse, Value};
use crate::render::{num, s};
use std::sync::OnceLock;
/// Copy of frontends/ui-spec.json without "about" (the design tokens shared with the web page), as cli.py
/// keeps one: the build has only native/ and VERSION (build.sh, the Dockerfile), so the file itself cannot
/// be included. tests/frontends/test_ui_spec.py checks this copy against the file.
const UI_SPEC: &str = r##"
{
  "views": [
    {"id": "overview", "labels": ["Overview", "Over", "Ovr", "Ov"]},
    {"id": "resources", "labels": ["Resources", "Res", "Res", "Re"]},
    {"id": "network", "labels": ["Network", "Net", "Net", "Ne"]},
    {"id": "storage", "labels": ["Storage", "Store", "Sto", "St"]},
    {"id": "thermal", "labels": ["Temperature", "Temp", "Tmp", "Tm"]},
    {"id": "power", "labels": ["Power & battery", "Power", "Pwr", "Pw"]},
    {"id": "system", "labels": ["System", "Sys", "Sys", "Sy"]}
  ],
  "metrics": [
    {"id": "cpu", "labels": ["CPU", "CPU"], "unit": "%"},
    {"id": "memory", "labels": ["RAM", "RAM"], "unit": "%"},
    {"id": "gpu", "labels": ["GPU", "GPU"], "unit": "%"},
    {"id": "filesystem", "labels": ["Root filesystem", "DISK"], "unit": "%"},
    {"id": "temperature", "labels": ["Temperature", "TEMP"], "unit": "°C"}
  ],
  "columns": {
    "rx": ["↓ Receive", "↓ RX"], "tx": ["↑ Send", "↑ TX"],
    "packets": ["Packets/s rx · tx", "PKT/S rx · tx"], "errors": ["Errors · drops", "ERR · DROP"],
    "read": ["Read", "READ"], "write": ["Write", "WRITE"], "ops": ["Ops/s r · w", "OPS/S r · w"], "io_time": ["I/O time", "I/O TIME"]
  },
  "formats": {"per_s_decimals": 0, "size_units": ["G", "M", "K"]},
  "system_fields": ["os", "kernel", "arch", "hostname", "l4t"],
  "levels": {
    "names": ["ok", "warn", "crit"],
    "low_is_bad": ["battery", "wifi"],
    "defaults": {"cpu": [80, 90], "gpu": [80, 90], "memory": [80, 90], "filesystem": [80, 90],
                 "temperature": [80, 90], "battery": [20, 10], "wifi": [-70, -80]}
  },
  "scales": {"wifi_dbm": [-90, -30]},
  "states": {"live": "ok", "partial": "warn", "offline": "crit"},
  "roles": {
    "ok": {"light": "#2f7d5b", "dark": "#4fb286", "ansi": "32"},
    "warn": {"light": "#d9a21b", "dark": "#e3b341", "ansi": "33"},
    "crit": {"light": "#c62828", "dark": "#f47067", "ansi": "31"},
    "muted": {"light": "#6b7280", "dark": "#9aa1ab", "ansi": "90"},
    "fg": {"light": "#1d2127", "dark": "#e6e8eb"},
    "bg": {"light": "#f6f7f9", "dark": "#121417"}
  }
}
"##;

pub(super) fn spec() -> &'static Value {
    static SPEC: OnceLock<Value> = OnceLock::new();
    SPEC.get_or_init(|| parse(UI_SPEC).expect("UI_SPEC is JSON"))
}

pub(super) fn strs(v: &Value) -> Vec<String> {
    match v { Value::Arr(a) => a.iter().map(s).collect(), _ => vec![] }
}

pub(super) fn pair(v: &Value) -> Option<(f64, f64)> {
    match v { Value::Arr(a) if a.len() == 2 => Some((num(&a[0]).ok()?, num(&a[1]).ok()?)), _ => None }
}

/// VIEWS: the views' ids in the tab order.
pub fn views() -> Vec<String> {
    match &spec()["views"] { Value::Arr(a) => a.iter().map(|v| s(&v["id"])).collect(), _ => vec![] }
}

pub(super) fn view_labels(view: &str) -> Vec<String> {
    match &spec()["views"] { Value::Arr(a) => a.iter().find(|v| s(&v["id"]) == view).map_or(vec![], |v| strs(&v["labels"])), _ => vec![] }
}

/// LABEL: the Overview readings' short labels.
pub(super) fn label(id: &str) -> String {
    match &spec()["metrics"] { Value::Arr(a) => a.iter().find(|m| s(&m["id"]) == id).map_or(String::new(), |m| short(&m["labels"])), _ => String::new() }
}

fn short(labels: &Value) -> String {
    labels.get_index(1).map_or(String::new(), s)
}

/// COL: the table columns' short labels.
pub(super) fn col(key: &str) -> String {
    short(&spec()["columns"][key])
}

fn low(name: &str) -> bool {
    strs(&spec()["levels"]["low_is_bad"]).iter().any(|n| n == name)
}

/// LIMITS: the shared defaults, temperature left to the server (temp_limits() falls back to the generic one).
#[derive(Clone)]
pub struct Limits(pub Vec<(String, Option<(f64, f64)>)>);

impl Limits {
    pub fn new() -> Limits {
        let Value::Obj(d) = &spec()["levels"]["defaults"] else { return Limits(vec![]) };
        Limits(d.iter().map(|(k, v)| (k.clone(), if k == "temperature" { None } else { pair(v) })).collect())
    }

    pub fn get(&self, name: &str) -> Option<(f64, f64)> {
        self.0.iter().find(|(k, _)| k == name).and_then(|(_, v)| *v)
    }

    /// use_levels(): the server's levels ({name: [warning, critical]}, temperature may be null); anything
    /// else in them, or a server without them, keeps the defaults.
    pub fn use_levels(&mut self, levels: Option<&Value>) {
        let Some(Value::Obj(items)) = levels else { return };
        for (name, value) in items {
            let Some(slot) = self.0.iter_mut().find(|(k, _)| k == name) else { continue };
            if value.is_null() && name == "temperature" {
                slot.1 = None;
            } else if let Value::Arr(a) = value {
                let nums: Vec<f64> = a.iter().filter_map(|v| num(v).ok()).collect();
                if a.len() == 2 && nums.len() == 2 && if low(name) { nums[0] > nums[1] } else { nums[0] < nums[1] } {
                    slot.1 = Some((nums[0], nums[1]));
                }
            }
        }
    }

    /// temp_limits(): the server's temperature level; the web page's generic default without one.
    pub(super) fn temp(&self) -> Option<(f64, f64)> {
        self.get("temperature").or_else(|| pair(&spec()["levels"]["defaults"]["temperature"]))
    }
}

pub(super) fn level(v: f64, limits: Option<(f64, f64)>) -> &'static str {
    match limits { None => "ok", Some((w, c)) => if v >= c { "crit" } else if v >= w { "warn" } else { "ok" } }
}

fn low_level(v: f64, limits: Option<(f64, f64)>) -> &'static str {
    match limits { None => "ok", Some((w, c)) => if v <= c { "crit" } else if v <= w { "warn" } else { "ok" } }
}

pub(super) fn level_of(lim: &Limits, name: &str, v: f64) -> &'static str {
    if low(name) { low_level(v, lim.get(name)) } else { level(v, lim.get(name)) }
}

/// Text color for a level: ok text stays the terminal's own color ("").
pub(super) fn tone(lv: &str) -> &str {
    if lv == "ok" { "" } else { lv }
}
