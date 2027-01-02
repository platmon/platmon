//! The platmon server (native/README.md) the Debian package, the source installation and the container run.
//! Its collector covers the core groups: CPU, clocks, thermal zones, hwmon, memory, disk,
//! identity, the Jetson extension, DRM GPU and accel NPU, collectors and sensor source ids, and the
//! passive groups Network, Disk I/O and Pressure as the service enables them by default, and the nvidia-smi
//! fallback.
//!
//!   platmon-server collect            one recorded collection 1 s after a first one, as JSON
//!                                     {"stats", "sensors" (with spans), "required", "passive", "clock"}
//!   platmon-server script             fixture tests: for each stdin line "BASE_NS WALL_US", one collection
//!                                     on those clocks (see metadata::set_clocks), one JSON line each
//!                                     ({"error": ...} for a failed collection)
//!   platmon-server loop SECONDS [WARMUP]  collect every 1 s (after WARMUP s, default 3), print own CPU
//!                                     (user/sys %), RSS, collection times and group states as JSON
//!   platmon-server serve [CONFIG] [--frontends LIST] [--web DIR] [--app-version V]
//!                                     the service: platmon.ini, the Sampler, slow
//!                                     groups, history, replay and the HTTP API (src/runtime.rs, src/http.rs)
//!   platmon-server service [CONFIG] [serve's options]
//!                                     Windows only: serve as a service the service control manager runs
//!                                     (platform/windows.rs, run_service)
//!   platmon-server health [CONFIG]    whether the server CONFIG configures answers: GET /api/stats on its
//!                                     address, which it prints as "HOST PORT"; exit 0 on 200, 1 otherwise,
//!                                     2 for a configuration serve refuses (the container's health check)
//!   platmon-server runtime-script     tools/equivalence/runtime_fixture.py: Sampler and slow-group operations with
//!                                     given times and collections, one JSON line per stdin line
// Elsewhere the shared helpers the Linux collectors call have no caller yet.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[cfg(feature = "cache-alloc")]
mod alloc;
mod battery_power;
mod collect;
mod config;
mod elapsed;
mod energy;
mod harness;
mod history;
mod http;
mod hub;
mod metadata;
mod platform;
mod power_estimate;
mod pystr;
mod replay;
mod runtime;
mod sha256;
mod slow;

// shared/: the JSON writer and parser, and /text's screen, which the platmon command prints too
use platmon_shared::{json, render};

use collect::{observe, Collector};
use json::Value;

#[cfg(feature = "cache-alloc")]
#[global_allocator]
static ALLOC: alloc::Cached = alloc::Cached::new();

#[cfg(all(feature = "cache-alloc", feature = "mimalloc"))]
compile_error!("cache-alloc and mimalloc are two allocators: choose one");

#[cfg(feature = "mimalloc")]
#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// The global allocator this binary was built with, for the results.
pub const ALLOCATOR: &str = if cfg!(feature = "cache-alloc") { "cache-alloc" } else if cfg!(feature = "mimalloc") { "mimalloc" } else { "system" };

/// `build-info`: the allocator, also in the binary's own bytes, so that build.sh can check a binary of
/// either target without running it.
pub const ALLOCATOR_MARK: &str = if cfg!(feature = "cache-alloc") { "platmon-server-allocator=cache-alloc;" }
    else if cfg!(feature = "mimalloc") { "platmon-server-allocator=mimalloc;" } else { "platmon-server-allocator=system;" };

/// The application version: the repository's VERSION file, read at build time (the build scripts and the
/// Dockerfile put it beside native/); serve's --app-version overrides it.
fn version() -> &'static str {
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../VERSION")).trim()
}

