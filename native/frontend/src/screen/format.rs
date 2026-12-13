//! Text for the terminal: numbers as cli.py wrote them, widths that ignore escape codes, the style (colors,
//! ASCII or Unicode) and the meters.

use super::spec::{level, spec, strs, tone};
use crate::json::Value;
use crate::render::{f, num, pad_right, s, truthy};
/// Python's format(x, "g"): six significant digits, trailing zeros dropped.
pub fn g(x: f64) -> String {
    if x == 0.0 { return "0".into() }
    if !x.is_finite() { return f(x, 0) }
    let e = format!("{:.5e}", x);
    let (_, exp) = e.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let trim = |t: String| if t.contains('.') { t.trim_end_matches('0').trim_end_matches('.').to_string() } else { t };
    if (-4..6).contains(&exp) {
        trim(format!("{:.*}", (5 - exp) as usize, x))
    } else {
        let (m, _) = e.split_once('e').unwrap();
        format!("{}e{}{:02}", trim(m.to_string()), if exp < 0 { '-' } else { '+' }, exp.abs())
    }
}

/// t right-aligned in w columns, as Python's format(t, ">w") (pad_right is render.rs's).
pub(super) fn pad_l(t: &str, w: usize) -> String {
    let n = t.chars().count();
    if n >= w { t.to_string() } else { " ".repeat(w - n) + t }
}

pub(super) fn chars(t: &str, n: usize) -> String {
    t.chars().take(n).collect()
}

pub(super) fn isnum(v: &Value) -> bool {
    num(v).is_ok()
}

pub(super) fn n(v: &Value) -> f64 {
    num(v).unwrap_or(0.0)
}

pub(super) fn t(v: Option<&Value>) -> bool {
    truthy(v)
}

/// The ANSI escapes' spans: ESC [ [0-9;?]* [A-Za-z], cli.py's ANSI.
pub(super) fn escape_at(b: &[u8], i: usize) -> Option<usize> {
    if b.get(i) != Some(&0x1b) || b.get(i + 1) != Some(&b'[') { return None }
    let mut j = i + 2;
    while j < b.len() && (b[j].is_ascii_digit() || b[j] == b';' || b[j] == b'?') { j += 1 }
    (j < b.len() && b[j].is_ascii_alphabetic()).then_some(j + 1)
}

pub fn strip(t: &str) -> String {
    let (b, mut out, mut i, mut start) = (t.as_bytes(), String::new(), 0, 0);
    while i < b.len() {
        if let Some(end) = escape_at(b, i) {
            out.push_str(&t[start..i]);
            i = end;
            start = end;
        } else {
            i += 1;
        }
    }
    out + &t[start..]
}

pub fn vlen(t: &str) -> usize {
    strip(t).chars().count()
}

pub(super) fn pad(text: &str, width: usize, right: bool) -> String {
    let gap = " ".repeat(width.saturating_sub(vlen(text)));
    if right { gap + text } else { text.to_string() + &gap }
}

/// line cut to width visible columns; escapes are kept, colors reset after a cut.
pub fn fit(line: &str, width: usize) -> String {
    if vlen(line) <= width { return line.to_string() }
    let (b, mut out, mut shown, mut i, mut start) = (line.as_bytes(), String::new(), 0, 0, 0);
    let text = |part: &str, out: &mut String, shown: &mut usize| {
        if *shown < width {
            let cut = chars(part, width - *shown);
            *shown += cut.chars().count();
            out.push_str(&cut);
        }
    };
    while i < b.len() {
        if let Some(end) = escape_at(b, i) {
            text(&line[start..i], &mut out, &mut shown);
            out.push_str(&line[i..end]);
            i = end;
            start = end;
        } else {
            i += 1;
        }
    }
    text(&line[start..], &mut out, &mut shown);
    out + if line.contains('\x1b') { "\x1b[0m" } else { "" }
}

