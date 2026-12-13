//! Windows: the interrupt time, BCryptGenRandom, a WinSock socket, the console's stop events and the service
//! control manager's, the event log for what a service cannot print, and the computer's name.
use std::net::{IpAddr, TcpListener};
use std::os::windows::io::FromRawSocket;
use windows_sys::Win32::Networking::WinSock as ws;
use windows_sys::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::OnceLock;
use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
use windows_sys::Win32::System::EventLog::{DeregisterEventSource, RegisterEventSourceW, ReportEventW, EVENTLOG_ERROR_TYPE};
use windows_sys::Win32::System::Services as svc;
use windows_sys::Win32::System::SystemInformation::{ComputerNamePhysicalDnsHostname, GetComputerNameExW};
use windows_sys::Win32::System::WindowsProgramming::{QueryInterruptTimePrecise, QueryUnbiasedInterruptTimePrecise};

/// The interrupt time in nanoseconds (100 ns units): keeps counting through sleep and hibernation, as
/// CLOCK_BOOTTIME, so the service reports its clock as "boottime" here too.
pub fn boottime_ns() -> Option<i64> {
    let mut t = 0u64;
    unsafe { QueryInterruptTimePrecise(&mut t) };
    i64::try_from(t).ok()?.checked_mul(100)
}

/// The unbiased interrupt time in nanoseconds: stops while asleep, as CLOCK_MONOTONIC.
pub fn monotonic_ns() -> Option<i64> {
    let mut t = 0u64;
    unsafe { QueryUnbiasedInterruptTimePrecise(&mut t) };
    i64::try_from(t).ok()?.checked_mul(100)
}

/// Fills b from the system's preferred random generator; false if it could not.
pub fn random_bytes(b: &mut [u8]) -> bool {
    let Ok(len) = u32::try_from(b.len()) else { return false };
    unsafe { BCryptGenRandom(std::ptr::null_mut(), b.as_mut_ptr(), len, BCRYPT_USE_SYSTEM_PREFERRED_RNG) == 0 }
}

/// A listening socket with the given backlog; on an IPv6 address IPv6 only (IPV6_V6ONLY, Windows's default
/// made explicit), as on Linux. SO_EXCLUSIVEADDRUSE, not SO_REUSEADDR: on Windows SO_REUSEADDR would let
/// another socket bind the same port and take its connections.
pub fn listen(ip: IpAddr, port: u16, backlog: i32) -> std::io::Result<TcpListener> {
    static STARTED: std::sync::Once = std::sync::Once::new();
    let error = || std::io::Error::from_raw_os_error(unsafe { ws::WSAGetLastError() });
    unsafe {
        // std starts WinSock on its first socket; this one comes before any
        STARTED.call_once(|| {
            let mut data: ws::WSADATA = std::mem::zeroed();
            ws::WSAStartup(0x202, &mut data);
        });
        // not inherited by child processes, as SOCK_CLOEXEC on Linux; overlapped, as std makes its sockets
        let family = if ip.is_ipv4() { ws::AF_INET } else { ws::AF_INET6 };
        let s = ws::WSASocketW(family as i32, ws::SOCK_STREAM, ws::IPPROTO_TCP, std::ptr::null(), 0,
                               ws::WSA_FLAG_OVERLAPPED | ws::WSA_FLAG_NO_HANDLE_INHERIT);
        if s == ws::INVALID_SOCKET {
            return Err(error());
        }
        let listener = TcpListener::from_raw_socket(s as u64); // closes s on the error paths below
        let one: i32 = 1;
        let (one_ptr, int) = ((&one as *const i32).cast(), std::mem::size_of::<i32>() as i32);
        if ws::setsockopt(s, ws::SOL_SOCKET, ws::SO_EXCLUSIVEADDRUSE, one_ptr, int) != 0
            || (ip.is_ipv6() && ws::setsockopt(s, ws::IPPROTO_IPV6, ws::IPV6_V6ONLY, one_ptr, int) != 0) {
            return Err(error());
        }
        let bound = match ip {
            IpAddr::V4(v4) => {
                let mut sa: ws::SOCKADDR_IN = std::mem::zeroed();
                sa.sin_family = ws::AF_INET;
                sa.sin_port = port.to_be();
                sa.sin_addr.S_un.S_addr = u32::from(v4).to_be();
                ws::bind(s, (&sa as *const ws::SOCKADDR_IN).cast(), std::mem::size_of::<ws::SOCKADDR_IN>() as i32)
            }
            IpAddr::V6(v6) => {
                let mut sa: ws::SOCKADDR_IN6 = std::mem::zeroed();
                sa.sin6_family = ws::AF_INET6;
                sa.sin6_port = port.to_be();
                sa.sin6_addr.u.Byte = v6.octets();
                ws::bind(s, (&sa as *const ws::SOCKADDR_IN6).cast(), std::mem::size_of::<ws::SOCKADDR_IN6>() as i32)
            }
        };
        if bound != 0 || ws::listen(s, backlog) != 0 {
            return Err(error());
        }
        Ok(listener)
    }
}

