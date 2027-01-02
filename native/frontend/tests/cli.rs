//! The platmon command as a user runs it, against a stand-in server on a local port: what
//! tests/frontends/test_cli.py checked of frontends/cli.py, kept when cli.py was removed. render() itself is
//! tested in shared/src/render.rs, the live screen by tests/frontends/test_cli_screen.py.
use platmon_shared::{json::parse, render::render};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener, TcpStream};
use std::process::{Command, Output, Stdio};

const FULL: &str = r#"{"platform": "Jetson Orin", "model": "Test Board", "uptime": 90061, "power_mode": "MAXN_SUPER",
    "system": {"os": "Ubuntu 22.04.5 LTS", "kernel": "5.15.199-tegra", "arch": "aarch64", "hostname": "orin", "l4t": "R36.5.2"},
    "cpu": [{"id": 0, "usage": 12.5, "freq": 1728000000}, {"id": 2, "usage": 0.0, "freq": 729600000}],
    "gpu": {"usage": 50.0, "freq": 306000000, "max_freq": 1020000000},
    "memory": {"total": 8589934592, "used": 2147483648, "swap_total": 4294967296, "swap_used": 0},
    "disk": {"total": 107374182400, "used": 26843545600},
    "temperature": {"cpu": 51.2}, "power": {"VDD_IN": 4.82},
    "fans": [{"name": "pwmfan", "rpm": null, "percent": 31}, {"name": "pwm_tach", "rpm": 1741, "percent": null}]}"#;

fn answer(mut c: TcpStream, stats: Option<&str>) {
    let mut request = Vec::new();
    let mut buf = [0u8; 1024];
    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
        match c.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => request.extend_from_slice(&buf[..n]),
        }
    }
    let path = String::from_utf8_lossy(&request).split(' ').nth(1).unwrap_or("").to_string();
    let (status, body) = match (path.as_str(), stats) {
        ("/api/stats", Some(s)) => ("200 OK", s.to_string()),
        ("/api/stats", None) => ("503 Service Unavailable", r#"{"error": "no current data", "code": "no_current_data"}"#.to_string()),
        _ => ("404 Not Found", String::new()), // an older server for /api/observations
    };
    let _ = write!(c, "HTTP/1.0 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}", status, body.len(), body);
}

/// A server that answers /api/stats with stats (None: 503, no current data) and nothing else (404); its
/// host:port.
fn serve(stats: Option<&'static str>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        for c in listener.incoming().flatten() {
            std::thread::spawn(move || answer(c, stats));
        }
    });
    addr
}

/// A port at localhost the test keeps to itself: bound on 127.0.0.1 and, where the host has IPv6, on ::1 (the
/// two addresses localhost names), by sockets that never listen. A connection to it is refused, and no other
/// socket can bind the port nor get it from bind(0) while the HeldPort lives (no SO_REUSEADDR here; on
/// Windows SO_EXCLUSIVEADDRUSE). Without it, a port closed again goes back to the OS, and a socket of a
/// parallel test can take it.
struct HeldPort {
    _holders: Vec<Holder>,
    port: u16,
}

#[cfg(unix)]
type Holder = std::os::fd::OwnedFd;
#[cfg(windows)]
type Holder = std::os::windows::io::OwnedSocket;

impl HeldPort {
    fn new() -> HeldPort {
        for _ in 0..5 { // a port the OS gives for 127.0.0.1 can be taken on ::1 already: then another port
            let (v4, port) = bind_only(IpAddr::V4(Ipv4Addr::LOCALHOST), 0).expect("bind 127.0.0.1:0");
            match bind_only(IpAddr::V6(Ipv6Addr::LOCALHOST), port) {
                Ok((v6, _)) => return HeldPort { _holders: vec![v4, v6], port },
                Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => continue,
                Err(_) => return HeldPort { _holders: vec![v4], port }, // no IPv6 loopback: nothing can listen there
            }
        }
        panic!("no port free on both 127.0.0.1 and ::1 in five tries");
    }
}

