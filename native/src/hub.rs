//! `set hub`, `unset hub` and `get hub`: the machines [http] hubs lets read this device, written to platmon.ini
//! with the bind address that goes with them; for the installed service also its firewall rule and restart.
//! `set token`, `unset token` and `get token`: the token other machines must send besides, of which platmon.ini
//! (readable by every user of the device) holds the SHA-256 only. The platmon command passes these on to the
//! server beside it, so a device without the command has them too.
use crate::{config, http, platform, sha256};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const USAGE: &str = "usage: platmon set hub ADDRESS...      let these machines read this device (added to those already set)
       platmon set hub ADDRESS... --token   and ask them for a new token; platmon-hub there is asked to register the device
                                       (--hub-port PORT: where it waits, when not on 9788)
       platmon unset hub [ADDRESS...]  no longer let them; without ADDRESS, close the device to every other machine
       platmon get hub                 the addresses set, one a line
       platmon set token               make a new token, which every other machine must send from then on; shown once
       platmon unset token             no longer ask for a token
       platmon get token               whether a token is set (the token itself is not kept)
       platmon set token --print       only make a token and the platmon.ini line for it, and change nothing
Changing them needs root (sudo) or an administrator. ADDRESS is an IP address of the machine that runs
platmon-hub, or a browser. The token is for platmon-hub, or the password a browser asks for (any user name); this
device itself needs none. --config FILE: only edit FILE, without the firewall and the restart.";

/// The installed service's configuration.
fn installed_config() -> PathBuf {
    #[cfg(windows)]
    return std::env::current_exe().unwrap_or_default().with_file_name("platmon.ini");
    #[cfg(not(windows))]
    PathBuf::from("/etc/platmon/platmon.ini")
}

/// The command: verb is set, unset or get, args what follows it. The exit status: 0 done, 1 not done, 2 wrong use.
pub fn main(verb: &str, args: &[String]) -> i32 {
    let (mut path, mut print, mut with_token, mut hub_port, mut words, mut it) = (None, false, false, None, Vec::new(), args.iter());
    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" => { println!("{}", USAGE); return 0 }
            "--config" => match it.next() {
                Some(p) => path = Some(PathBuf::from(p)),
                None => { eprintln!("{}\nplatmon {}: error: --config needs a file", USAGE, verb); return 2 }
            },
            "--print" => print = true,
            "--token" => with_token = true,
            "--hub-port" => match it.next().and_then(|p| p.parse::<u16>().ok()).filter(|p| *p > 0) {
                Some(p) => hub_port = Some(p),
                None => { eprintln!("{}\nplatmon {}: error: --hub-port needs a port from 1 to 65535", USAGE, verb); return 2 }
            },
            _ => words.push(a.as_str()),
        }
    }
    let usage = |why: &str| { eprintln!("{}\nplatmon {}: error: {}", USAGE, verb, why); 2 };
    let done = |result: Result<(), String>| match result {
        Ok(()) => 0,
        Err(e) => { eprintln!("platmon {} {}: {}", verb, words[0], e); 1 }
    };
    if with_token && (verb != "set" || words.first() != Some(&"hub")) {
        return usage("--token goes with set hub");
    }
    if hub_port.is_some() && !with_token {
        return usage("--hub-port goes with set hub --token");
    }
    if words.first() == Some(&"token") {
        if words.len() > 1 { // it may be a token someone chose: not repeated
            return usage("the token is made here, none is taken");
        }
        if print && (verb != "set" || path.is_some()) {
            return usage("--print goes with set token alone");
        }
        let installed = path.is_none();
        return done(if print { print_token() } else { token(verb, &path.unwrap_or_else(installed_config), installed) });
    }
    if words.first() != Some(&"hub") {
        return usage(&format!("only hub and token can be {}, e.g. platmon {} hub", if verb == "get" { "read" } else { verb }, verb));
    }
    if print {
        return usage("--print goes with set token alone");
    }
    let addresses = match config::parse_hubs(&words[1..].join(",")) {
        Ok(a) => a,
        Err(e) => return usage(&e),
    };
    if verb == "set" && addresses.is_empty() || verb == "get" && !addresses.is_empty() {
        return usage(if verb == "set" { "which address?" } else { "get hub takes no address" });
    }
    let installed = path.is_none();
    done(run(verb, &addresses, with_token.then_some(hub_port.unwrap_or(HUB_PORT)), &path.unwrap_or_else(installed_config), installed))
}

