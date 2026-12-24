//! `set hub`, `unset hub` and `get hub`: the machines [http] hubs lets read this device, written to platmon.ini
//! with the bind address that goes with them; for the installed service also its firewall rule and restart. The
//! platmon command passes these on to the server beside it, so a device without the command has them too.
use crate::{config, http};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const USAGE: &str = "usage: platmon set hub ADDRESS...      let these machines read this device (added to those already set)
       platmon unset hub [ADDRESS...]  no longer let them; without ADDRESS, close the device to every other machine
       platmon get hub                 the addresses set, one a line
Changing them needs root (sudo) or an administrator. ADDRESS is an IP address of the machine that runs
platmon-hub, or a browser. --config FILE: only edit FILE, without the firewall and the restart.";

/// The installed service's configuration.
fn installed_config() -> PathBuf {
    #[cfg(windows)]
    return std::env::current_exe().unwrap_or_default().with_file_name("platmon.ini");
    #[cfg(not(windows))]
    PathBuf::from("/etc/platmon/platmon.ini")
}

/// The command: verb is set, unset or get, args what follows it. The exit status: 0 done, 1 not done, 2 wrong use.
pub fn main(verb: &str, args: &[String]) -> i32 {
    let (mut path, mut words, mut it) = (None, Vec::new(), args.iter());
    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" => { println!("{}", USAGE); return 0 }
            "--config" => match it.next() {
                Some(p) => path = Some(PathBuf::from(p)),
                None => { eprintln!("{}\nplatmon {}: error: --config needs a file", USAGE, verb); return 2 }
            },
            _ => words.push(a.as_str()),
        }
    }
    let usage = |why: &str| { eprintln!("{}\nplatmon {}: error: {}", USAGE, verb, why); 2 };
    if words.first() != Some(&"hub") {
        return usage(&format!("only hub can be {}, e.g. platmon {} hub", if verb == "get" { "read" } else { verb }, verb));
    }
    let addresses = match config::parse_hubs(&words[1..].join(",")) {
        Ok(a) => a,
        Err(e) => return usage(&e),
    };
    if verb == "set" && addresses.is_empty() || verb == "get" && !addresses.is_empty() {
        return usage(if verb == "set" { "which address?" } else { "get hub takes no address" });
    }
    let installed = path.is_none();
    match run(verb, &addresses, &path.unwrap_or_else(installed_config), installed) {
        Ok(()) => 0,
        Err(e) => { eprintln!("platmon {} hub: {}", verb, e); 1 }
    }
}

fn list(addresses: &[IpAddr]) -> String {
    addresses.iter().map(IpAddr::to_string).collect::<Vec<_>>().join(", ")
}