/// A TCP socket bound to ip:port that does not listen, and the port it got.
#[cfg(unix)]
fn bind_only(ip: IpAddr, port: u16) -> std::io::Result<(Holder, u16)> {
    use std::os::fd::{AsRawFd, FromRawFd};
    unsafe {
        let mut sa: libc::sockaddr_storage = std::mem::zeroed();
        let mut len = match ip {
            IpAddr::V4(a) => {
                let sin = &mut *(&mut sa as *mut libc::sockaddr_storage).cast::<libc::sockaddr_in>();
                sin.sin_family = libc::AF_INET as libc::sa_family_t;
                sin.sin_port = port.to_be();
                sin.sin_addr.s_addr = u32::from(a).to_be();
                std::mem::size_of::<libc::sockaddr_in>()
            }
            IpAddr::V6(a) => {
                let sin6 = &mut *(&mut sa as *mut libc::sockaddr_storage).cast::<libc::sockaddr_in6>();
                sin6.sin6_family = libc::AF_INET6 as libc::sa_family_t;
                sin6.sin6_port = port.to_be();
                sin6.sin6_addr.s6_addr = a.octets();
                std::mem::size_of::<libc::sockaddr_in6>()
            }
        } as libc::socklen_t;
        let fd = libc::socket(sa.ss_family as libc::c_int, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let fd = Holder::from_raw_fd(fd);
        let sp = (&mut sa as *mut libc::sockaddr_storage).cast::<libc::sockaddr>();
        if libc::bind(fd.as_raw_fd(), sp, len) != 0 || libc::getsockname(fd.as_raw_fd(), sp, &mut len) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let got = match ip {
            IpAddr::V4(_) => (*sp.cast::<libc::sockaddr_in>()).sin_port,
            IpAddr::V6(_) => (*sp.cast::<libc::sockaddr_in6>()).sin6_port,
        };
        Ok((fd, u16::from_be(got)))
    }
}

/// A TCP socket bound to ip:port that does not listen, and the port it got.
#[cfg(windows)]
fn bind_only(ip: IpAddr, port: u16) -> std::io::Result<(Holder, u16)> {
    use std::os::windows::io::FromRawSocket;
    use windows_sys::Win32::Networking::WinSock as ws;
    let error = || std::io::Error::from_raw_os_error(unsafe { ws::WSAGetLastError() });
    unsafe {
        let mut data: ws::WSADATA = std::mem::zeroed();
        ws::WSAStartup(0x202, &mut data); // WinSock before this socket: std starts it only for its own
        let mut sa: ws::SOCKADDR_STORAGE = std::mem::zeroed();
        let mut len = match ip {
            IpAddr::V4(a) => {
                let sin = &mut *(&mut sa as *mut ws::SOCKADDR_STORAGE).cast::<ws::SOCKADDR_IN>();
                sin.sin_family = ws::AF_INET;
                sin.sin_port = port.to_be();
                sin.sin_addr.S_un.S_addr = u32::from(a).to_be();
                std::mem::size_of::<ws::SOCKADDR_IN>()
            }
            IpAddr::V6(a) => {
                let sin6 = &mut *(&mut sa as *mut ws::SOCKADDR_STORAGE).cast::<ws::SOCKADDR_IN6>();
                sin6.sin6_family = ws::AF_INET6;
                sin6.sin6_port = port.to_be();
                sin6.sin6_addr.u.Byte = a.octets();
                std::mem::size_of::<ws::SOCKADDR_IN6>()
            }
        } as i32;
        let s = ws::WSASocketW(sa.ss_family as i32, ws::SOCK_STREAM, ws::IPPROTO_TCP, std::ptr::null(), 0,
                               ws::WSA_FLAG_OVERLAPPED | ws::WSA_FLAG_NO_HANDLE_INHERIT);
        if s == ws::INVALID_SOCKET {
            return Err(error());
        }
        let holder = Holder::from_raw_socket(s as u64);
        let one: i32 = 1;
        let sp = (&mut sa as *mut ws::SOCKADDR_STORAGE).cast::<ws::SOCKADDR>();
        if ws::setsockopt(s, ws::SOL_SOCKET, ws::SO_EXCLUSIVEADDRUSE, (&one as *const i32).cast(), std::mem::size_of::<i32>() as i32) != 0
            || ws::bind(s, sp, len) != 0 || ws::getsockname(s, sp, &mut len) != 0 {
            return Err(error());
        }
        let got = match ip {
            IpAddr::V4(_) => (*sp.cast::<ws::SOCKADDR_IN>()).sin_port,
            IpAddr::V6(_) => (*sp.cast::<ws::SOCKADDR_IN6>()).sin6_port,
        };
        Ok((holder, u16::from_be(got)))
    }
}

fn platmon(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_platmon")).args(args).output().unwrap()
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).replace("\r\n", "\n")
}