fn list(addresses: &[IpAddr]) -> String {
    addresses.iter().map(IpAddr::to_string).collect::<Vec<_>>().join(", ")
}

/// Who can read a service with this bind address, these hubs and a token or none.
fn readers(bind: IpAddr, hubs: &[IpAddr], token: bool) -> String {
    let with = if token { ", with its token" } else { "" };
    if bind.is_loopback() {
        "only this device can read it".into()
    } else if hubs.is_empty() {
        format!("no hub is set and platmon listens on {}: every machine that reaches it can read it{}", bind, with)
    } else {
        format!("only this device and {} can read it{}", list(hubs), with)
    }
}

/// The bind address and the hubs after the command, from those before it.
fn change(verb: &str, bind: IpAddr, hubs: &[IpAddr], addresses: &[IpAddr]) -> Result<(IpAddr, Vec<IpAddr>), String> {
    let mut after = hubs.to_vec();
    if verb == "set" {
        after.extend(addresses.iter().filter(|a| !hubs.contains(a)));
        config::check_hub_count(&after)?;
        if after.iter().any(|a| a.is_ipv4() != after[0].is_ipv4()) {
            return Err("platmon listens on IPv4 or on IPv6, not both: give addresses of one kind".into());
        }
        if bind.is_loopback() {
            return Ok((if after[0].is_ipv4() { Ipv4Addr::UNSPECIFIED.into() } else { Ipv6Addr::UNSPECIFIED.into() }, after));
        }
        if bind.is_ipv4() != after[0].is_ipv4() {
            return Err(format!("[http] bind = {} cannot be reached from {}: change bind first", bind, after[0]));
        }
        return Ok((bind, after));
    }
    if let Some(a) = addresses.iter().find(|a| !hubs.contains(a)) {
        return Err(format!("{} is not set", a));
    }
    after.retain(|h| !addresses.is_empty() && !addresses.contains(h));
    if after.is_empty() && !hubs.is_empty() { // without hubs the address alone decides: close it
        return Ok((if bind.is_ipv4() { Ipv4Addr::LOCALHOST.into() } else { Ipv6Addr::LOCALHOST.into() }, after));
    }
    Ok((bind, after))
}

/// text without the lines that set key in its [http] section.
fn without_key(text: &str, key: &str) -> String {
    let mut inside = false;
    text.split_inclusive('\n').filter(|l| {
        let t = l.trim();
        if t.starts_with('[') {
            inside = t.starts_with("[http]");
        }
        !(inside && sets(t, key))
    }).collect()
}

/// Whether a line, trimmed, sets key.
fn sets(line: &str, key: &str) -> bool {
    !line.starts_with(['[', ';', '#']) && line.split(['=', ':']).next().is_some_and(|k| k.trim_end().eq_ignore_ascii_case(key))
}

/// text with key = value in its [http] section: the key's line replaced, or a line added after the section's
/// header (at the end, with the header, without that section). Comments, order and line ends stay.
fn with_key(text: &str, key: &str, value: &str) -> String {
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let line = format!("{} = {}", key, value).trim_end().to_string();
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    let (mut header, mut found, mut inside) = (None, None, false);
    for (i, l) in lines.iter().enumerate() {
        let t = l.trim();
        if t.starts_with('[') {
            inside = t.starts_with("[http]");
            header = header.or(inside.then_some(i));
        } else if inside && sets(t, key) {
            found = found.or(Some(i));
        }
    }
    let new = match (found, header) {
        (Some(i), _) => {
            let new = format!("{}{}", line, &lines[i][lines[i].trim_end_matches(['\r', '\n']).len()..]);
            lines[i] = &new;
            return lines.concat();
        }
        (None, Some(i)) => {
            let new = format!("{}{}{}{}", lines[i], if lines[i].ends_with('\n') { "" } else { eol }, line, eol);
            lines[i] = &new;
            return lines.concat();
        }
        (None, None) => format!("[http]{}{}{}", eol, line, eol),
    };
    format!("{}{}{}", text, if text.is_empty() || text.ends_with('\n') { "" } else { eol }, new)
}

