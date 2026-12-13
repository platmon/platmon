//! The live terminal screen, frontends/cli.py's screen() ported (cli.py is in the git history), and what it
//! draws with: the same data, wording and levels as the web page, one view at a time. Pure: lines of text
//! from a snapshot, a width and a height; the terminal itself is term.rs's. Where cli.py would raise on a
//! malformed answer (a key missing, None formatted as a number), this draws what it can instead (the plain
//! screen, render.rs, still refuses).
//!
//! One file per part: spec.rs (the tokens and the levels), format.rs (text, numbers and the style),
//! attention.rs (the Needs attention list) and views.rs (each view's body); this module draws the screen
//! from them and holds the keys, the tab bar and the status slot.
mod attention;
mod format;
mod spec;
mod views;

pub use attention::{attention, metrics, Metric};
#[cfg(unix)]
pub use format::make_style;
pub use format::{fit, g, strip, vlen, Style};
pub use spec::{views, Limits};

use crate::json::Value;
use crate::render::{collection_note, f, s};
use format::{clip, dict, escape_at, pad, spread, t, uptime_text, wrap};
use spec::{spec, tone, view_labels};
use std::collections::HashMap;
use views::{body_network, body_overview, body_power, body_resources, body_storage, body_system, body_thermal, joined, View};

const MAX_ROWS: usize = 12;
const WIDE: usize = 100;
const NARROW: usize = 60;
pub const BOTTOM: i64 = 1 << 30;

/// next_view(): 1-7 directly, Tab or the right arrow the next, Shift-Tab or the left arrow the previous.
pub fn next_view(keys: &str, view: &str) -> String {
    let all = views();
    let index = all.iter().position(|v| v == view).unwrap_or(0);
    if !keys.contains('\x1b') {
        for (number, name) in all.iter().enumerate() {
            if keys.contains(&(number + 1).to_string()) { return name.clone() }
        }
    }
    let (b, mut finals, mut i) = (keys.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        match escape_at(b, i) { Some(end) => { finals.push(b[end - 1]); i = end } None => i += 1 }
    }
    if finals.contains(&b'Z') || finals.contains(&b'D') {
        return all[(index + all.len() - 1) % all.len()].clone();
    }
    if finals.contains(&b'C') || keys.contains('\t') {
        return all[(index + 1) % all.len()].clone();
    }
    view.to_string()
}

/// next_offset(): the up and down arrows a line, PgUp and PgDn a page, Home and End its two ends.
pub fn next_offset(keys: &str, offset: i64, page: i64) -> i64 {
    let (b, mut offset, mut i) = (keys.as_bytes(), offset, 0);
    while i < b.len() {
        if b[i] != 0x1b { i += 1; continue }
        let (params, key, end) = if b.get(i + 1) == Some(&b'[') {
            let mut j = i + 2;
            while j < b.len() && (b[j].is_ascii_digit() || b[j] == b';' || b[j] == b'?') { j += 1 }
            match b.get(j) { Some(&k) if k.is_ascii_alphabetic() || k == b'~' => (&keys[i + 2..j], k, j + 1), _ => { i += 1; continue } }
        } else if b.get(i + 1) == Some(&b'O') && b.get(i + 2).is_some_and(u8::is_ascii_alphabetic) {
            ("", b[i + 2], i + 3)
        } else {
            i += 1;
            continue;
        };
        match (key, params) {
            (b'A', _) => offset -= 1,
            (b'B', _) => offset += 1,
            (b'~', "5") => offset -= page,
            (b'~', "6") => offset += page,
            (b'H' | b'h', _) | (b'~', "1") => offset = 0,
            (b'F' | b'f', _) | (b'~', "4") => offset = BOTTOM,
            _ => {}
        }
        i = end;
    }
    offset.max(0)
}