const USAGE: &str = "usage: platmon-server COMMAND
  serve [CONFIG] [--frontends LIST] [--web DIR] [--app-version V]
                          the service: collect and answer HTTP as CONFIG (platmon.ini) says
  health [CONFIG]         exit 0 when the server CONFIG configures answers /api/stats, 1 if not, 2 if CONFIG is refused
  config-check [CONFIG]   the settings serve would use as JSON; {\"error\": ...}, the reason on stderr and exit 1 if refused
  set hub ADDRESS...      let the machines at these IP addresses read this device: platmon.ini, the firewall, a restart
  set hub ADDRESS... --token
                          and make a token they must send; platmon-hub there is asked to register the device
                          (--hub-port PORT: where it waits, when not on 9788)
  unset hub [ADDRESS...]  no longer let them; without ADDRESS, close the device to every other machine
  get hub                 the addresses set
  set token               make a token that other machines must send from then on, and show it once
  unset token             no longer ask for it
  get token               whether one is set
  collect                 one collection, 1 s after a first one, as JSON
  service [CONFIG] [serve's options]
                          Windows: serve under the service control manager
  --version, --help
Test and measurement commands (native/README.md): script, loop, observe-script, runtime-script, replay-cost,
build-info";

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("--help" | "-h" | "help") => return println!("{}", USAGE),
        Some("--version" | "-V") => return println!("platmon-server {}", version()),
        Some("serve") => return serve(&args[2..]),
        #[cfg(windows)]
        Some("service") => {
            let rest = args[2..].to_vec();
            return platform::run_service(move || serve(&rest));
        }
        Some("runtime-script") => return harness::runtime_script(),
        Some("config-check") => return config_check(&args[2..]),
        Some(verb @ ("set" | "unset" | "get")) => std::process::exit(hub::main(verb, &args[2..])),
        Some("health") => return health(args.get(2).map(String::as_str)),
        #[cfg(target_os = "linux")]
        Some("observe-script") => return harness::observe_script(&args[2..]),
        Some("replay-cost") => return harness::replay_cost(&args[2..]),
        Some("build-info") => return println!("{}", ALLOCATOR_MARK),
        Some("collect") => return harness::collect_command(&args),
        #[cfg(target_os = "linux")]
        Some("script" | "loop") => return harness::collect_command(&args), // elsewhere: the usage, exit 2
        _ => {}
    }
    eprintln!("{}", USAGE);
    std::process::exit(2);
}

/// config-check [CONFIG [PLATFORM [FRONTENDS]]]: the configuration as serve would use it, {"error": ...} and
/// exit 1 if refused (tools/equivalence/config_fixture.py compares it with the recorded answers); empty CONFIG
/// or PLATFORM: none, FRONTENDS: the --frontends value.
fn config_check(args: &[String]) {
    let platform = args.get(1).map(String::as_str).filter(|p| !p.is_empty());
    let frontends = config::frontends(args.get(2).map(String::as_str));
    let out = match config::load(args.first().map(String::as_str).filter(|p| !p.is_empty()), frontends.as_deref()) {
        Ok(cfg) => {
            let mut v = cfg.value(platform);
            if platform.is_none() {
                v.set("levels", cfg.value(None).get("levels").cloned().unwrap_or_default());
            }
            v
        }
        Err(e) => { let mut v = Value::obj(); v.set("error", e.into()); v }
    };
    println!("{}", out.to_string(false));
    if let Some(Value::Str(e)) = out.get("error") {
        eprintln!("platmon-server config-check: error: {}", e);
        std::process::exit(1);
    }
}

/// health [CONFIG]: GET /api/stats where serve would listen with CONFIG (127.0.0.1 for 0.0.0.0, ::1 for ::),
/// within 4 s.
fn health(path: Option<&str>) {
    let cfg = config::load(path, None).unwrap_or_else(|e| { eprintln!("platmon-server health: error: {}", e); std::process::exit(2) });
    let bind = cfg.text("http", "bind");
    let host = match bind.parse::<std::net::IpAddr>() { // every interface: this host's loopback of that family
        Ok(std::net::IpAddr::V4(ip)) if ip.is_unspecified() => "127.0.0.1".to_string(),
        Ok(std::net::IpAddr::V6(ip)) if ip.is_unspecified() => "::1".to_string(),
        _ => bind,
    };
    let port = cfg.int("http", "port");
    println!("{} {}", host, port);
    match http::get_status(&host, port as u16, "/api/stats", std::time::Duration::from_secs(4)) {
        Ok(200) => {}
        Ok(code) => { eprintln!("platmon-server health: /api/stats answered {}", code); std::process::exit(1) }
        Err(e) => { eprintln!("platmon-server health: {}: {}", http::shown(&host, port as u16), e); std::process::exit(1) }
    }
}

/// The slow groups that run, in their order: each that is enabled, the probe only with targets.
fn slow_groups(cfg: &config::Config) -> Vec<&'static str> {
    observe::GROUPS.iter().copied().filter(|g| cfg.flag(g, "enabled") && (*g != "probe" || !cfg.targets.is_empty())).collect()
}