/// A loopback port (127.0.0.1) the tests keep to themselves: a socket bound to it with SO_EXCLUSIVEADDRUSE
/// that never listens, so a connection to the port is refused, and no other socket can bind the port or take
/// it from bind(0) while the HeldPort lives. Without it, a port closed again goes back to the OS, and a socket
/// of a parallel test can take it.
#[cfg(test)]
pub struct HeldPort {
    _holder: std::os::windows::io::OwnedSocket,
    pub port: u16,
}

#[cfg(test)]
impl HeldPort {
    /// A port of the OS's choosing, held until the HeldPort is dropped.
    pub fn new() -> HeldPort {
        let error = || std::io::Error::from_raw_os_error(unsafe { ws::WSAGetLastError() });
        unsafe {
            let mut data: ws::WSADATA = std::mem::zeroed();
            ws::WSAStartup(0x202, &mut data); // WinSock before this socket: std starts it only for its own
            let s = ws::WSASocketW(ws::AF_INET as i32, ws::SOCK_STREAM, ws::IPPROTO_TCP, std::ptr::null(), 0,
                                   ws::WSA_FLAG_OVERLAPPED | ws::WSA_FLAG_NO_HANDLE_INHERIT);
            assert!(s != ws::INVALID_SOCKET, "socket: {}", error());
            let holder = std::os::windows::io::OwnedSocket::from_raw_socket(s as u64);
            let one: i32 = 1;
            assert_eq!(ws::setsockopt(s, ws::SOL_SOCKET, ws::SO_EXCLUSIVEADDRUSE, (&one as *const i32).cast(), std::mem::size_of::<i32>() as i32), 0,
                       "SO_EXCLUSIVEADDRUSE: {}", error());
            let mut sa: ws::SOCKADDR_IN = std::mem::zeroed();
            sa.sin_family = ws::AF_INET;
            sa.sin_addr.S_un.S_addr = u32::from(std::net::Ipv4Addr::LOCALHOST).to_be();
            let mut len = std::mem::size_of::<ws::SOCKADDR_IN>() as i32;
            assert_eq!(ws::bind(s, (&sa as *const ws::SOCKADDR_IN).cast(), len), 0, "bind 127.0.0.1:0: {}", error());
            assert_eq!(ws::getsockname(s, (&mut sa as *mut ws::SOCKADDR_IN).cast(), &mut len), 0, "getsockname: {}", error());
            HeldPort { _holder: holder, port: u16::from_be(sa.sin_port) }
        }
    }
}

unsafe extern "system" fn on_stop(_: u32) -> windows_sys::core::BOOL {
    if !STATUS.load(Ordering::Acquire).is_null() {
        // a service gets logoff and shutdown here too: logoff does not stop it, and at shutdown the service
        // control manager's own request follows (on_control), which reports the stop; exiting here first
        // made each restart of Windows log the service as ended unexpectedly (event 7034) and count a failure
        return 1;
    }
    std::process::exit(0) // Ctrl+C, Ctrl+Break, the console closed, logoff or shutdown: as SIGTERM on Linux
}

/// Exits at once, with status 0, when the console asks the process to stop; a service ignores the console
/// (its stop and shutdown: run_service).
pub fn exit_on_terminate() {
    unsafe { SetConsoleCtrlHandler(Some(on_stop), 1) };
}

/// The service's status handle, null outside run_service.
static STATUS: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());
static SERVE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
/// The stop request, from the control handler to service_main.
static STOP: OnceLock<std::sync::mpsc::Sender<()>> = OnceLock::new();

/// state, and for a stop the service's own exit code (0: none; sc.exe query shows it as SERVICE_EXIT_CODE).
fn report(state: u32, code: u32) {
    let accepted = if state == svc::SERVICE_RUNNING { svc::SERVICE_ACCEPT_STOP | svc::SERVICE_ACCEPT_SHUTDOWN } else { 0 };
    let win32 = if code == 0 { 0 } else { windows_sys::Win32::Foundation::ERROR_SERVICE_SPECIFIC_ERROR };
    let status = svc::SERVICE_STATUS { dwServiceType: svc::SERVICE_WIN32_OWN_PROCESS, dwCurrentState: state,
                                       dwControlsAccepted: accepted, dwWin32ExitCode: win32, dwServiceSpecificExitCode: code,
                                       dwCheckPoint: 0, dwWaitHint: 0 };
    unsafe { svc::SetServiceStatus(STATUS.load(Ordering::Acquire), &status) };
}