fn screen(stats: &str) -> String {
    render(&parse(stats).unwrap(), None).unwrap()
}

/// What the command writes to a pipe for text: UTF-8 on Unix; on Windows lines end in "\r\n" and, unless
/// the ANSI code page is UTF-8, the bars are "#" and the text is in that code page (as cli.py wrote it).
fn piped(text: &str) -> Vec<u8> {
    #[cfg(unix)]
    return text.as_bytes().to_vec();
    #[cfg(windows)]
    {
        use windows_sys::Win32::Globalization::{GetACP, WideCharToMultiByte, CP_ACP, WC_NO_BEST_FIT_CHARS};
        let text = text.replace('\n', "\r\n");
        // SAFETY: GetACP takes nothing and returns the ANSI code page.
        if unsafe { GetACP() } == 65001 {
            return text.into_bytes();
        }
        let wide: Vec<u16> = text.replace('\u{2588}', "#").encode_utf16().collect();
        // SAFETY: lengths given explicitly; the second call writes at most n bytes into a buffer of n.
        unsafe {
            let n = WideCharToMultiByte(CP_ACP, WC_NO_BEST_FIT_CHARS, wide.as_ptr(), wide.len() as i32, std::ptr::null_mut(), 0,
                                        std::ptr::null(), std::ptr::null_mut());
            let mut out = vec![0u8; n.max(0) as usize];
            WideCharToMultiByte(CP_ACP, WC_NO_BEST_FIT_CHARS, wide.as_ptr(), wide.len() as i32, out.as_mut_ptr(), n,
                                std::ptr::null(), std::ptr::null_mut());
            out
        }
    }
}

#[test]
fn once_prints_one_snapshot() {
    let r = platmon(&["--once", &serve(Some(FULL))]);
    assert!(r.status.success(), "{}", text(&r.stderr));
    assert_eq!(text(&r.stdout), text(&piped(&(screen(FULL) + "\n")))); // no screen clearing
    assert_eq!(r.stdout, piped(&(screen(FULL) + "\n")));
}

/// A stdout that does not take UTF-8: the bars are "#". On Unix the rest stays UTF-8 (the locale only
/// changes the glyphs); on Windows a pipe is in the code page, a character it lacks "?".
#[test]
fn once_without_utf8_does_not_crash() {
    const BOARD: &str = r#"{"platform": "Jetson Orin", "model": "Board अ", "uptime": 90061, "power_mode": null, "cpu": [],
        "gpu": null, "memory": {"total": 8589934592, "used": 2147483648, "swap_total": 0, "swap_used": 0},
        "disk": {"total": 107374182400, "used": 26843545600}, "temperature": {"cpu": 51.2}, "power": {}, "fans": []}"#;
    let mut command = Command::new(env!("CARGO_BIN_EXE_platmon"));
    command.args(["--once", &serve(Some(BOARD))]);
    #[cfg(unix)]
    command.env("LC_ALL", "en_US.ISO-8859-1");
    let r = command.output().unwrap();
    assert!(r.status.success(), "{}", text(&r.stderr));
    #[cfg(unix)]
    assert_eq!(text(&r.stdout), screen(BOARD).replace('█', "#") + "\n");
    #[cfg(windows)]
    {
        let out = &r.stdout;
        assert!(out.windows(9).any(|w| w == b"Board ?\r\n") && out.windows(11).any(|w| w == b"RAM   #####"), "{:?}", out);
    }
}