/// serve [CONFIG] [--frontends LIST] [--web DIR] [--app-version V]: the configuration as config::load
/// reads it; the slow groups are on as configured, with their readers (src/collect/linux/observe/).
fn serve(args: &[String]) {
    let (mut path, mut web_dir, mut version, mut frontends) = (None, None, version().to_string(), None);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--web" | "--app-version" | "--frontends" => {
                let value = it.next().unwrap_or_else(|| platform::fatal(2, &format!("serve: {} needs a value", arg))).clone();
                match arg.as_str() {
                    "--web" => web_dir = Some(value),
                    "--app-version" => version = value,
                    _ => frontends = Some(value),
                }
            }
            a if a.starts_with("--frontends=") => frontends = Some(a["--frontends=".len()..].to_string()),
            _ if path.is_none() && !arg.starts_with("--") => path = Some(arg.clone()),
            _ => platform::fatal(2, &format!("serve: unknown argument {}", arg)),
        }
    }
    let names = config::frontends(frontends.as_deref());
    let cfg = config::load(path.as_deref(), names.as_deref()).unwrap_or_else(|e| platform::fatal(2, &format!("platmon-server serve: error: {}", e)));
    platform::exit_on_terminate();
    let interval = cfg.float("core", "interval");
    let mut c = Collector::new((3.0 * interval).max(5.0), [cfg.flag("network", "enabled"), cfg.flag("disk_io", "enabled"),
                                                            cfg.flag("pressure", "enabled")]);
    println!("platmon-server: platform {}, version {}", c.platform, version);
    let source = metadata::clock_source();
    let mut sampler = runtime::Sampler::new(interval, None, runtime::uuid4(), source);
    let slow_names = slow_groups(&cfg);
    let replay = cfg.flag("replay", "enabled").then(|| std::sync::Arc::new(replay::Replay::new(
        sampler.instance_id.clone(), source, &slow_names, cfg.float("replay", "retention"), cfg.int("replay", "max_bytes") as usize)));
    // recent numbers of the published snapshots, in memory only (docs/reference/history.md)
    let history = cfg.flag("history", "enabled").then(|| std::sync::Arc::new(history::History::new(cfg.float("history", "retention"), interval)));
    sampler.replay = replay.clone();
    sampler.history = history.clone();
    let sampler = std::sync::Arc::new(sampler);
    let groups: Vec<std::sync::Arc<slow::Slow>> = slow_names.iter().map(|name| {
        let mut g = slow::Slow::new(name, cfg.float(name, "interval"));
        g.replay = replay.clone();
        g.history = history.clone();
        std::sync::Arc::new(g)
    }).collect();
    let observations = std::sync::Arc::new(slow::Observations { groups: groups.clone(), instance_id: sampler.instance_id.clone(),
                                                                clock_source: source });
    let levels = config::levels_for(&cfg, c.platform);
    let (bind, port) = (cfg.text("http", "bind"), cfg.int("http", "port") as u16);
    let listener = http::bind(&bind, port).unwrap_or_else(|e| platform::fatal(1, &format!("platmon-server: cannot listen on {}: {}", http::shown(&bind, port), e)));
    let s = sampler.clone();
    // a discharging battery's draw in each collection, from the battery group's latest observation
    let battery = groups.iter().find(|g| g.name == "battery").cloned();
    let mut battery_power = battery.as_ref().map(|b| battery_power::BatteryPower::new(b.stale_ns()));
    std::thread::Builder::new().name("sampler".into()).spawn(move || {
        static STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        s.run(|| c.collect().map(|mut col| {
            if let (Some(b), Some(bp)) = (&battery, &mut battery_power) {
                bp.add(&mut col, b.latest().as_deref(), metadata::clock());
            }
            col.to_value()
        }), &STOP)
    }).expect("cannot start the sampler");
    for g in &groups {
        #[cfg(target_os = "linux")]
        let read = if g.name == "processes" && cfg.flag("processes", "power_estimate") {
            let s = sampler.clone();
            observe::processes_estimating(&cfg, Box::new(move || s.current_value(metadata::clock)))
        } else {
            observe::reader(&g.name, &cfg)
        };
        #[cfg(not(target_os = "linux"))]
        let read = observe::reader(&g.name, &cfg);
        g.start(if g.name == "battery" { battery_power::reader(read) } else { read });
    }
    println!("platmon http on {}", http::shown(&bind, port));
    if !cfg.hubs.is_empty() {
        println!("platmon hubs: only this device and {} are answered", cfg.hubs.iter().map(|h| h.to_string()).collect::<Vec<_>>().join(", "));
    }
    let web = cfg.flag("http", "web").then_some(web_dir.clone()).flatten();
    match (&web, cfg.flag("http", "web")) {
        (Some(dir), _) if !std::path::Path::new(dir).join("index.html").is_file() =>
            println!("platmon web page: not installed in {} (the platmon-frontend package); / answers 404, the API is on", dir),
        (Some(dir), _) => println!("platmon web page at / from {}", dir),
        (None, true) => println!("platmon web page: off, no --web DIR given (API only)"),
        (None, false) => println!("platmon web page: off, web = no (API only)"),
    }
    let mut server = http::Server::new(sampler, observations, web, version, levels);
    server.hosts = Some(cfg.hosts.clone());
    server.hubs = cfg.hubs.clone();
    server.token = cfg.token.clone();
    if server.token.is_some() {
        println!("platmon token: asked of every other machine");
    }
    std::sync::Arc::new(server).serve(listener);
}

