//! Linux: clock_gettime, getrandom, a raw socket, SIGTERM and uname.
use std::net::{IpAddr, TcpListener};
use std::os::fd::FromRawFd;

fn os_clock(id: libc::clockid_t) -> Option<i64> {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    (unsafe { libc::clock_gettime(id, &mut t) } == 0).then(|| t.tv_sec as i64 * 1_000_000_000 + t.tv_nsec as i64)
}

/// CLOCK_BOOTTIME in nanoseconds: keeps counting through suspend. None where the kernel has none.
pub fn boottime_ns() -> Option<i64> {
    os_clock(libc::CLOCK_BOOTTIME)
}

/// CLOCK_MONOTONIC in nanoseconds: stops while suspended.
pub fn monotonic_ns() -> Option<i64> {
    os_clock(libc::CLOCK_MONOTONIC)
}

/// Fills b from the kernel's random source; false if it could not.
pub fn random_bytes(b: &mut [u8]) -> bool {
    let n = unsafe { libc::getrandom(b.as_mut_ptr().cast(), b.len(), 0) };
    n == b.len() as isize
}

/// A listening socket with SO_REUSEADDR and the given backlog; on an IPv6 address IPv6 only (IPV6_V6ONLY,
/// whatever net.ipv6.bindv6only says), as on Windows.
pub fn listen(ip: IpAddr, port: u16, backlog: i32) -> std::io::Result<TcpListener> {
    let int = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
    unsafe {
        let family = if ip.is_ipv4() { libc::AF_INET } else { libc::AF_INET6 };
        let fd = libc::socket(family, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let listener = TcpListener::from_raw_fd(fd); // closes fd on the error paths below
        let one: libc::c_int = 1;
        let one_ptr = (&one as *const libc::c_int).cast();
        if libc::setsockopt(fd, libc::SOL_SOCKET, libc::SO_REUSEADDR, one_ptr, int) != 0
            || (ip.is_ipv6() && libc::setsockopt(fd, libc::IPPROTO_IPV6, libc::IPV6_V6ONLY, one_ptr, int) != 0) {
            return Err(std::io::Error::last_os_error());
        }
        let bound = match ip {
            IpAddr::V4(v4) => {
                let mut sa: libc::sockaddr_in = std::mem::zeroed();
                sa.sin_family = libc::AF_INET as libc::sa_family_t;
                sa.sin_port = port.to_be();
                sa.sin_addr.s_addr = u32::from(v4).to_be();
                libc::bind(fd, (&sa as *const libc::sockaddr_in).cast(), std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t)
            }
            IpAddr::V6(v6) => {
                let mut sa: libc::sockaddr_in6 = std::mem::zeroed();
                sa.sin6_family = libc::AF_INET6 as libc::sa_family_t;
                sa.sin6_port = port.to_be();
                sa.sin6_addr.s6_addr = v6.octets();
                libc::bind(fd, (&sa as *const libc::sockaddr_in6).cast(), std::mem::size_of::<libc::sockaddr_in6>() as libc::socklen_t)
            }
        };
        if bound != 0 || libc::listen(fd, backlog) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(listener)
    }
}

/// A loopback port (127.0.0.1) the tests keep to themselves: a socket bound to it with SO_REUSEPORT that
/// never listens, so a connection to the port is refused while no listener() of its own is open. No other
/// socket can bind the port, wildcard addresses included, and the kernel hands it out neither to bind(0)
/// nor as a connection's source port. Only another SO_REUSEPORT socket of the same user could share it.
/// Without it, a port closed again goes back to the OS, and a socket of a parallel test can take it.
#[cfg(test)]
pub struct HeldPort {
    _holder: std::os::fd::OwnedFd,
    pub port: u16,
}

#[cfg(test)]
impl HeldPort {
    /// A TCP socket with SO_REUSEPORT bound to 127.0.0.1:port, and the port it got.
    fn socket(port: u16) -> (std::os::fd::OwnedFd, u16) {
        use std::os::fd::{AsRawFd, FromRawFd};
        unsafe {
            let fd = libc::socket(libc::AF_INET, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
            assert!(fd >= 0, "socket: {}", std::io::Error::last_os_error());
            let fd = std::os::fd::OwnedFd::from_raw_fd(fd);
            let one: libc::c_int = 1;
            let int = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
            assert_eq!(libc::setsockopt(fd.as_raw_fd(), libc::SOL_SOCKET, libc::SO_REUSEPORT, (&one as *const libc::c_int).cast(), int), 0,
                       "SO_REUSEPORT: {}", std::io::Error::last_os_error());
            let mut sa: libc::sockaddr_in = std::mem::zeroed();
            sa.sin_family = libc::AF_INET as libc::sa_family_t;
            sa.sin_port = port.to_be();
            sa.sin_addr.s_addr = u32::from(std::net::Ipv4Addr::LOCALHOST).to_be();
            let len = std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t;
            assert_eq!(libc::bind(fd.as_raw_fd(), (&sa as *const libc::sockaddr_in).cast(), len), 0,
                       "bind 127.0.0.1:{}: {}", port, std::io::Error::last_os_error());
            let mut len = len;
            assert_eq!(libc::getsockname(fd.as_raw_fd(), (&mut sa as *mut libc::sockaddr_in).cast(), &mut len), 0);
            (fd, u16::from_be(sa.sin_port))
        }
    }

    /// A port of the OS's choosing, held until the HeldPort is dropped.
    pub fn new() -> HeldPort {
        let (holder, port) = HeldPort::socket(0);
        HeldPort { _holder: holder, port }
    }

    /// A listener on the held port; once it is dropped, connections are refused again.
    pub fn listener(&self) -> std::net::TcpListener {
        use std::os::fd::AsRawFd;
        let (fd, _) = HeldPort::socket(self.port);
        assert_eq!(unsafe { libc::listen(fd.as_raw_fd(), 8) }, 0, "listen: {}", std::io::Error::last_os_error());
        fd.into()
    }
}

extern "C" fn on_term(_: libc::c_int) {
    unsafe { libc::_exit(0) } // a clean exit on SIGTERM (systemd stop, docker stop)
}

/// Ends the process with status code after printing message to stderr (the journal, under systemd).
pub fn fatal(code: i32, message: &str) -> ! {
    eprintln!("{}", message);
    std::process::exit(code)
}

/// Exits at once, with status 0, when the service is asked to stop.
pub fn exit_on_terminate() {
    unsafe { libc::signal(libc::SIGTERM, on_term as extern "C" fn(libc::c_int) as libc::sighandler_t) };
}

/// (sysname, nodename, release, version, machine)
pub fn os_uname() -> [String; 5] {
    let mut u: libc::utsname = unsafe { std::mem::zeroed() };
    unsafe { libc::uname(&mut u) };
    let s = |f: &[libc::c_char]| {
        let b: Vec<u8> = f.iter().take_while(|c| **c != 0).map(|c| *c as u8).collect();
        String::from_utf8_lossy(&b).into_owned()
    };
    [s(&u.sysname), s(&u.nodename), s(&u.release), s(&u.version), s(&u.machine)]
}

/// The host name, uname's nodename: system.hostname, and http.rs's Host check.
pub fn hostname() -> String {
    os_uname()[1].clone()
}