/// The settings these commands change, and the port.
#[derive(Clone, Debug, PartialEq)]
struct Settings {
    bind: IpAddr,
    hubs: Vec<IpAddr>,
    /// the SHA-256 of the token
    token: Option<String>,
    port: u16,
}

/// The settings a command changes, as the server reads them from path.
fn read(path: &Path) -> Result<Settings, String> {
    let cfg = config::load(Some(&path.to_string_lossy()), None)?;
    let bind = cfg.text("http", "bind").parse().map_err(|_| "[http] bind is not an address".to_string())?;
    Ok(Settings { bind, hubs: cfg.hubs.clone(), token: cfg.token.clone(), port: cfg.int("http", "port") as u16 })
}

/// Writes the configuration at path as edit changes its text, which must give the settings meant (by_hand: what to
/// write there otherwise): a new file beside it, which the server must read as meant, takes its place, so a
/// failure or a power cut leaves the old one.
fn write(path: &Path, meant: &Settings, by_hand: &str, edit: impl Fn(&str) -> String) -> Result<(), String> {
    let path = path.canonicalize().map_err(|e| format!("{}: {}", path.display(), e))?; // a link stays a link
    let denied = |e: std::io::Error| if e.kind() == std::io::ErrorKind::PermissionDenied {
        format!("{}: permission denied; {}", path.display(), if cfg!(windows) { "use a terminal opened with Run as administrator" } else { "run it with sudo" })
    } else {
        format!("{}: {}", path.display(), e)
    };
    let text = std::fs::read_to_string(&path).map_err(denied)?;
    let text = edit(&text);
    let meta = std::fs::metadata(&path).map_err(denied)?;
    let new = path.with_file_name(format!(".platmon.ini.{}", std::process::id()));
    let written = (|| {
        use std::io::Write;
        let mut f = std::fs::File::options().write(true).create_new(true).open(&new).map_err(denied)?;
        f.write_all(text.as_bytes()).map_err(denied)?;
        f.set_permissions(meta.permissions()).map_err(denied)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::{fchown, MetadataExt};
            fchown(&f, Some(meta.uid()), Some(meta.gid())).map_err(denied)?;
        }
        f.sync_all().map_err(denied)?;
        drop(f);
        match read(&new) {
            Ok(s) if s == *meant => std::fs::rename(&new, &path).map_err(denied),
            _ => Err(format!("{}: could not change it safely; set [http] {} there by hand", path.display(), by_hand)),
        }
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    written
}

/// set, unset and get hub on the configuration at path; with_token: also a new token, and the port on which platmon-hub
/// at the addresses waits for the request to register the device.
fn run(verb: &str, addresses: &[IpAddr], with_token: Option<u16>, path: &Path, installed: bool) -> Result<(), String> {
    let old = read(path)?;
    let (bind, hubs, port) = (old.bind, &old.hubs, old.port);
    let token = old.token.is_some() || with_token.is_some();
    if verb == "get" {
        if hubs.is_empty() {
            println!("{}", readers(bind, hubs, token));
        }
        hubs.iter().for_each(|h| println!("{}", h));
        return Ok(());
    }
    if verb == "unset" && hubs.is_empty() && addresses.is_empty() {
        println!("Nothing to unset: {}.", readers(bind, hubs, token));
        return Ok(());
    }
    let (new_bind, after) = change(verb, bind, hubs, addresses)?;
    let made = match with_token { Some(hub_port) => Some((new_token()?, hub_port)), None => None };
    let hash = made.as_ref().map(|((_, hash), _)| hash.as_str());
    write(path, &Settings { bind: new_bind, hubs: after.clone(), token: hash.map(String::from).or(old.token.clone()), port },
          &format!("bind = {} and hubs = {}{}", new_bind, list(&after), hash.map(|h| format!(" and token_sha256 = {}", h)).unwrap_or_default()),
          |text| {
              let text = with_key(&with_key(text, "hubs", &list(&after)), "bind", &new_bind.to_string());
              hash.map_or(text.clone(), |h| with_key(&text, "token_sha256", h))
          })?;
    let device = address(new_bind, addresses.first().copied());
    if let Some(((token, _), _)) = &made {
        show_token(token, old.token.is_some(), device, port);
    }
    println!("{}: {}.", path.display(), readers(new_bind, &after, token));
    if !installed {
        println!("Restart the service that reads this file.");
        return Ok(());
    }
    let removed: Vec<IpAddr> = hubs.iter().copied().filter(|h| !after.contains(h)).collect();
    for note in os::firewall(&after, &removed, port) {
        println!("{}", note);
    }
    let running = restart(new_bind, port)?;
    if let Some(((token, _), hub_port)) = made.as_ref().filter(|_| running) {
        for a in addresses {
            match ask(*a, *hub_port, token, port, &plain_name(&platform::hostname()), Duration::from_secs(5)) {
                Ok(()) => println!("platmon-hub at {} has the request to register this device: approve it in Devices if it shows the code {}.", a, code(token)),
                Err(why) => println!("platmon-hub at {} got no request on port {} ({}). Press Wait for devices in its Devices tab and run this again, or paste the line above there.", a, hub_port, why),
            }
        }
    }
    if running && verb == "set" && with_token.is_none() {
        println!("Add this device in platmon-hub as {}", device.map_or(format!("http://<this device's address>:{}", port), |a| format!("http://{}", http::shown(&a.to_string(), port))));
        if token {
            println!("It needs the token set before too; platmon set token makes a new one.");
        }
    }
    Ok(())
}

/// The address at which a machine at peer reaches this device: bind, or the one the system would send to peer from
/// (connecting a UDP socket sends nothing).
fn address(bind: IpAddr, peer: Option<IpAddr>) -> Option<IpAddr> {
    if !bind.is_unspecified() {
        return Some(bind).filter(|a| !a.is_loopback());
    }
    let socket = std::net::UdpSocket::bind((bind, 0)).ok()?;
    socket.connect((peer?, 9)).ok()?;
    Some(socket.local_addr().ok()?.ip()).filter(|a| !a.is_loopback() && !a.is_unspecified())
}

/// Where platmon-hub takes registration requests while its Devices tab waits for them.
const HUB_PORT: u16 = 9788;

/// Asks platmon-hub at hub to register this device with token, in one exchange within timeout; the Hub takes the
/// address from the connection and saves nothing before someone approves it there.
fn ask(hub: IpAddr, hub_port: u16, token: &str, port: u16, name: &str, timeout: Duration) -> Result<(), &'static str> {
    use std::io::{Read, Write};
    let body = format!("{{\"schema_version\": 1, \"name\": \"{}\", \"port\": {}, \"token\": \"{}\"}}", name, port, token);
    let request = format!("POST /api/registration HTTP/1.0\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                          http::shown(&hub.to_string(), hub_port), body.len(), body);
    let mut stream = std::net::TcpStream::connect_timeout(&(hub, hub_port).into(), timeout).map_err(|_| "it is not waiting for devices, or a firewall is between")?;
    let _ = (stream.set_read_timeout(Some(timeout)), stream.set_write_timeout(Some(timeout)));
    let mut head = [0u8; 12];
    match stream.write_all(request.as_bytes()).and_then(|()| stream.read_exact(&mut head)) {
        Ok(()) if head.starts_with(b"HTTP/1.") && &head[8..] == b" 202" => Ok(()),
        Ok(()) => Err("it refused"),
        Err(_) => Err("no answer"),
    }
}

/// What this device and the Hub both show for a request: six digits of a hash of the token, which do not give it away.
fn code(token: &str) -> String {
    let hash = sha256::hex(format!("platmon registration {}", token).as_bytes()).to_uppercase();
    format!("{}-{}", &hash[..3], &hash[3..6])
}

/// A host name that needs no escapes in a URL or in JSON, else none.
fn plain_name(name: &str) -> String {
    if name.bytes().all(|c| c.is_ascii_alphanumeric() || b"-._".contains(&c)) { name.into() } else { String::new() }
}

/// This device as one line to paste into platmon-hub: its address, token and name.
fn line(token: &str, address: IpAddr, port: u16, name: &str) -> String {
    let name = plain_name(name);
    format!("http://platmon:{}@{}/{}", token, http::shown(&address.to_string(), port), if name.is_empty() { name } else { format!("#{}", name) })
}

/// Shows a token just made, before the restart: it must not be lost when that fails.
fn show_token(token: &str, again: bool, address: Option<IpAddr>, port: u16) {
    println!("The {}token of this device, not shown again:\n\n  {}\n", if again { "new " } else { "" }, token);
    match address {
        Some(a) => println!("In platmon-hub, paste this line to add the device with its token:\n\n  {}\n", line(token, a, port, &platform::hostname())),
        None => println!("Give it to platmon-hub for this device."),
    }
    println!("A browser asks for it as the password (any user name).");
    if again {
        println!("The token before it no longer works.");
    }
}

/// A new token, 128 bits in hexadecimal, and its SHA-256. Never one someone chose: platmon.ini is open to read, and a
/// short one could be found from its hash.
fn new_token() -> Result<(String, String), String> {
    let mut b = [0u8; 16];
    if !platform::random_bytes(&mut b) {
        return Err("the system gives no random numbers".into());
    }
    let token: String = b.iter().map(|x| format!("{:02x}", x)).collect();
    let hash = sha256::hex(token.as_bytes());
    Ok((token, hash))
}

fn print_token() -> Result<(), String> {
    let (token, hash) = new_token()?;
    println!("The token, not shown again:\n\n  {}\n\nIts line under [http] in platmon.ini; restart the service afterwards:\n\n  token_sha256 = {}", token, hash);
    Ok(())
}

/// set, unset and get token on the configuration at path.
fn token(verb: &str, path: &Path, installed: bool) -> Result<(), String> {
    let old = read(path)?;
    if verb == "get" {
        println!("{}", if old.token.is_some() { "a token is set: every other machine must send it" } else { "no token is set" });
        return Ok(());
    }
    if verb == "unset" && old.token.is_none() {
        println!("Nothing to unset: no token is set.");
        return Ok(());
    }
    if verb == "set" {
        let (token, hash) = new_token()?;
        write(path, &Settings { token: Some(hash.clone()), ..old.clone() }, &format!("token_sha256 = {}", hash),
              |text| with_key(text, "token_sha256", &hash))?;
        show_token(&token, old.token.is_some(), address(old.bind, old.hubs.first().copied()), old.port);
    } else { // the line goes, not only its value: a release that does not know the key refuses the file
        write(path, &Settings { token: None, ..old.clone() }, "no token_sha256", |text| without_key(text, "token_sha256"))?;
    }
    println!("{}: {}.", path.display(), readers(old.bind, &old.hubs, verb == "set"));
    if verb == "set" && old.bind.is_loopback() {
        println!("To let another machine read it: platmon set hub <its address> --token, which makes a new token and a line for platmon-hub");
    }
    if !installed {
        println!("Restart the service that reads this file.");
        return Ok(());
    }
    restart(old.bind, old.port).map(|_| ())
}

/// Restarts the installed service and waits until it answers; false when it is not running.
fn restart(bind: IpAddr, port: u16) -> Result<bool, String> {
    if !os::running() {
        println!("The platmon service is not running; this applies when it starts.");
        return Ok(false);
    }
    os::restart()?;
    let health = if bind.is_loopback() || bind.is_unspecified() {
        if bind.is_ipv4() { Ipv4Addr::LOCALHOST.to_string() } else { Ipv6Addr::LOCALHOST.to_string() }
    } else {
        bind.to_string()
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    while !matches!(http::get_status(&health, port, "/api/stats", Duration::from_secs(4)), Ok(200)) {
        if Instant::now() > deadline {
            return Err("the settings are saved, but the service does not answer after its restart".into());
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    println!("The platmon service is restarted and answers.");
    Ok(true)
}

/// Runs a system command in the C locale: its success and what it printed.
fn output(program: &str, args: &[&str]) -> Option<(bool, String)> {
    let out = Command::new(program).args(args).env("LC_ALL", "C").output().ok()?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    Some((out.status.success(), text.trim().to_string()))
}

#[cfg(not(windows))]
mod os {
    use super::*;

    /// Lets hubs through ufw or firewalld where one is active and takes back the rules of removed; what to tell.
    pub fn firewall(hubs: &[IpAddr], removed: &[IpAddr], port: u16) -> Vec<String> {
        let port = port.to_string();
        let mut notes = Vec::new();
        let mut call = |program: &str, args: &[&str], done: String| match output(program, args) {
            Some((true, _)) => notes.push(done),
            Some((false, why)) => notes.push(format!("{} refused ({}): check port {} there", program, why, port)),
            None => {}
        };
        let changes = || removed.iter().map(|a| (a, false)).chain(hubs.iter().map(|a| (a, true)));
        if output("ufw", &["status"]).is_some_and(|(_, text)| text.contains("Status: active")) {
            for (a, add) in changes() {
                let a = a.to_string();
                let rule = ["allow", "proto", "tcp", "from", &a, "to", "any", "port", &port];
                if add {
                    call("ufw", &[&rule[..], &["comment", "platmon hub"]].concat(), format!("ufw: {} may reach port {}.", a, port));
                } else {
                    call("ufw", &[&["delete"], &rule[..]].concat(), format!("ufw: the rule for {} is removed.", a));
                }
            }
        }
        if output("firewall-cmd", &["--state"]).is_some_and(|(running, _)| running) {
            for (a, add) in changes() {
                let family = if a.is_ipv4() { "ipv4" } else { "ipv6" };
                let rule = format!("--{}-rich-rule=rule family=\"{}\" source address=\"{}\" port port=\"{}\" protocol=\"tcp\" accept",
                                   if add { "add" } else { "remove" }, family, a, port);
                let done = if add { format!("firewalld: {} may reach port {}.", a, port) } else { format!("firewalld: the rule for {} is removed.", a) };
                if output("firewall-cmd", &[&rule]).is_some() { // now; and after its reload or a boot:
                    call("firewall-cmd", &["--permanent", &rule], done);
                }
            }
        }
        notes
    }

    pub fn running() -> bool {
        output("systemctl", &["is-active", "platmon.service"]).is_some_and(|(active, _)| active)
    }

    pub fn restart() -> Result<(), String> {
        match output("systemctl", &["restart", "platmon.service"]) {
            Some((true, _)) => Ok(()),
            Some((_, why)) => Err(format!("the settings are saved, but the restart failed: {}", why)),
            None => Err("the settings are saved, but systemctl cannot be run".into()),
        }
    }
}

#[cfg(windows)]
mod os {
    use super::*;

    const RULE: &str = "name=platmon-hub"; // uninstall-service.cmd deletes it

    /// A program of System32 by its full path: this runs as an administrator, so not whatever PATH finds first.
    fn system32(name: &str) -> String {
        format!("{}\\System32\\{}", std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()), name)
    }

    /// One Windows Firewall rule for all hubs, made anew each time, none without hubs; what to tell.
    pub fn firewall(hubs: &[IpAddr], _: &[IpAddr], port: u16) -> Vec<String> {
        let netsh = system32("netsh.exe");
        let _ = output(&netsh, &["advfirewall", "firewall", "delete", "rule", RULE]); // fails when there is none
        if hubs.is_empty() {
            return vec!["Windows Firewall: the rule platmon-hub is removed.".into()];
        }
        let remote = format!("remoteip={}", list(hubs).replace(' ', ""));
        let local = format!("localport={}", port);
        match output(&netsh, &["advfirewall", "firewall", "add", "rule", RULE, "dir=in", "action=allow", "protocol=TCP", &local, &remote]) {
            Some((true, _)) => vec![format!("Windows Firewall: {} may reach port {} (rule platmon-hub).", list(hubs), port)],
            Some((false, why)) => vec![format!("Windows Firewall refused the rule ({}): allow TCP port {} from {} there.", why, port, list(hubs))],
            None => vec![format!("netsh cannot be run: allow TCP port {} from {} in Windows Firewall.", port, list(hubs))],
        }
    }

    fn state(name: &str) -> bool {
        output(&system32("sc.exe"), &["query", "platmon"]).is_some_and(|(_, text)| text.contains(name))
    }

    pub fn running() -> bool {
        state("RUNNING")
    }

    pub fn restart() -> Result<(), String> {
        let sc = system32("sc.exe");
        let failed = |what: &str| Err(format!("the settings are saved, but the service did not {}: restart it in Services", what));
        let _ = output(&sc, &["stop", "platmon"]);
        let deadline = Instant::now() + Duration::from_secs(30);
        while !state("STOPPED") {
            if Instant::now() > deadline {
                return failed("stop");
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        if output(&sc, &["start", "platmon"]).is_some_and(|(started, _)| started) { Ok(()) } else { failed("start") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ips(text: &str) -> Vec<IpAddr> {
        config::parse_hubs(text).unwrap()
    }

    #[test]
    fn hubs_are_added_and_removed_and_the_bind_follows() {
        let ip = |t: &str| t.parse::<IpAddr>().unwrap();
        let (lo, any) = (ip("127.0.0.1"), ip("0.0.0.0"));
        assert_eq!(change("set", lo, &[], &ips("192.0.2.1")).unwrap(), (any, ips("192.0.2.1")));
        assert_eq!(change("set", any, &ips("192.0.2.1"), &ips("192.0.2.2,192.0.2.1")).unwrap(), (any, ips("192.0.2.1,192.0.2.2")));
        assert_eq!(change("set", lo, &[], &ips("2001:db8::1")).unwrap(), (ip("::"), ips("2001:db8::1")));
        // one of the device's own addresses stays
        assert_eq!(change("set", ip("198.51.100.7"), &[], &ips("192.0.2.1")).unwrap().0, ip("198.51.100.7"));
        assert!(change("set", ip("::"), &[], &ips("192.0.2.1")).is_err());
        assert!(change("set", lo, &ips("192.0.2.1"), &ips("2001:db8::1")).is_err());
        assert!(change("set", any, &ips(&(1..=16).map(|n| format!("192.0.2.{}", n)).collect::<Vec<_>>().join(",")), &ips("192.0.2.17")).is_err());

        let two = ips("192.0.2.1,192.0.2.2");
        assert_eq!(change("unset", any, &two, &ips("192.0.2.1")).unwrap(), (any, ips("192.0.2.2")));
        assert_eq!(change("unset", any, &two, &two).unwrap(), (lo, vec![]));
        assert_eq!(change("unset", any, &two, &[]).unwrap(), (lo, vec![])); // never open to all once the last is gone
        assert_eq!(change("unset", ip("::"), &ips("2001:db8::1"), &[]).unwrap().0, ip("::1"));
        assert!(change("unset", any, &two, &ips("192.0.2.3")).is_err());
    }

    #[test]
    fn only_the_two_lines_of_the_file_change() {
        let text = "; bind = x\r\n[core]\r\nbind_ = 1\r\n[http]\r\n; bind = 0.0.0.0 opens\r\nBind : 127.0.0.1\r\nport = 1\r\nhubs =\r\n[wifi]\r\nbind = 2\r\n";
        assert_eq!(with_key(&with_key(text, "bind", "::"), "hubs", "a, b"),
                   text.replace("Bind : 127.0.0.1", "bind = ::").replace("hubs =", "hubs = a, b"));
        assert_eq!(with_key("[http]\nport = 1", "hubs", "a"), "[http]\nhubs = a\nport = 1");
        assert_eq!(with_key("[http]", "hubs", "a"), "[http]\nhubs = a\n");
        assert_eq!(with_key("[http]\nhubs = b", "hubs", "a"), "[http]\nhubs = a");
        assert_eq!(with_key("[core]\ninterval = 1", "hubs", "a"), "[core]\ninterval = 1\n[http]\nhubs = a\n");
        assert_eq!(with_key("", "hubs", "a"), "[http]\nhubs = a\n");
    }

    #[test]
    fn a_new_token_and_its_hash() {
        let ((a, hash), (b, _)) = (new_token().unwrap(), new_token().unwrap());
        assert!(a != b && a.len() == 32 && a.bytes().all(|c| c.is_ascii_hexdigit()) && hash == sha256::hex(a.as_bytes()));
    }

    #[test]
    fn the_line_for_hub() {
        let ip = |t: &str| t.parse::<IpAddr>().unwrap();
        assert_eq!(line("ab12", ip("192.0.2.7"), 9797, "orin-1"), "http://platmon:ab12@192.0.2.7:9797/#orin-1");
        assert_eq!(line("ab12", ip("2001:db8::7"), 80, "a b"), "http://platmon:ab12@[2001:db8::7]:80/"); // no name that needs escapes
        assert_eq!(address(ip("192.0.2.7"), None), Some(ip("192.0.2.7")));
        assert_eq!(address(ip("127.0.0.1"), Some(ip("192.0.2.1"))), None); // not reachable from there
        assert_eq!(address(ip("0.0.0.0"), None), None);
        assert_eq!(address(ip("0.0.0.0"), Some(ip("127.0.0.1"))), None);
    }

    #[test]
    fn a_registration_request() {
        use std::io::{Read, Write};
        let token = "0123456789abcdef0123456789abcdef";
        assert_eq!(code(token), "276-29A"); // as platmon-hub's tests have it
        let lo: IpAddr = "127.0.0.1".parse().unwrap();
        for (answer, expected) in [("HTTP/1.0 202 Accepted\r\n\r\n", Ok(())), ("HTTP/1.0 503 No\r\n\r\n", Err("it refused")), ("", Err("no answer"))] {
            let hub = std::net::TcpListener::bind((lo, 0)).unwrap();
            let port = hub.local_addr().unwrap().port();
            let served = std::thread::spawn(move || {
                let (mut s, _) = hub.accept().unwrap();
                let (mut got, mut buf) = (String::new(), [0u8; 1024]);
                while !got.ends_with('}') {
                    let n = s.read(&mut buf).unwrap();
                    got.push_str(std::str::from_utf8(&buf[..n]).unwrap());
                }
                s.write_all(answer.as_bytes()).unwrap();
                got
            });
            assert_eq!(ask(lo, port, token, 9797, "orin", Duration::from_secs(5)), expected);
            let got = served.join().unwrap();
            let (head, body) = got.split_once("\r\n\r\n").unwrap();
            assert!(head.starts_with("POST /api/registration HTTP/1.0\r\n") && head.contains(&format!("Content-Length: {}", body.len())));
            assert_eq!(body, format!("{{\"schema_version\": 1, \"name\": \"orin\", \"port\": 9797, \"token\": \"{}\"}}", token));
            assert!(ask(lo, port, token, 9797, "orin", Duration::from_secs(5)).is_err()); // no longer there
        }
        assert_eq!((plain_name("orin-1.lan"), plain_name("a\"b")), ("orin-1.lan".into(), String::new()));
    }

    #[test]
    fn only_the_keys_line_goes() {
        let text = "; key = 1\n[core]\nkey = 2\n[http]\nport = 1\nKey: 3\nkey2 = 4\n; key = 5\nkey = 6\n[wifi]\nkey = 7";
        assert_eq!(without_key(text, "key"), text.replace("Key: 3\n", "").replace("key = 6\n", ""));
    }

    #[test]
    fn a_file_is_replaced_whole_or_left_alone() {
        let dir = std::env::temp_dir().join(format!("platmon-hub-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("platmon.ini");
        let shipped = "; comment\n[http]\nenabled = yes\nbind = 127.0.0.1\nport = 9797\nhubs =\n\n[wifi]\ninterval = 5\n";
        std::fs::write(&path, shipped).unwrap();
        run("set", &ips("192.0.2.1,192.0.2.2"), None, &path, false).unwrap();
        assert_eq!(read(&path).unwrap(), Settings { bind: "0.0.0.0".parse().unwrap(), hubs: ips("192.0.2.1,192.0.2.2"), token: None, port: 9797 });
        run("unset", &[], None, &path, false).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), shipped); // back as it was
        // a token: another each time, kept by set hub, and its line gone with it
        token("set", &path, false).unwrap();
        let first = read(&path).unwrap().token.unwrap();
        token("set", &path, false).unwrap();
        run("set", &ips("192.0.2.1"), None, &path, false).unwrap();
        let both = read(&path).unwrap();
        assert!(both.token.as_ref().is_some_and(|t| *t != first) && both.hubs == ips("192.0.2.1"));
        run("set", &ips("192.0.2.1"), Some(1), &path, false).unwrap(); // both at once: a new token
        let all = read(&path).unwrap();
        assert!(all.token.is_some() && all.token != both.token && all.hubs == both.hubs);
        run("unset", &[], None, &path, false).unwrap();
        token("unset", &path, false).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), shipped);
        // a value continued on the next line would be left half behind
        let odd = "[http]\nbind = 0.0.0.0\nhubs = 192.0.2.1,\n  192.0.2.2\n";
        std::fs::write(&path, odd).unwrap();
        assert!(run("unset", &ips("192.0.2.1"), None, &path, false).unwrap_err().contains("by hand"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), odd);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1); // no file left beside it
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