#[test]
fn pipe_gets_snapshots_without_escapes() {
    // repeated snapshots to a pipe or a log: plain text, a blank line between them, no screen clearing
    let mut child = Command::new(env!("CARGO_BIN_EXE_platmon")).args([&serve(Some(FULL)), "0.05"]).stdout(Stdio::piped()).spawn().unwrap();
    let one = screen(FULL);
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut got = Vec::new();
    for _ in 0..2 * one.split('\n').count() + 1 {
        out.read_until(b'\n', &mut got).unwrap();
    }
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(got, piped(&format!("{one}\n\n{one}\n")));
}

#[test]
fn view_only_selects_a_live_view() {
    // --view picks the live screen's first view; --once prints every section, so the two do not mix
    let bad = platmon(&["--once", "--view", "network"]);
    assert_eq!(bad.status.code(), Some(2));
    assert!(text(&bad.stderr).contains("--view selects a view of the live screen"));
    let unknown = platmon(&["--view", "cpu"]);
    assert!(unknown.status.code() == Some(2) && text(&unknown.stderr).contains("invalid choice"));
    assert!(text(&platmon(&["--help"]).stdout).contains("1-7")); // the keys are documented where the options are
}

#[test]
fn not_running_explains_and_exits() {
    let held = HeldPort::new(); // bound, never listening: nothing listens there, nor can for this test
    let port = held.port;
    let r = platmon(&[&format!("localhost:{port}")]); // without --once too: fail once, no endless retry loop
    assert_eq!(r.status.code(), Some(1));
    let err = text(&r.stderr);
    let lines: Vec<&str> = err.lines().collect();
    assert!(lines[0].contains(&format!("platmon is not running on localhost:{port}")), "{err}");
    if cfg!(windows) { // the service control manager's and the event log's
        assert!(lines[1].starts_with("  check the service: sc.exe query"), "{err}");
    } else {
        assert!(lines[1].starts_with("  check the service: systemctl status"), "{err}"); // what a package install has
        assert!(err.contains("deploy/docker/start.sh")); // and a checkout's way still
    }
}

#[test]
fn no_current_data_is_explained() {
    let r = platmon(&["--once", &serve(None)]); // service up, but no snapshot: 503
    let err = text(&r.stderr);
    assert!(r.status.code() == Some(1) && err.contains("answered 503") && err.contains("no current data"), "{err}");
}

#[test]
fn bad_interval_is_a_usage_error() {
    for interval in ["0", "-1", "nan", "inf"] {
        let r = platmon(&["localhost", interval]); // refused before connecting or sleeping
        assert!(r.status.code() == Some(2) && text(&r.stderr).contains("interval must be a number greater than 0"), "{interval}");
    }
}

#[test]
fn hub_commands_go_to_this_devices_server() {
    // no server is installed where the tests run; a host of that name is set:9797
    let installed = ["/usr/lib/platmon/platmon-server", "/opt/platmon/platmon-server"].iter().any(|p| std::path::Path::new(p).exists());
    if installed || cfg!(windows) { // the Windows build has the server beside it: tools/windows_smoke.py runs these
        return;
    }
    for args in [&["set", "hub", "192.0.2.1"][..], &["unset", "hub"], &["get", "hub"]] {
        let r = platmon(args);
        assert_eq!((r.status.code(), text(&r.stderr)), (Some(1), format!("platmon {}: no platmon server is installed on this device; run it on the device to be read\n", args[0])));
    }
    assert!(text(&platmon(&["set:1", "--once"]).stderr).contains("set:1"));
}