/// Basic ANSI colors (when color is on) and the glyphs: block characters, or ASCII without UTF-8.
pub struct Style {
    pub color: bool,
    pub(super) full: &'static str, pub(super) track: &'static str, pub(super) tick: &'static str, pub(super) rule: &'static str,
    pub(super) dot: &'static str, pub(super) cross: &'static str, pub(super) up: &'static str, pub(super) larr: &'static str,
    pub(super) rarr: &'static str, pub(super) uarr: &'static str, pub(super) darr: &'static str, pub(super) ell: &'static str,
    pub(super) ge: &'static str,
}

impl Style {
    pub fn new(color: bool, utf8: bool) -> Style {
        let g = if utf8 { ["█", "░", "╎", "─", "●", "✕", "▲", "←", "→", "↑", "↓", "…", "≥"] }
                else { ["#", "-", "|", "-", "*", "x", "!", "<", ">", "^", "v", "...", ">="] };
        Style { color, full: g[0], track: g[1], tick: g[2], rule: g[3], dot: g[4], cross: g[5], up: g[6], larr: g[7],
                rarr: g[8], uarr: g[9], darr: g[10], ell: g[11], ge: g[12] }
    }

    fn code(name: &str) -> Option<String> {
        match name {
            "dim" => Some("2".into()), "bold" => Some("1".into()), "under" => Some("4".into()), "crit_bg" => Some("30;41".into()),
            role => spec()["roles"].get(role).and_then(|r| r.get("ansi")).map(s),
        }
    }

    /// st(text, *names): names that are "" are none (cli.py's None).
    pub(super) fn p(&self, text: &str, names: &[&str]) -> String {
        let codes: Vec<String> = names.iter().filter(|n| !n.is_empty()).filter_map(|n| Style::code(n)).collect();
        if self.color && !codes.is_empty() && !text.is_empty() { format!("\x1b[{}m{}\x1b[0m", codes.join(";"), text) } else { text.to_string() }
    }
}

/// make_style(): NO_COLOR: no colors; ASCII glyphs without UTF-8, or with PLATMON_ASCII=1.
#[cfg(unix)] // the live view's, which Windows does not have
pub fn make_style(no_color: Option<&str>, ascii: Option<&str>, utf8: bool) -> Style {
    Style::new(no_color.map_or(true, str::is_empty), utf8 && ascii != Some("1"))
}

pub(super) fn clip(st: &Style, line: &str, width: usize) -> String {
    if vlen(line) <= width { line.to_string() } else { fit(line, width.saturating_sub(st.ell.chars().count())) + &st.p(st.ell, &["muted"]) }
}

pub(super) fn or<'a>(a: &'a str, b: &'a str) -> &'a str {
    if a.is_empty() { b } else { a }
}

pub(super) fn reading(st: &Style, v: f64, unit: &str, lv: &str) -> String {
    st.p(&format!("{:5.1} {}", v, pad_right(unit, 2)), &["bold", tone(lv)])
}

pub(super) fn spread(left: &str, right: &str, width: usize) -> String {
    let gap = (width as i64 - vlen(left) as i64 - vlen(right) as i64).max(1) as usize;
    format!("{}{}{}", left, " ".repeat(gap), right)
}

pub(super) fn meter(st: &Style, pct: f64, width: usize, limits: Option<(f64, f64)>, ticks: bool, lv: Option<&str>) -> String {
    let pct = pct.min(100.0).max(0.0);
    let filled = (width as f64 * pct / 100.0).round_ties_even() as usize;
    let marks: Vec<i64> = match limits {
        Some((a, b)) if ticks => [a, b].iter().map(|t| (width as i64 - 1).min((width as f64 * t / 100.0).trunc() as i64)).collect(),
        _ => vec![],
    };
    let track: String = (filled..width).map(|i| if marks.contains(&(i as i64)) { st.tick } else { st.track }).collect();
    let lv = lv.unwrap_or_else(|| if limits.is_some() { level(pct, limits) } else { "ok" });
    st.p(&st.full.repeat(filled), &[or(tone(lv), "muted")]) + &st.p(&track, &["muted", "dim"])
}