pub fn tabbar(st: &Style, width: usize, view: &str, marks: &[(&'static str, &'static str)]) -> String {
    let all = views();
    let mark = |name: &str| marks.iter().find(|(v, _)| *v == name).map(|(_, lv)| *lv);
    for (size, gap) in ["   ", "   ", " ", " "].iter().enumerate() {
        let cells: Vec<String> = all.iter().enumerate().map(|(i, name)| {
            let text = format!("{}{} {}", if mark(name).is_some() { st.up } else { "" }, i + 1, view_labels(name)[size]);
            if name == view {
                st.p(&if st.color { text } else { format!("[{}]", text) }, &["ok", "bold", "under"])
            } else if let Some(lv) = mark(name) {
                st.p(&text, &[lv, "bold"])
            } else {
                st.p(&text, &["muted"])
            }
        }).collect();
        let line = format!("  {}", cells.join(gap));
        if vlen(&line) <= width { return line }
    }
    let index = all.iter().position(|v| v == view).unwrap_or(0);
    st.p(&format!("  {}/{} {} {}/{}", index + 1, all.len(), view_labels(view)[2], st.larr, st.rarr), &["ok", "bold"])
}

/// status: state (live, partial, offline), age (seconds), error (explain() text or None), addr, interval,
/// traffic ({interface: recent rx + tx}) for the Overview's busiest interfaces.
pub struct Status {
    pub state: String,
    pub age: f64,
    pub error: Option<String>,
    pub addr: String,
    pub interval: f64,
    pub traffic: HashMap<String, f64>,
}

fn status_slot(st: &Style, width: usize, status: &Status, alerts: &[(String, String, &str, &str)], note: &str) -> Vec<String> {
    if let Some(error) = &status.error {
        let mut parts = error.split('\n');
        let first = parts.next().unwrap_or("");
        let lead = format!("  {} NOT CURRENT  ", st.cross);
        let lead_n = lead.chars().count();
        let indent = " ".repeat(lead_n);
        let room = 16.max(width as i64 - lead_n as i64) as usize;
        let mut said = wrap(first, room);
        if said.is_empty() { said.push(String::new()) }
        let mut lines = vec![st.p(&pad(&(lead + &said[0]), width, false), &["crit_bg"])];
        lines.extend(said[1..].iter().map(|l| st.p(&pad(&(indent.clone() + l), width, false), &["crit_bg"])));
        let advice: Vec<String> = [format!("retrying every {} s", g(status.interval))].into_iter().chain(parts.map(|r| r.trim().to_string())).collect();
        lines.extend(wrap(&advice.join(" · "), room).iter().map(|l| st.p(&(indent.clone() + l), &["crit"])));
        while lines.len() < 2 { lines.push(String::new()) }
        return lines;
    }
    let mut lines = Vec::new();
    if !note.is_empty() {
        let why = note.strip_prefix("Collection: ").unwrap_or(note);
        lines.push(clip(st, &(st.p(&format!("  {} PARTIAL  ", st.up), &["warn", "bold"]) + &st.p(why, &["warn"])), width));
    }
    if let Some(top) = alerts.first() {
        let lead = st.p(&format!("  {} NEEDS ATTENTION   ", st.up), &[tone(top.2), "bold"]);
        let chips: Vec<String> = alerts.iter().map(|(name, value, lv, _)| if *lv == "crit" { st.p(&format!(" {} {} ", name, value), &["crit_bg"]) }
                                                                           else { st.p(&format!("{} {}", name, value), &["warn", "bold"]) }).collect();
        let (mut line, mut shown) = (lead, 0);
        for chip in &chips {
            let rest = chips.len() - shown - 1;
            if shown > 0 && vlen(&format!("{}  {}", line, chip)) + if rest > 0 { format!("  +{}", rest).len() } else { 0 } > width { break }
            line = line + if shown > 0 { "  " } else { "" } + chip;
            shown += 1;
        }
        if shown < chips.len() {
            line += &st.p(&format!("  +{}", chips.len() - shown), &["muted"]);
        }
        lines.push(clip(st, &line, width));
    }
    lines.resize(2, String::new());
    lines
}