#[test]
fn version_is_the_version_file() {
    let version = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../VERSION")).trim();
    assert_eq!(text(&platmon(&["--version"]).stdout), format!("platmon {version}\n"));
}

/// A device of `watts` on one input reading (with energy totals; energy false: a server from before them),
/// collecting every interval_ms from when it starts: each answer is the latest collection's at that moment.
fn serve_device(watts: f64, interval_ms: u64, energy: bool) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let start = std::time::Instant::now();
    std::thread::spawn(move || {
        for c in listener.incoming().flatten() {
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            let n = (ms / interval_ms as f64).floor(); // collections done; the latest started at n intervals
            let covered = n * interval_ms as f64 / 1000.0;
            let totals = if !energy { String::new() } else if watts > 0.0 {
                format!(r#", "energy": {{"VDD_IN": {{"joules": {:.3}, "method": "integrated", "since": 1.0, "covered_s": {covered:.3}, "gaps": 0}}}}"#,
                        watts * covered)
            } else {
                r#", "energy": {}"#.to_string()
            };
            let body = format!(r#"{{"sample": {{"instance_id": "x", "sequence": {}, "cycle_age_ms": {}, "interval_ms": {interval_ms}}},
                "power": {{"VDD_IN": {watts}}}, "power_scope": {{"VDD_IN": "input"}}{totals}}}"#, n as i64 + 1, ms - n * interval_ms as f64);
            std::thread::spawn(move || answer(c, Some(&body)));
        }
    });
    addr
}

/// A command that runs about `seconds`, prints "ran" and exits with `code`.
fn slow_command(seconds: u32, code: i32) -> Vec<String> {
    let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect();
    if cfg!(windows) { // ping waits a second between its echoes
        v(&["cmd", "/c", &format!("ping -n {} 127.0.0.1 >nul & echo ran & exit /b {code}", seconds + 1)])
    } else {
        v(&["sh", "-c", &format!("sleep {seconds}; echo ran; exit {code}")])
    }
}

fn measure(host: &str, extra: &[&str], command: &[String]) -> Output {
    let mut args = vec!["measure", host];
    args.extend_from_slice(extra);
    args.push("--");
    args.extend(command.iter().map(String::as_str));
    platmon(&args)
}

#[test]
fn measure_prints_each_reading_and_exits_with_the_commands_code() {
    let r = measure(&serve_device(10.0, 100, true), &[], &slow_command(1, 3));
    let err = text(&r.stderr);
    assert_eq!(r.status.code(), Some(3), "{err}");
    assert_eq!(text(&r.stdout).trim(), "ran"); // the command's own output, untouched
    let row = err.lines().find(|l| l.starts_with("VDD_IN")).unwrap_or_else(|| panic!("{err}"));
    let cols: Vec<&str> = row.split_whitespace().collect();
    // joules, window s, avg W, method, scope: the window covers the run and up to one collection on each side
    let (joules, window): (f64, f64) = (cols[1].parse().unwrap(), cols[2].parse().unwrap());
    assert!((1.0..=2.5).contains(&window) && (joules - 10.0 * window).abs() < 0.01, "{err}");
    assert_eq!(&cols[3..], ["10.00", "integrated", "input"], "{err}");
}

#[test]
fn measure_above_idle() {
    let r = measure(&serve_device(10.0, 100, true), &["--idle", "0.5"], &slow_command(1, 0));
    let err = text(&r.stderr);
    let row = err.lines().find(|l| l.starts_with("VDD_IN")).unwrap_or_else(|| panic!("{err}"));
    // the same power idle and running: nothing above idle
    assert!(r.status.code() == Some(0) && row.split_whitespace().nth(4) == Some("0.000"), "{err}");
}