/// An error in the Application event log, source "platmon": a service has no console, so this is where its
/// stderr would go. The source is not registered (no message file), so Event Viewer prefixes the text with a
/// note that its description cannot be found; the text itself is complete.
fn log_error(id: u32, text: &str) {
    let source: Vec<u16> = "platmon\0".encode_utf16().collect();
    let text: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let log = RegisterEventSourceW(std::ptr::null(), source.as_ptr());
        if log.is_null() {
            return;
        }
        let strings = [text.as_ptr()];
        ReportEventW(log, EVENTLOG_ERROR_TYPE, 0, id, std::ptr::null_mut(), 1, 0, strings.as_ptr(), std::ptr::null());
        DeregisterEventSource(log);
    }
}

/// Ends the process with status code after printing message to stderr. As a service, the message also goes
/// to the event log (event 1) and the stop is reported as the service's error code: a configuration that
/// cannot run stops the service with its reason, where the process ending alone said nothing.
pub fn fatal(code: i32, message: &str) -> ! {
    eprintln!("{}", message);
    if !STATUS.load(Ordering::Acquire).is_null() {
        log_error(1, message);
        report(svc::SERVICE_STOPPED, code as u32);
    }
    std::process::exit(code)
}

unsafe extern "system" fn on_control(control: u32, _: u32, _: *mut core::ffi::c_void, _: *mut core::ffi::c_void) -> u32 {
    match control {
        // service_main reports stopped: exiting here would leave the request unanswered (ERROR_BROKEN_PIPE)
        svc::SERVICE_CONTROL_STOP | svc::SERVICE_CONTROL_SHUTDOWN => {
            report(svc::SERVICE_STOP_PENDING, 0);
            if let Some(stop) = STOP.get() {
                let _ = stop.send(());
            }
            0
        }
        svc::SERVICE_CONTROL_INTERROGATE => 0,
        _ => 120, // ERROR_CALL_NOT_IMPLEMENTED
    }
}

unsafe extern "system" fn service_main(_: u32, _: *mut windows_sys::core::PWSTR) {
    let name = [0u16]; // not checked for a service in its own process
    let handle = svc::RegisterServiceCtrlHandlerExW(name.as_ptr(), Some(on_control), std::ptr::null());
    if handle.is_null() {
        std::process::exit(1);
    }
    STATUS.store(handle, Ordering::Release);
    let (stop, stopped) = std::sync::mpsc::channel();
    let _ = STOP.set(stop);
    std::thread::spawn(|| SERVE.get().expect("run_service sets it")());
    report(svc::SERVICE_RUNNING, 0);
    let _ = stopped.recv();
    report(svc::SERVICE_STOPPED, 0); // then the dispatcher returns and run_service exits
}

/// Runs serve as a Windows service in its own process (SERVICE_WIN32_OWN_PROCESS): running once it has
/// connected to the service control manager, stopped on its stop or shutdown request, then the exit with
/// status 0 as on SIGTERM (nothing to flush: the history is in memory). Exits with status 2 when the
/// process was not started by the service control manager. A panic goes to the event log (event 2) before
/// the abort: the service control manager then sees the process fail and runs its recovery actions.
pub fn run_service(serve: impl Fn() + Send + Sync + 'static) {
    let _ = SERVE.set(Box::new(serve));
    let print = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if !STATUS.load(Ordering::Acquire).is_null() {
            log_error(2, &format!("platmon-server: {}", info));
        }
        print(info)
    }));
    let mut name = [0u16];
    let table = [svc::SERVICE_TABLE_ENTRYW { lpServiceName: name.as_mut_ptr(), lpServiceProc: Some(service_main) },
                 svc::SERVICE_TABLE_ENTRYW::default()];
    if unsafe { svc::StartServiceCtrlDispatcherW(table.as_ptr()) } == 0 {
        eprintln!("platmon-server service: {} (the service control manager starts it; serve runs in a console)",
                  std::io::Error::last_os_error());
        std::process::exit(2);
    }
    std::process::exit(0)
}

/// The computer's DNS host name ("" if it cannot be read): system.hostname, and http.rs's Host check.
pub fn hostname() -> String {
    let mut buf = [0u16; 256];
    let mut len = buf.len() as u32;
    if unsafe { GetComputerNameExW(ComputerNamePhysicalDnsHostname, buf.as_mut_ptr(), &mut len) } == 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}