/// screen(): the live view as lines of at most width columns and at most height lines: the header, the
/// tabs, the status slot, the view's body and the footer. Also returns the clamped offset and the page
/// size (cli.py's status["scroll"]), so the caller scrolls by what was drawn.
#[allow(clippy::too_many_arguments)]
pub fn screen(s_: &Value, obs: Option<&Value>, width: usize, height: usize, st: &Style, status: &Status, view: &str, offset: i64,
              lim: &Limits) -> (Vec<String>, (i64, i64)) {
    let (wide, narrow) = (width >= WIDE, width < NARROW);
    let sys_ = dict(s_.get("system"));
    let state = status.state.as_str();
    let color = s(&spec()["states"][state]);
    let stale = state == "offline" || status.age > 2.0 * status.interval;
    let hostname = sys_.get("hostname");
    let name = if wide || !t(hostname) { s(&s_["model"]) } else { s(hostname.unwrap()) };
    let meta: Vec<Value> = [if wide { hostname.cloned().unwrap_or_default() } else { s_["platform"].clone() }, s_["power_mode"].clone(),
                            Value::Str(format!("up {}", uptime_text(&s_["uptime"])))].into_iter().filter(|x| t(Some(x))).collect();
    let alerts = attention(s_, obs, lim);
    let mut marks: Vec<(&'static str, &'static str)> = Vec::new();
    for (_, _, lv, view) in &alerts {
        if !marks.iter().any(|(v, _)| v == view) { marks.push((view, lv)) }
    }
    let head = vec![
        spread(&(st.p(" p_", &["ok", "bold"]) + &if narrow { "  ".to_string() } else { st.p(" platmon", &["bold"]) + "   " } + &st.p(&name, &["bold"])),
               &(st.p(&format!("{} {}", st.dot, state.to_uppercase()), &[&color])
                 + &if stale { st.p(&format!("  data {} s old", f(status.age, 0)), &["warn"]) } else { String::new() } + " "), width),
        st.p(&(" ".repeat(if narrow { 4 } else { 13 }) + &meta.iter().map(s).collect::<Vec<_>>().join(" · ")), &["muted"]),
        tabbar(st, width, view, &marks)];
    let slot = status_slot(st, width, status, &alerts, &collection_note(s_));
    let v = View { s: s_, obs, width, st, status, lim, wide, bar: if wide { 20 } else if width >= NARROW { 10 } else { 8 } };
    let mut body = match view {
        "resources" => body_resources(&v), "network" => body_network(&v), "storage" => body_storage(&v),
        "thermal" => body_thermal(&v), "power" => body_power(&v), "system" => body_system(&v), _ => body_overview(&v),
    };
    while body.last().is_some_and(String::is_empty) {
        body.pop();
    }
    if status.error.is_some() {
        body = body.iter().map(|line| st.p(&strip(line), &["dim"])).collect();
    }
    let host = status.addr.rsplit_once(':').map_or(status.addr.as_str(), |(h, _)| h).trim_matches(|c| c == '[' || c == ']');
    let where_ = if ["localhost", "127.0.0.1", "::1"].contains(&host) { String::new() } else { format!("{} · ", status.addr) };
    let keys = st.p("  ", &[]) + &st.p("q", &["bold"]) + &st.p(" quit", &["muted"])
        + &if width >= 36 { st.p(" · ", &["muted"]) + &st.p("1-7", &["bold"]) + &st.p(" view", &["muted"]) } else { String::new() }
        + &if width >= 80 { st.p(" · ", &["muted"]) + &st.p(&format!("{}/{}", st.uarr, st.darr), &["bold"]) + &st.p(" scroll", &["muted"]) } else { String::new() };
    let interval = g(status.interval);
    let foot = vec![st.p(&st.rule.repeat(width), &["muted"]),
                    spread(&keys, &st.p(&if wide { format!("{}every {} s ", where_, interval) } else { format!("{}{} s ", where_, interval) }, &["muted"]), width)];
    let room = (height as i64 - head.len() as i64 - slot.len() as i64 - foot.len() as i64).max(1);
    let mut scroll = (0, (room - 1).max(1));
    if body.len() as i64 > room {
        let page = room - 1;
        let last = body.len() as i64 - page;
        let offset = offset.min(last).max(0);
        let (above, below) = (offset, last - offset);
        scroll = (offset, page.max(1));
        let shown: Vec<String> = [if above > 0 { format!("{} {} above", st.uarr, above) } else { String::new() },
                                  if below > 0 { format!("{} {} below", st.darr, below) } else { String::new() }]
            .into_iter().filter(|x| !x.is_empty()).collect();
        let mut kept: Vec<String> = body[offset as usize..(offset + page) as usize].to_vec();
        kept.push(joined(width, &[st.p(&format!("  {}", shown.join(" · ")), &["muted"]),
                                  st.p(&format!("  ·  {}{} PgUp/PgDn Home/End scroll", st.uarr, st.darr), &["muted"])]));
        body = kept;
    }
    let lines: Vec<String> = head.into_iter().chain(slot).chain(body).chain(foot).take(height.max(1)).map(|l| fit(&l, width)).collect();
    (lines, scroll)
}