#[test]
fn measure_says_so_instead_of_numbers() {
    let quick = if cfg!(windows) { vec!["cmd".to_string(), "/c".into(), "exit /b 0".into()] } else { vec!["true".to_string()] };
    let r = measure(&serve_device(10.0, 1000, true), &[], &quick); // under two collections of 1 s
    let err = text(&r.stderr);
    assert!(r.status.code() == Some(0) && err.contains("no measurement: the run was shorter than two collections (2 s)")
            && !err.contains("VDD_IN"), "{err}");
    // no power reading, or a server from before the totals: refused before the command runs
    for (addr, why) in [(serve_device(0.0, 100, true), "has no power reading to measure with"), (serve_device(10.0, 100, false), "no energy totals")] {
        let r = measure(&addr, &[], &slow_command(1, 3));
        let err = text(&r.stderr);
        assert!(r.status.code() == Some(1) && err.contains(why) && r.stdout.is_empty(), "{err}");
    }
}

#[test]
fn measure_usage_and_a_command_that_cannot_run() {
    let r = platmon(&["measure", "localhost"]);
    assert!(r.status.code() == Some(2) && text(&r.stderr).contains("no command: give it after --"));
    let r = measure(&serve_device(10.0, 100, true), &[], &["platmon-no-such-command".to_string()]);
    assert!(r.status.code() == Some(127) && text(&r.stderr).contains("cannot run platmon-no-such-command"), "{}", text(&r.stderr));
}

#[cfg(unix)]
#[test]
fn measure_a_command_a_signal_ended_exits_as_a_shell_does() {
    let command = ["sh", "-c", "sleep 1; kill -TERM $$"].map(String::from);
    let r = measure(&serve_device(10.0, 100, true), &[], &command);
    let err = text(&r.stderr);
    assert!(r.status.code() == Some(128 + 15) && err.lines().any(|l| l.starts_with("VDD_IN")), "{err}"); // still measured
}

/// The command in a Windows pseudoconsole, which is what Windows Terminal gives it: its keys and its screen as
/// the terminal gets them.
#[cfg(windows)]
mod console {
    use super::{serve, FULL};
    use std::fs::File;
    use std::io::{Read, Write};
    use std::os::windows::io::FromRawHandle;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Console::{ClosePseudoConsole, CreatePseudoConsole, ResizePseudoConsole, SetConsoleCtrlHandler, COORD, HPCON};
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Threading::*;

    struct Session {
        console: HPCON,
        process: HANDLE,
        keys: File,
        screen: Arc<Mutex<Vec<u8>>>,
    }

    fn pipe() -> (HANDLE, HANDLE) {
        let (mut read, mut write) = (std::ptr::null_mut(), std::ptr::null_mut());
        // SAFETY: writes the two new handles.
        assert_ne!(unsafe { CreatePipe(&mut read, &mut write, std::ptr::null(), 0) }, 0);
        (read, write)
    }

