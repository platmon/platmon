//! The live view's terminal on Windows, term.rs's counterpart with the same functions: a console (Windows
//! Terminal, or the console window of Windows 10 and later) set to understand escapes and to give keys without
//! Enter, all restored on exit, Ctrl+C included. A console that cannot is not interactive().
use crate::frame::{self, ENTER, LEAVE};
pub use crate::frame::Event;
use std::io::{IsTerminal, Write};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Console::*;
use windows_sys::Win32::System::Threading::WaitForSingleObject;

/// The console's input and output modes before the live view, for Drop and the Ctrl+C handler.
static SAVED: OnceLock<(u32, u32)> = OnceLock::new();

fn stdin() -> HANDLE {
    // SAFETY: GetStdHandle only looks the handle up.
    unsafe { GetStdHandle(STD_INPUT_HANDLE) }
}

fn stdout() -> HANDLE {
    // SAFETY: as stdin().
    unsafe { GetStdHandle(STD_OUTPUT_HANDLE) }
}

/// A console handle's mode; None for anything else (a pipe, a file, NUL).
fn mode(handle: HANDLE) -> Option<u32> {
    let mut mode = 0;
    // SAFETY: writes one u32; fails on a handle that is not a console's.
    (unsafe { GetConsoleMode(handle, &mut mode) } != 0).then_some(mode)
}

fn escapes(mode: u32) -> u32 {
    mode | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING
}

pub fn stdout_isatty() -> bool {
    std::io::stdout().is_terminal()
}

/// Keys and a screen to draw on, and a console that understands escapes (tried, then put back).
pub fn interactive() -> bool {
    let (Some(_), Some(before)) = (mode(stdin()), mode(stdout())) else { return false };
    // SAFETY: sets the mode of a console handle and restores it.
    unsafe {
        let ok = SetConsoleMode(stdout(), escapes(before)) != 0;
        SetConsoleMode(stdout(), before);
        ok && std::env::var("TERM").map_or(true, |t| t != "dumb")
    }
}

/// The console window's size, not its buffer's, which also holds the scrollback.
fn window() -> (usize, usize) {
    // SAFETY: fills a struct of ours; on failure it stays zeroed.
    let w = unsafe {
        let mut info: CONSOLE_SCREEN_BUFFER_INFO = std::mem::zeroed();
        if GetConsoleScreenBufferInfo(stdout(), &mut info) == 0 { return (0, 0) }
        info.srWindow
    };
    let span = |from: i16, to: i16| (i32::from(to) - i32::from(from) + 1).max(0) as usize;
    (span(w.Left, w.Right), span(w.Top, w.Bottom))
}

pub fn size() -> (usize, usize) {
    frame::size(window)
}

fn restore() {
    if let Some((input, output)) = SAVED.get() {
        // SAFETY: restores the modes enter() changed.
        unsafe {
            SetConsoleMode(stdin(), *input);
            SetConsoleMode(stdout(), *output);
        }
    }
}

/// Ctrl+C, Ctrl+Break or the window closed: quiet, exit 0, as cli.py's KeyboardInterrupt; the console restored
/// first if the live view changed it. Runs on a thread of its own, so it keeps stdout locked: no frame follows.
unsafe extern "system" fn interrupted(_: u32) -> windows_sys::core::BOOL {
    let mut o = std::io::stdout().lock();
    if SAVED.get().is_some() {
        let _ = o.write_all(LEAVE.as_bytes()).and_then(|_| o.flush());
        restore();
    }
    std::process::exit(0)
}

pub fn exit_on_interrupt() {
    // SAFETY: registers a handler routine with the console.
    unsafe { SetConsoleCtrlHandler(Some(interrupted), 1) };
}

pub struct Terminal {
    shown: Vec<String>,
    clear: bool,
    window: (usize, usize),
}

impl Terminal {
    pub fn enter() -> std::io::Result<Terminal> {
        let (Some(input), Some(output)) = (mode(stdin()), mode(stdout())) else { return Err(std::io::Error::last_os_error()) };
        let _ = SAVED.set((input, output));
        // no echo, no line editing; Ctrl+C still interrupts, and a resize is an event
        let keys = input & !(ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT | ENABLE_MOUSE_INPUT | ENABLE_VIRTUAL_TERMINAL_INPUT)
            | ENABLE_PROCESSED_INPUT | ENABLE_WINDOW_INPUT;
        // SAFETY: sets the modes of the console handles read above.
        if unsafe { SetConsoleMode(stdout(), escapes(output)) == 0 || SetConsoleMode(stdin(), keys) == 0 } {
            let e = std::io::Error::last_os_error();
            restore();
            return Err(e);
        }
        frame::out(ENTER);
        Ok(Terminal { shown: vec![], clear: true, window: window() })
    }