/// The traffic-free Status of a snapshot (tests).

#[cfg(test)]
pub fn live(addr: &str) -> Status {
    Status { state: "live".into(), age: 0.4, error: None, addr: addr.into(), interval: 1.0, traffic: HashMap::new() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    // Kept from what tests/frontends/test_cli_screen.py checked of cli.py's tabbar() when cli.py was removed;
    // that file still checks the screens, through the binary's --screen-script.

    #[test]
    fn keys() {
        assert_eq!(next_view("3", "overview"), "network");
        assert_eq!(next_view("\x1b[1;2C", "network"), "storage");
        assert_eq!(next_view("\x1b[Z", "resources"), "overview");
        assert_eq!(next_offset("\x1b[6~", 2, 10), 12);
        assert_eq!(next_offset("\x1bOF", 0, 10), BOTTOM);
        assert_eq!(next_offset("\x1b[A", 0, 10), 0);
    }

    #[test]
    fn every_line_fits() {
        let s_ = parse(r#"{"model": "M", "platform": "P", "uptime": 90061, "power_mode": null, "cpu": [{"id": 0, "usage": 95.0, "freq": null}],
                          "gpu": null, "memory": {"total": 100, "used": 50, "swap_total": 0, "swap_used": 0}, "disk": {"total": 10, "used": 9},
                          "temperature": {"cpu": 51.0}, "power": {}, "fans": []}"#).unwrap();
        for view in views() {
            for (w, h) in [(119, 40), (60, 20), (20, 6), (10, 1)] {
                let (lines, _) = screen(&s_, None, w, h, &Style::new(true, true), &live("localhost:9797"), &view, 0, &Limits::new());
                assert!(lines.len() <= h && lines.iter().all(|l| vlen(l) <= w), "{} {}x{}", view, w, h);
            }
        }
    }

    #[test]
    fn the_tab_bar_names_every_view_and_marks_the_active_one() {
        let st = Style::new(false, true);
        let n = views().len();
        let bar = tabbar(&st, 119, "network", &[]);
        assert!(bar.contains("[3 Network]") && bar.contains("1 Overview") && bar.contains(&format!("{n} System")));
        assert!(bar.contains("5 Temperature") && bar.contains("6 Power & battery")); // the two the thermal view was split into
        let narrow = tabbar(&st, 44, "network", &[]); // shorter labels, still every view
        assert!(narrow.contains("[3 Ne]") && vlen(&narrow) <= 44 && (1..=n).all(|i| narrow.contains(&i.to_string())));
        let tiny = tabbar(&st, 24, "system", &[]); // no room for every label: the position instead
        assert!(tiny.trim().starts_with(&format!("{n}/{n} Sys")) && vlen(&tiny) <= 24, "{tiny}");
    }
}