/// per_sec(): packets or operations per second as the web page writes them, half up.
pub(super) fn per_sec(v: f64) -> String {
    let d = n(&spec()["formats"]["per_s_decimals"]) as i32;
    let p = 10f64.powi(d);
    f((v * p + 0.5).floor() / p, d as usize)
}

/// size(): bytes in the unit that fits them, as the web page writes them: 45.1G, 14M, 512K.
pub(super) fn size(b: f64) -> String {
    for (unit, power) in strs(&spec()["formats"]["size_units"]).iter().zip([30, 20, 10]) {
        let scale = 2f64.powi(power);
        if b >= scale {
            return format!("{}{}", f(b / scale, if power == 30 { 1 } else { 0 }), unit);
        }
    }
    if b != 0.0 { format!("{}B", f(b, 0)) } else { "0".into() }
}

pub(super) fn uptime_text(seconds: &Value) -> String {
    let up = n(seconds).trunc() as i64;
    format!("{}d {:02}:{:02}", up.div_euclid(86400), up.rem_euclid(86400) / 3600, up.rem_euclid(3600) / 60)
}

pub(super) fn mhz(hz: Option<&Value>) -> String {
    if t(hz) { format!("{} MHz", f(n(hz.unwrap()) / 1e6, 0)) } else { String::new() }
}

/// Python's x[k] or {}: the member when it is a dict.
pub(super) fn dict<'a>(v: Option<&'a Value>) -> &'a Value {
    static EMPTY: Value = Value::Obj(Vec::new());
    match v { Some(d @ Value::Obj(_)) => d, _ => &EMPTY }
}

pub(super) fn list(v: Option<&Value>) -> &[Value] {
    match v { Some(Value::Arr(a)) => a, _ => &[] }
}

pub(super) fn items(v: Option<&Value>) -> &[(String, Value)] {
    match v { Some(Value::Obj(o)) => o, _ => &[] }
}

fn observed_text(o: Option<&Value>) -> String {
    match o.and_then(|o| o.get("data_age_ms")) {
        Some(age) if isnum(age) => format!("observed {} s ago{}", f(n(age) / 1000.0, 0),
                                           if t(o.unwrap().get("stale")) { " (not current)" } else { "" }),
        _ => String::new(),
    }
}

pub(super) fn stale_text(o: Option<&Value>) -> String {
    if o.is_some_and(|o| t(Some(o)) && t(o.get("stale"))) { observed_text(o) } else { String::new() }
}

/// Python's x + y for two counters: ints stay ints.
pub(super) fn add(a: &Value, b: &Value) -> String {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => (x + y).to_string(),
        _ => s(&Value::Float(n(a) + n(b))),
    }
}