/// Who can read a service with this bind address and these hubs.
fn readers(bind: IpAddr, hubs: &[IpAddr]) -> String {
    if bind.is_loopback() {
        "only this device can read it".into()
    } else if hubs.is_empty() {
        format!("no hub is set and platmon listens on {}: every machine that reaches it can read it", bind)
    } else {
        format!("only this device and {} can read it", list(hubs))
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
        } else if inside && !t.starts_with([';', '#']) && t.split(['=', ':']).next().is_some_and(|k| k.trim_end().eq_ignore_ascii_case(key)) {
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

/// The settings a command changes, as the server reads them from path.
fn read(path: &Path) -> Result<(IpAddr, Vec<IpAddr>, u16), String> {
    let cfg = config::load(Some(&path.to_string_lossy()), None)?;
    let bind = cfg.text("http", "bind").parse().map_err(|_| "[http] bind is not an address".to_string())?;
    Ok((bind, cfg.hubs.clone(), cfg.int("http", "port") as u16))
}

/// Writes bind and hubs to the configuration at path: a new file beside it, which the server must read as meant,
/// takes its place, so a failure or a power cut leaves the old one.
fn write(path: &Path, bind: IpAddr, hubs: &[IpAddr]) -> Result<(), String> {
    let path = path.canonicalize().map_err(|e| format!("{}: {}", path.display(), e))?; // a link stays a link
    let denied = |e: std::io::Error| if e.kind() == std::io::ErrorKind::PermissionDenied {
        format!("{}: permission denied; {}", path.display(), if cfg!(windows) { "use a terminal opened with Run as administrator" } else { "run it with sudo" })
    } else {
        format!("{}: {}", path.display(), e)
    };
    let text = std::fs::read_to_string(&path).map_err(denied)?;
    let text = with_key(&with_key(&text, "hubs", &list(hubs)), "bind", &bind.to_string());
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
            Ok((b, h, _)) if b == bind && h == hubs => std::fs::rename(&new, &path).map_err(denied),
            _ => Err(format!("{}: could not change it safely; set [http] bind = {} and hubs = {} there by hand", path.display(), bind, list(hubs))),
        }
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    written
}

fn run(verb: &str, addresses: &[IpAddr], path: &Path, installed: bool) -> Result<(), String> {
    let (bind, hubs, port) = read(path)?;
    if verb == "get" {
        if hubs.is_empty() {
            println!("{}", readers(bind, &hubs));
        }
        hubs.iter().for_each(|h| println!("{}", h));
        return Ok(());
    }
    if verb == "unset" && hubs.is_empty() && addresses.is_empty() {
        println!("Nothing to unset: {}.", readers(bind, &hubs));
        return Ok(());
    }
    let (new_bind, after) = change(verb, bind, &hubs, addresses)?;
    write(path, new_bind, &after)?;
    println!("{}: {}.", path.display(), readers(new_bind, &after));
    if !installed {
        println!("Restart the service that reads this file.");
        return Ok(());
    }
    let removed: Vec<IpAddr> = hubs.iter().copied().filter(|h| !after.contains(h)).collect();
    for note in os::firewall(&after, &removed, port) {
        println!("{}", note);
    }
    if !os::running() {
        println!("The platmon service is not running; this applies when it starts.");
        return Ok(());
    }
    os::restart()?;
    let health = if new_bind.is_loopback() || new_bind.is_unspecified() {
        if new_bind.is_ipv4() { Ipv4Addr::LOCALHOST.to_string() } else { Ipv6Addr::LOCALHOST.to_string() }
    } else {
        new_bind.to_string()
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    while !matches!(http::get_status(&health, port, "/api/stats", Duration::from_secs(4)), Ok(200)) {
        if Instant::now() > deadline {
            return Err("the settings are saved, but the service does not answer after its restart".into());
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    println!("The platmon service is restarted and answers.");
    if verb == "set" {
        println!("Add this device in platmon-hub as http://{}", if new_bind.is_unspecified() { format!("<this device's address>:{}", port) } else { http::shown(&new_bind.to_string(), port) });
    }
    Ok(())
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
    fn a_file_is_replaced_whole_or_left_alone() {
        let dir = std::env::temp_dir().join(format!("platmon-hub-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("platmon.ini");
        let shipped = "; comment\n[http]\nenabled = yes\nbind = 127.0.0.1\nport = 9797\nhubs =\n\n[wifi]\ninterval = 5\n";
        std::fs::write(&path, shipped).unwrap();
        run("set", &ips("192.0.2.1,192.0.2.2"), &path, false).unwrap();
        assert_eq!(read(&path).unwrap(), ("0.0.0.0".parse().unwrap(), ips("192.0.2.1,192.0.2.2"), 9797));
        run("unset", &[], &path, false).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), shipped); // back as it was
        // a value continued on the next line would be left half behind
        let odd = "[http]\nbind = 0.0.0.0\nhubs = 192.0.2.1,\n  192.0.2.2\n";
        std::fs::write(&path, odd).unwrap();
        assert!(run("unset", &ips("192.0.2.1"), &path, false).unwrap_err().contains("by hand"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), odd);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1); // no file left beside it
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