    impl Session {
        fn start(cols: i16, rows: i16) -> Session {
            let ((input, keys), (output, drawn)) = (pipe(), pipe());
            let command = format!("\"{}\" {} 0.2", env!("CARGO_BIN_EXE_platmon"), serve(Some(FULL)));
            let mut command: Vec<u16> = command.encode_utf16().chain([0]).collect();
            let mut console: HPCON = 0;
            // SAFETY: handles of ours; the attribute list lives in a buffer of the size asked for, until the process is created.
            let process = unsafe {
                // a runner that started this in a new process group left Ctrl+C ignored, which a child inherits
                SetConsoleCtrlHandler(None, 0);
                assert_eq!(CreatePseudoConsole(COORD { X: cols, Y: rows }, input, drawn, 0, &mut console), 0);
                CloseHandle(input);
                CloseHandle(drawn);
                let mut size = 0;
                InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size);
                let mut list = vec![0usize; size.div_ceil(size_of::<usize>())];
                let list: LPPROC_THREAD_ATTRIBUTE_LIST = list.as_mut_ptr().cast();
                assert_ne!(InitializeProcThreadAttributeList(list, 1, 0, &mut size), 0);
                assert_ne!(UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize, console as *const _,
                                                     size_of::<HPCON>(), std::ptr::null_mut(), std::ptr::null()), 0);
                let mut startup: STARTUPINFOEXW = std::mem::zeroed();
                startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
                startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES; // none: the console's, not the test runner's redirected ones
                startup.lpAttributeList = list;
                let mut started: PROCESS_INFORMATION = std::mem::zeroed();
                assert_ne!(CreateProcessW(std::ptr::null(), command.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 0,
                                          EXTENDED_STARTUPINFO_PRESENT, std::ptr::null(), std::ptr::null(), &startup.StartupInfo,
                                          &mut started), 0, "{}", std::io::Error::last_os_error());
                DeleteProcThreadAttributeList(list);
                CloseHandle(started.hThread);
                started.hProcess
            };
            let screen = Arc::new(Mutex::new(Vec::new()));
            // SAFETY: the pipe ends this side keeps, each owned by one File from here on.
            let (mut output, keys) = unsafe { (File::from_raw_handle(output), File::from_raw_handle(keys)) };
            let into = screen.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                while let Ok(n @ 1..) = output.read(&mut buf) { into.lock().unwrap().extend_from_slice(&buf[..n]) }
            });
            Session { console, process, keys, screen }
        }

        fn press(&mut self, keys: &str) {
            self.screen.lock().unwrap().clear(); // what shows from here on is the answer to the keys
            self.keys.write_all(keys.as_bytes()).unwrap();
        }

        fn shows(&self, text: &str) {
            let end = Instant::now() + Duration::from_secs(20);
            loop {
                let screen = String::from_utf8_lossy(&self.screen.lock().unwrap()).into_owned();
                if screen.contains(text) { return }
                assert!(Instant::now() < end, "no {:?} in {:?}", text, screen);
                std::thread::sleep(Duration::from_millis(50));
            }
        }

        fn exit_code(&self) -> u32 {
            let mut code = u32::MAX;
            // SAFETY: the process handle is open until Drop.
            unsafe {
                assert_eq!(WaitForSingleObject(self.process, 20_000), WAIT_OBJECT_0, "still running: {:?}",
                           String::from_utf8_lossy(&self.screen.lock().unwrap()));
                GetExitCodeProcess(self.process, &mut code);
            }
            code
        }
    }

    impl Drop for Session {
        fn drop(&mut self) {
            // SAFETY: ends and closes what start() opened; the process may have ended already.
            unsafe {
                TerminateProcess(self.process, 1);
                CloseHandle(self.process);
                ClosePseudoConsole(self.console);
            }
        }
    }

    #[test]
    fn a_console_gets_the_live_view() {
        // 12 rows, fewer than the plain screen has: printed whole every interval, its top went into the scrollback
        let mut s = Session::start(80, 12);
        s.shows("1-7");
        std::thread::sleep(Duration::from_secs(1)); // some five updates
        let drawn = String::from_utf8_lossy(&s.screen.lock().unwrap()).into_owned();
        assert!(drawn.matches("MAXN_SUPER").count() <= 2, "{:?}", drawn); // updates rewrite only what changed
        s.press("7");
        s.shows("Ubuntu"); // System, the only view with it
        s.press("\x1b[F"); // End
        s.shows("Service"); // the last line, below the window before
        s.press("q");
        assert_eq!(s.exit_code(), 0);
    }

    #[test]
    fn a_console_resized_is_drawn_again_and_ctrl_c_ends_quietly() {
        let mut s = Session::start(80, 12);
        s.shows("1-7");
        s.press("");
        // SAFETY: the pseudoconsole is open until Drop.
        assert_eq!(unsafe { ResizePseudoConsole(s.console, COORD { X: 110, Y: 40 }) }, 0);
        s.shows("Temperature"); // the view's whole name, "Temp" at 80 columns
        s.press("\x03");
        assert_eq!(s.exit_code(), 0);
    }
}