/// textwrap.wrap(text, width) with its defaults: words split at whitespace and after the hyphens of
/// hyphenated words, lines filled greedily, a word longer than a line broken.
// ponytail: em-dash ("--") chunks are not split as textwrap does; nothing on the screen has one
pub(super) fn wrap(text: &str, width: usize) -> Vec<String> {
    let c: Vec<char> = text.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).collect();
    let letter = |i: usize| c.get(i).is_some_and(|c| c.is_alphabetic() || *c == '_');
    let mut chunks: Vec<String> = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let start = i;
        if c[i] == ' ' {
            while i < c.len() && c[i] == ' ' { i += 1 }
        } else {
            while i < c.len() && c[i] != ' ' {
                i += 1;
                let h = i - 1;
                if c[h] == '-' && h > start && (h >= 2 && letter(h - 1) && letter(h - 2) || h >= 3 && letter(h - 1) && c[h - 2] == '-' && letter(h - 3))
                    && letter(h + 1) && (letter(h + 2) || c.get(h + 2) == Some(&'-') && letter(h + 3)) {
                    break;
                }
            }
        }
        chunks.push(c[start..i].iter().collect());
    }
    chunks.reverse();
    let len = |x: &String| x.chars().count();
    let mut lines: Vec<String> = Vec::new();
    while !chunks.is_empty() {
        let (mut cur, mut cur_len): (Vec<String>, usize) = (vec![], 0);
        if chunks.last().unwrap().trim().is_empty() && !lines.is_empty() {
            chunks.pop();
        }
        while let Some(last) = chunks.last() {
            if cur_len + len(last) <= width { cur_len += len(last); cur.push(chunks.pop().unwrap()) } else { break }
        }
        if chunks.last().is_some_and(|l| len(l) > width) {
            let space = if width < 1 { 1 } else { width - cur_len };
            let chunk: Vec<char> = chunks.last().unwrap().chars().collect();
            let mut end = space;
            if chunk.len() > space {
                if let Some(h) = chunk[..space].iter().rposition(|x| *x == '-') {
                    if h > 0 && chunk[..h].iter().any(|x| *x != '-') { end = h + 1 }
                }
            }
            cur.push(chunk[..end].iter().collect());
            *chunks.last_mut().unwrap() = chunk[end..].iter().collect();
            if chunks.last().unwrap().is_empty() { chunks.pop(); }
        }
        if cur.last().is_some_and(|l| l.trim().is_empty()) {
            cur.pop();
        }
        if !cur.is_empty() {
            lines.push(cur.concat());
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    // Kept from what tests/frontends/test_cli_screen.py checked of cli.py's make_style() when cli.py was removed;
    // that file still checks the screens, through the binary's --screen-script.

    #[test]
    fn g_formats_like_python() {
        for (x, want) in [(1.0, "1"), (0.5, "0.5"), (80.0, "80"), (85.5, "85.5"), (1e6, "1e+06"), (0.0001, "0.0001"), (1e-5, "1e-05"),
                          (123456.0, "123456"), (2.25, "2.25"), (0.1 + 0.2, "0.3")] {
            assert_eq!(g(x), want);
        }
    }

    #[test]
    fn wrap_breaks_like_textwrap() {
        assert_eq!(wrap("cannot reach platmon at my-host:9797 (timed out)", 20), ["cannot reach platmon", "at my-host:9797", "(timed out)"]);
        assert_eq!(wrap("aaaa-bbbb-cccc", 6), ["aaaa-", "bbbb-", "cccc"]);
        assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(wrap("  lead   and  more ", 8), ["  lead", "and", "more"]);
        assert!(wrap("   ", 5).is_empty());
    }

    #[test]
    fn fit_keeps_escapes_and_resets() {
        let st = Style::new(true, true);
        let cut = fit(&(st.p("abcdef", &["warn"]) + "ghij"), 4);
        assert_eq!(vlen(&cut), 4);
        assert!(cut.ends_with("\x1b[0m"));
    }

    #[cfg(unix)]
    #[test]
    fn ascii_on_request() {
        assert_eq!(make_style(None, None, true).full, "█");
        assert_eq!(make_style(None, Some("1"), true).full, "#");
        assert_eq!(make_style(None, None, false).full, "#");
        assert!(!make_style(Some("1"), None, true).color);
    }

    #[test]
    fn numbers_read_the_same_on_both() {
        // the web page's results (tests/frontends/test_ui_spec.py NUMBERS holds the same lists)
        let sizes = [0.0, 1023.0, 1024.0, 512.0 * 1024.0, 14.3 * 1048576.0, 102.4 * 1048576.0, 1073741824.0, 45.1 * 1073741824.0,
                     57.0 * 1073741824.0];
        assert_eq!(sizes.map(size), ["0", "1023B", "1K", "512K", "14M", "102M", "1.0G", "45.1G", "57.0G"]);
        assert_eq!([0.0, 0.4, 0.5, 1.5, 2.5, 912.4, 301.0].map(per_sec), ["0", "0", "1", "2", "3", "912", "301"]);
    }
}