// tests/collector/test_storage.py test_slow_groups_and_history_follow_configuration, ported
// (docs/development/python-test-port.md).
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_the_version_file() {
        let parts: Vec<&str> = version().split('.').collect();
        assert!(parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())), "{:?}", version());
    }

    #[test]
    fn slow_groups_and_history_follow_configuration() {
        const BAT: (&str, f64) = ("battery", 60.0); // on by default, like storage and wifi
        let cases: [(Option<&str>, Vec<(&str, f64)>, bool); 12] = [
            (None, vec![("storage", 30.0), ("wifi", 5.0), BAT], true),
            (Some("[storage]\ninterval = 60\n"), vec![("storage", 60.0), ("wifi", 5.0), BAT], true),
            (Some("[storage]\nenabled = no\n"), vec![("wifi", 5.0), BAT], true),
            (Some("[wifi]\nenabled = no\n"), vec![("storage", 30.0), BAT], true),
            (Some("[battery]\nenabled = no\n"), vec![("storage", 30.0), ("wifi", 5.0)], true),
            (Some("[battery]\ninterval = 120\n"), vec![("storage", 30.0), ("wifi", 5.0), ("battery", 120.0)], true),
            (Some("[storage]\nenabled = no\n[wifi]\nenabled = no\n[battery]\nenabled = no\n[history]\nenabled = no\n"), vec![], false),
            (Some("[probe]\ntargets = 127.0.0.1:9797\n"), vec![("storage", 30.0), ("wifi", 5.0), BAT, ("probe", 10.0)], true),
            (Some("[probe]\nenabled = no\ntargets = 127.0.0.1:9797\n"), vec![("storage", 30.0), ("wifi", 5.0), BAT], true),
            (Some("[probe]\ntargets = , ,\n"), vec![("storage", 30.0), ("wifi", 5.0), BAT], true),
            // off by default (docs/reference/processes.md); after probe in the groups' order
            (Some("[processes]\nenabled = yes\n"), vec![("storage", 30.0), ("wifi", 5.0), BAT, ("processes", 5.0)], true),
            (Some("[processes]\nenabled = yes\ninterval = 10\n[probe]\ntargets = 127.0.0.1:9797\n"),
             vec![("storage", 30.0), ("wifi", 5.0), BAT, ("probe", 10.0), ("processes", 10.0)], true)];
        let path = std::env::temp_dir().join(format!("platmon-server-slow-{}.ini", std::process::id()));
        for (text, groups, history) in cases {
            if let Some(t) = text {
                std::fs::write(&path, t).unwrap();
            }
            let cfg = config::load(text.map(|_| path.to_str().unwrap()), None).ok().unwrap();
            let got: Vec<(&str, f64)> = slow_groups(&cfg).into_iter().map(|g| (g, cfg.float(g, "interval"))).collect();
            // a group this platform has no reader for is not started (processes on Windows)
            let groups: Vec<(&str, f64)> = groups.into_iter().filter(|(g, _)| observe::GROUPS.contains(g)).collect();
            assert_eq!(got, groups, "{:?}", text);
            assert_eq!(cfg.flag("history", "enabled"), history, "{:?}", text);
        }
        let _ = std::fs::remove_file(&path);
    }
}