    /// Rewrites only the lines that changed since the last frame; all of them after a resize.
    pub fn draw(&mut self, lines: Vec<String>) {
        let now = window();
        self.clear |= now != self.window; // also one that came without an event
        self.window = now;
        frame::draw(&self.shown, &lines, self.clear);
        self.shown = lines;
        self.clear = false;
    }

    /// Sleeps until timeout (Tick), a resize (Resize) or a key press (the keys). No polling.
    pub fn wait(&mut self, timeout: f64) -> Event {
        let deadline = Instant::now() + Duration::try_from_secs_f64(timeout.max(0.0)).unwrap_or(Duration::from_secs(1 << 31));
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let ms = left.as_micros().div_ceil(1000).min(u32::MAX as u128 - 1) as u32; // u32::MAX: forever
            // SAFETY: waits on the console's input handle.
            match unsafe { WaitForSingleObject(stdin(), ms) } {
                WAIT_OBJECT_0 => {}
                WAIT_TIMEOUT if Instant::now() < deadline => continue,
                WAIT_TIMEOUT => return Event::Tick,
                _ => { // no console any more: keep the interval instead of waking at once forever
                    std::thread::sleep(left);
                    return Event::Tick;
                }
            }
            // SAFETY: INPUT_RECORD is plain data; reads at most its length into a buffer of ours.
            let (records, n) = unsafe {
                let mut records: [INPUT_RECORD; 32] = std::mem::zeroed();
                let mut n = 0;
                if ReadConsoleInputW(stdin(), records.as_mut_ptr(), 32, &mut n) == 0 {
                    std::thread::sleep(left);
                    return Event::Tick;
                }
                (records, n as usize)
            };
            let mut keys = Vec::new();
            for r in &records[..n] {
                match u32::from(r.EventType) {
                    // SAFETY: EventType says which member of the union is set; every u16 is a valid UnicodeChar.
                    KEY_EVENT => unsafe {
                        let k = r.Event.KeyEvent;
                        if k.bKeyDown != 0 {
                            let one = key(k.wVirtualKeyCode, k.uChar.UnicodeChar, k.dwControlKeyState & SHIFT_PRESSED != 0);
                            for _ in 0..k.wRepeatCount.max(1) { keys.extend_from_slice(&one) }
                        }
                    },
                    WINDOW_BUFFER_SIZE_EVENT => self.clear = true,
                    _ => {} // the focus, a menu
                }
            }
            if !keys.is_empty() { return Event::Keys(String::from_utf16_lossy(&keys)) } // with a resize: drawn again too
            if self.clear { return Event::Resize }
        }
    }
}

/// A key as a Unix terminal sends it, which next_view() and next_offset() read: an escape sequence for the keys
/// without a character, else the character (0: a modifier alone, nothing).
fn key(code: u16, char: u16, shift: bool) -> Vec<u16> {
    let sequence = match code {
        0x09 if shift => "\x1b[Z", // VK_TAB
        0x21 => "\x1b[5~", // VK_PRIOR, PgUp
        0x22 => "\x1b[6~", // VK_NEXT, PgDn
        0x23 => "\x1b[F", // VK_END
        0x24 => "\x1b[H", // VK_HOME
        0x25 => "\x1b[D", // VK_LEFT
        0x26 => "\x1b[A", // VK_UP
        0x27 => "\x1b[C", // VK_RIGHT
        0x28 => "\x1b[B", // VK_DOWN
        _ => return if char == 0 { vec![] } else { vec![char] },
    };
    sequence.encode_utf16().collect()
}

impl Drop for Terminal {
    fn drop(&mut self) {
        frame::out(LEAVE);
        restore();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use platmon_frontend::screen::{next_offset, next_view, BOTTOM};

    #[test]
    fn keys_read_as_a_unix_terminal_sends_them() {
        let sent = |code, char: char, shift| String::from_utf16(&key(code, char as u16, shift)).unwrap();
        assert_eq!(sent(0x51, 'q', false), "q");
        assert_eq!(sent(0x10, '\0', true), ""); // Shift alone
        assert_eq!(next_view(&sent(0x33, '3', false), "overview"), "network");
        assert_eq!(next_view(&sent(0x09, '\t', false), "overview"), "resources");
        assert_eq!(next_view(&sent(0x09, '\t', true), "resources"), "overview");
        assert_eq!(next_view(&sent(0x27, '\0', false), "overview"), "resources");
        assert_eq!(next_view(&sent(0x25, '\0', false), "resources"), "overview");
        let to = |code| next_offset(&sent(code, '\0', false), 5, 10);
        assert_eq!([0x26, 0x28, 0x21, 0x22, 0x24, 0x23].map(to), [4, 6, 0, 15, 0, BOTTOM]);
    }
}
