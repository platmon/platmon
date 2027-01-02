//! What the live view writes, the same on term.rs (Unix) and console.rs (Windows): the alternate screen with a
//! hidden cursor, and each frame as the lines that changed, placed by row, so nothing ever scrolls.
use std::io::Write;

pub const ENTER: &str = "\x1b[?1049h\x1b[?25l";
pub const LEAVE: &str = "\x1b[0m\x1b[?25h\x1b[?1049l";

pub enum Event {
    Tick,
    Resize,
    Keys(String),
}

pub fn out(text: &str) {
    let mut o = std::io::stdout().lock();
    let _ = o.write_all(text.as_bytes()).and_then(|_| o.flush());
}

/// Rewrites only the lines that changed since the last frame, shown; all of them with clear.
pub fn draw(shown: &[String], lines: &[String], clear: bool) {
    let mut o = String::new();
    if clear { o.push_str("\x1b[H\x1b[2J") }
    for (n, line) in lines.iter().enumerate() {
        if clear || n >= shown.len() || shown[n] != *line {
            o.push_str(&format!("\x1b[{};1H{}\x1b[K", n + 1, line));
        }
    }
    if lines.len() < shown.len() {
        o.push_str(&format!("\x1b[{};1H\x1b[J", lines.len() + 1));
    }
    if !o.is_empty() { out(&o) }
}

/// shutil.get_terminal_size(): COLUMNS and LINES when set, else the terminal's own size, else 80x24.
pub fn size(terminal: impl FnOnce() -> (usize, usize)) -> (usize, usize) {
    let env = |k: &str| std::env::var(k).ok().and_then(|v| v.trim().parse::<i64>().ok()).filter(|v| *v > 0).map(|v| v as usize);
    let (cols, lines) = (env("COLUMNS"), env("LINES"));
    if let (Some(c), Some(l)) = (cols, lines) {
        return (c, l);
    }
    let (c, l) = terminal();
    let or = |v: usize, d: usize| if v > 0 { v } else { d };
    (cols.unwrap_or(or(c, 80)), lines.unwrap_or(or(l, 24)))
}
