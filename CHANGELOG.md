# Changelog

Versions use MAJOR.MINOR.PATCH. The application version is defined once in
`VERSION`; Debian packaging revisions use a separate `-N` suffix.
API schema versions are independent of release versions.

## 1.14.0 — 2027-01-02

On Windows, a live view in the terminal like the one on Linux, a menu on the tray's icon and the tray right after
the installation; on Linux, the capacity of btrfs filesystems and of a separate `/home`; on both, a token that other
machines must send, for the devices where one is set. The HTTP API's schema versions are unchanged from 1.13.0, and
without a token its answers are too; `platmon.ini` gains one key, `[http] token_sha256`, empty by default.

- **A token per device, off by default.** `sudo platmon set hub <the Hub's address> --token` opens the device to the
  Hub, makes a token and asks platmon-hub there to register the device, to be approved on its page (`--hub-port` when
  it does not wait on 9788); it also prints one line to paste instead. `sudo platmon set token` makes the token alone.
  From then on platmon-hub or a browser on another machine must send it, or gets 401. The device itself needs none.
  `platmon unset token` takes it back, `platmon get token` tells whether one is set. `platmon.ini` gains `[http]
  token_sha256`, the token's SHA-256. It needs platmon-hub 1.4.0, does not encrypt the traffic, and the `platmon`
  command, the tray and the Prometheus exporter cannot send it yet ([how](docs/guides/deployment.md#a-token)). Run
  `unset token` before going back to an older release.
- **Storage: btrfs filesystems have their capacity.** Mounted as a subvolume (Fedora's default layout), a btrfs
  filesystem was listed with "capacity unknown" and the storage group was `partial` (`mount_changed`).
- **Storage: a separate `/home` filesystem is listed.** The packaged unit hid `/home` from the service
  (`ProtectHome=yes`), so its filesystem was missing from every view. The unit now has `ProtectHome=read-only`, with
  `/root` and `/run/user` still inaccessible; the service reads the filesystem's size there, never a file.
- **Windows: `platmon` shows the live view.** In Windows Terminal or a console window it is the same screen as on Linux:
  views switched with `1`-`7`, `Tab` or the arrow keys, scrolled, `q` to quit, and the terminal as it was afterwards.
  Before, it printed every section again each second, and in a window shorter than that the top of each one piled up in
  the scrollback, like a log. `--once`, pipes and files are unchanged.
- **Windows: the tray appears right after the installation.** A double-clicked installer starts it as it finishes, for the
  user at the desktop and without administrator rights; before, it came with the next login only. `msiexec /qn` still
  starts none, but an upgrade with it starts a tray that was running again (from this release's tray on).
- **Windows: a menu on the tray's icon.** A right click shows **Open platmon** (what a click does), **Select
  interface**, **Check for updates** and **Exit**. The interface is **Browser** (the default) or **Terminal** (the
  `platmon` command); a click opens the checked one. **Exit** ends the tray and, with administrator rights, stops
  this device's service until Windows starts again; another device's service goes on.
- **Windows: "Check for updates" in that menu** asks GitHub whether a newer release exists and opens its page. platmon asks only when it is chosen, never by itself,
  sends no version or device data, and installs nothing.
- **Windows: one tray per host.** Starting `platmon-tray` again replaces the one running instead of adding a second icon.

## 1.13.0 — 2026-12-24

**One change can need action:** on Linux the service now listens on `127.0.0.1` by default, so a device that
platmon-hub, a browser or the `platmon` command reads from another machine can stop answering them after the
upgrade. The second entry says which devices and how to open one again. Also GPU memory and several GPUs, more
of the collected values on every screen, and security fixes. The HTTP API's schema versions are unchanged from
1.12.0 (every change to it is an added key); `platmon.ini` gains one key, `[http] hubs`, empty by default.

- **`platmon set hub ADDRESS...`, `platmon unset hub [ADDRESS...]`, `platmon get hub`** let platmon-hub (or a browser)
  on the named machines read a device, up to 16 of them, and no other machine: they write the new `[http] hubs` key
  and `bind` to `platmon.ini`, add or remove the rule of ufw, firewalld or Windows Defender Firewall where active, and
  restart the service. With `hubs` set, the server itself closes connections from any other address. Empty,
  the default, changes nothing: `bind` alone decides. `platmon-server` has the same commands for a device without
  `platmon-frontend`. `set`, `unset` and `get` as the first argument are now commands: a host of that name is
  `set:9797`. A release before this one refuses a `platmon.ini` that has the `hubs` key: remove it before a downgrade.
- **The service listens on `127.0.0.1` by default on Linux too** (`[http] bind`, before `0.0.0.0`): a new
  installation answers the device itself only, until it is opened. **An upgrade changes a device whose
  `platmon.ini` was never edited, or has no `bind` line: platmon-hub, browsers and the `platmon` command on
  other machines can no longer read it.** The package prints a notice when that happens. To open it again, run
  `sudo platmon set hub <address of the reading machine>`, or use a VPN address or an SSH tunnel
  (`docs/guides/deployment.md`, "Reading a device from another machine"). An edited `platmon.ini` with
  `bind = 0.0.0.0` keeps it, and so does a source installation, whose file has that line; the Docker container
  follows the checkout's `platmon.ini`. On Windows the shipped file already said `127.0.0.1`; deleting the line
  there no longer opens the service.
- **Docker:** `deploy/docker/compose.yaml` runs the container with `no-new-privileges`, without capabilities and
  with a read-only root file system. The host's setuid programs, visible in the read-only mount of its root,
  could otherwise have given a compromised server the container's root.
- **Security: control characters in reported names** no longer reach the terminal. The `platmon` command (live
  view, `--once`, `measure`) and `/text` show each one as `?`, so a server the command reads, or a name on
  the device, cannot send the terminal an escape sequence. `/api/` answers are unchanged.
- **Web page: Needs attention no longer misses warnings on Overview.** A full second disk, a low battery or a
  weak Wi-Fi signal appeared only after opening its view; the page now asks for `/api/observations` on every
  view, at most every 10 s, as the terminal client does.
- **A slow `nvidia-smi` no longer slows every reading, or hides the GPU.** It ran inside each collection with a
  0.5 s limit: one that took longer delayed all readings by that much and never gave a GPU value. It now runs on
  its own thread, with a 2 s limit; a collection waits at most 0.1 s and otherwise uses the last answer.
- **GPU memory, and every GPU.** `gpu` has `memory_used` and `memory_total` (bytes) for NVIDIA, AMD and Windows
  GPUs, and a device with several GPUs lists them all in the new `gpus`. On Linux, NVIDIA GPUs also give their
  name and, in `temperature`, their temperature. A second GPU that powers itself down when idle is not read, so
  that platmon does not keep it awake.
- The NVIDIA GPU's `power` and `power_limit` have the `sensor_meta` records 1.12.0 described. Without them, every
  snapshot of such a device counted its data age from the start of the collection.
- **More of what is collected is shown.** The web page, the terminal client and `/text` show GPU memory, GPU power
  and its limit, the energy totals in Wh, every GPU of a device that has several, and the busiest processes where
  `[processes]` is enabled.
- **Prometheus exporter:** GPU power, power limit, memory and energy, the rails' energy
  (`platmon_energy_joules_total`), and the other GPUs with a `gpu` label. Existing series keep their labels.

## 1.12.0 — 2026-12-20

Energy: what each power reading covers, a running energy total beside it, CPU energy from RAPL on x86 Linux,
a discharging battery as a power reading, the NVIDIA GPU's power, and `platmon measure -- COMMAND` to report
the energy of a command's run. Also the NPU on Windows and an experimental per-process power estimate (off by
default). The HTTP API's schema versions are unchanged from 1.11.0 (every change below is an added key or
value); `platmon.ini` gains one key, `[processes] power_estimate`, default `no`.

- **What each power reading covers** (#258): `/api/stats` adds `power_scope` (the keys of `power`, each
  `input`, `package`, `component` or `null`) and `power_parent` (a component's input or package). Known
  today: the Jetson Orin Nano / NX and Xavier NX INA3221 rails, RAPL zones and a battery; every other reading
  is `null`, never guessed. Add only `input` readings for a board's total. The web page and the `platmon`
  command show "Total input" where a board has input readings, no total beside a Jetson's input rail (the
  "Sum of rails" counted it twice, #256), and the plain sum as before where no scope is known.
- **Energy totals** (#260): `/api/stats` adds `energy` (the keys of `power`) and `gpu.energy`, each
  `{"joules", "method", "since", "covered_s", "gaps"}`: the energy used between two answers is the
  difference of their `joules`. `integrated` totals are trapezoids between reads; a failed collection, a
  missing reading or reads too far apart is a gap, never bridged; a restart or another sensor starts again.
  Not kept in `/api/history`; `/api/samples` records are about 100 bytes larger per power reading.
- **`platmon measure [host] [--idle SECONDS] -- COMMAND [ARGS...]`** (#270): runs the command and prints, on
  stderr, each reading's joules, window and average watts over its run from the service's totals, and the
  sum of the `input` readings where there are several. A run shorter than two collections, a restart or a gap
  prints "no measurement"; a service with no power reading or from 1.11.0 or earlier is refused before the
  command runs. Exits with the command's code. `measure` as the first argument is the subcommand: a host
  named `measure` is `measure:9797`.
- **CPU energy from RAPL** (#271): on Intel and AMD x86 Linux hosts each powercap zone is a power reading
  (`RAPL package-0`, `package`; its `core` and `uncore`, `component`; `dram`, `null`; `psys`, `input`),
  and its energy total is the hardware counter's difference (`method` `counter`). `energy_uj` is
  root-only on current kernels: until access is granted, the zones are left out with `permission_denied`.
  [Deployment](docs/guides/deployment.md#cpu-energy-rapl) describes a dedicated group and its risk
  (PLATYPUS, CVE-2020-8694/8695).
- **A discharging battery is a power reading** (#272, #276): `power["battery BAT0"]`, `input` (or `null`
  beside another input), copied from the battery observation's latest reading, with a total integrated
  between the battery group's own reads; its `sensor_meta` record is `held` (`read: null`). While it charges
  or is full, the reading and its total are left out. The battery observation adds `power_changed_at`.
- **The NVIDIA GPU's power** (#257, #259): the NVIDIA `gpu` entry adds `power` and `power_limit` in watts from
  the `nvidia-smi` query platmon already runs, with their `sensor_meta` records; `null` where the driver does
  not report them (the Jetson's `nvidia-smi`).
- **The NPU on Windows** (#269): the first compute-only adapter (how Windows lists an NPU) is `npu`, with
  Task Manager's usage, its clocks and the driver's description (`provider` `pdh_gpu_engine`); `null`,
  `not_detected`, without one.
- **Per-process power estimate, experimental** (#273, #276): `[processes] power_estimate = yes` adds
  `power_estimate` to the processes observation: the device's power above the lowest of the last 10
  minutes, split by each listed process's CPU share: a ranking of who drives the power, not watts to bill.
  On a Jetson Orin Nano its total was within about 1 % of `VDD_IN` and CPU-bound work was attributed well;
  GPU work is not, and no x86 host was checked ([processes.md](docs/reference/processes.md)).
- **The tray shows platmon's icon** (#267), drawn in the state's color, and its tooltip starts with
  `platmon` (and the device's name for another device).
- **A PC's model** (#268): a firmware default such as "System Product Name" or "To be filled by O.E.M." is
  no name, and the model falls back to the main board's name (Linux and Windows).

## 1.11.0 — 2026-11-23

The frontends in one package with no Python: `platmon-cli` is renamed `platmon-frontend` and holds the web
page, the `platmon` command as a native binary and a new tray, `platmon-tray`, on Linux and Windows. From
1.10.0 run `sudo apt full-upgrade` or `sudo apt install platmon-frontend` (below). The HTTP API's schema
versions and the `platmon.ini` keys and defaults are unchanged from 1.10.0; `/api/status` adds `version`, and
`/` answers 404 when the page is not installed.

- **The tray, `platmon-tray [host[:port]]`**: a service's state as one icon (ok, warning, critical, not
  reachable, from the same levels and attention list as the web page and the command), the host and the state
  with the readings (`CPU 23% · RAM 41% · 52°C`) or up to three attention entries as its tooltip; a click
  opens the web page. It asks `/api/status` and `/api/stats` every 10 s and `/api/observations` every 60 s,
  and never controls the service. Linux: a StatusNotifierItem on the D-Bus session bus (KDE, XFCE, Cinnamon;
  GNOME with the AppIndicator extension), in `platmon-frontend` with `man platmon-tray`; it starts only for a
  user who runs `platmon-tray --autostart` (`~/.config/autostart`), and exits with code 3 where no
  StatusNotifierWatcher runs. Windows: `platmon-tray.exe` in the zip and the installer, which starts it at
  every user's login (HKLM `Run`, removed on uninstall); `--autostart` writes the user's own `Run` value.
  `BUILD.json` adds `tray_sha256` and `windows_tray_sha256`.
- **The `platmon` command is a native binary**, built from `native/` beside the server, in place of
  `frontends/cli.py`: no Python is needed anywhere any more. Its package, `platmon-frontend` (below), is one
  per architecture, without the `python3` dependency. The Windows zip and installer ship `platmon.exe` in place of `cli.py` and `platmon.cmd`, on the `PATH` as before.
  `scripts/install-cli.sh` installs the binary `native/build.sh` built. `BUILD.json` adds `command_sha256` and
  `windows_command_sha256`. Its options, exit codes, messages and screens are unchanged (they were compared
  with `cli.py` byte for byte on 12 snapshots, 23 failures, 4552 screens and 350 key presses), except:
  - proxies: it ignores `http_proxy` and the other proxy variables and connects to the device directly;
  - names: it resolves host names without the system's NSS modules, so an mDNS `.local` name needs the
    device's address instead;
  - a failure the command does not explain (an invalid port, a malformed host) is one line where Python printed
    a traceback ending in it.
- **`platmon-cli` is renamed `platmon-frontend` and holds the web page too**: `platmon` is the server, its
  unit and `platmon.ini`, and recommends `platmon-frontend`, which has the page (`/usr/share/platmon`, the same
  path) and the `platmon` command: `platmon-frontend_VERSION-1_{amd64,arm64,armhf}.deb` and
  `platmon-frontend-VERSION-1.{x86_64,aarch64}.rpm` in place of `platmon-cli_VERSION-1_all.deb` and
  `platmon-cli-VERSION-1.noarch.rpm`. No transitional package: from 1.10.0 run `sudo apt full-upgrade` or
  `sudo apt install platmon-frontend` (`apt upgrade` and `apt-get upgrade` keep `platmon` back while
  `platmon-cli` is installed); `dpkg -i` of the new `platmon` and `platmon-frontend` files together and
  `dnf upgrade` replace `platmon-cli` by themselves. Rolling `platmon` back to 1.10.0 removes `platmon-frontend`. The Windows zip and
  installer and the container are unchanged.
- **Without the page installed** (`--no-install-recommends`), `/` answers 404 with one line naming
  `platmon-frontend` (it closed the connection without an answer), the API answers as always, and the start
  log says the page is not installed.
- **`/api/status` adds `version`**, the platmon version the server runs (`schema_version` stays 1). The web
  page reads its version and its levels from `/api/status` instead of having the server fill them into
  `index.html`; when `/api/status` cannot be read it keeps its default levels and shows "platmon version
  unknown".
- **The server serves its web directory without a list of files**: any regular file there whose type it
  knows from the extension (`.html`, `.js`, `.css`, `.svg`, `.json`, `.png`, `.ico`, `.woff2`), with the
  page's headers. A path with `..`, `%`, a hidden file, a symbolic link, a directory or a file of another type
  answers 404.
- The server's refusal of a `[terminal]` section no longer names `frontends/cli.py`.
- Development: `native/` is a Cargo workspace (the server, a `shared` crate with the JSON code and `/text`'s
  renderer, and the `frontend` crate with the command), so the frontend cannot use the server's modules.

## 1.10.0 — 2026-11-21

Windows 11 supported, with an installer; three changes to the HTTP server on every platform; a Prometheus
exporter beside it (`scripts/prometheus_exporter.py`). The HTTP API's schema versions and the `platmon.ini`
keys and defaults are unchanged from 1.9.0; `[http] bind` now also takes an IPv6 address, a query string on
a path without parameters is ignored instead of answering 404, and one client address may hold at most 8 of
the 32 connections.

- **Windows is supported** on Windows 11 x86_64, after the promotion plan's checks on a laptop and a desktop
  (failures and recovery, the deployment checks and an upgrade, a 24 h soak, `hub_check.py`, Windows restarts,
  S3 and hibernation; `docs/development/remaining-work.md`). The zip is `platmon-VERSION-windows-x86_64.zip`,
  without `-experimental`, and its README states the supported scope; the release no longer requires the
  changelog to call it experimental. Not checked: Windows 10, more than 64 CPUs, an AMD CPU. Windows reports no
  CPU temperature, pressure, power rails, fans or power mode.
- **Windows:** an installer, `platmon-VERSION-windows-x86_64.msi`, beside the zip. It installs
  the server, `platmon.ini` (127.0.0.1), the web page and the `platmon` command in `C:\Program Files\platmon`,
  the service `platmon` with the guide's recovery actions, the event log source and the folder on the system
  `PATH`; a newer one upgrades it keeping an edited `platmon.ini`, an older one refuses, and removal leaves
  `platmon.ini`. It is built with Windows Installer itself (`scripts/packaging/package_msi.py`), not WiX, and
  is not signed. CI installs, upgrades, downgrades and removes it on its Windows runner.
- Prometheus (#198): `scripts/prometheus_exporter.py`, a standard-library exporter outside the server, reads
  `/api/stats` and `/api/observations` at each scrape and answers `/metrics` (`platmon_*`: CPU, GPU, NPU,
  memory, temperatures, power rails, fans, network and disk counters, PSI, filesystems, Wi-Fi, batteries,
  the probe). The server serves no `/metrics`; the decision, the metrics and a systemd unit are in
  `docs/guides/prometheus.md`.
- IPv6 is served (#197): `[http] bind` takes an IPv6 address (`::` for every IPv6 interface, `::1`, or one of
  the device's addresses, without brackets), where `config-check` refused it with "IPv6 is not served". An
  IPv6 `bind` serves IPv6 only, on Linux and Windows alike (`IPV6_V6ONLY`); the default stays `0.0.0.0`.
  `platmon-server health` asks `::1` for `bind = ::`, and the server's messages write the address as
  `[::]:9797`. A link-local address with a zone (`fe80::1%eth0`) is refused.
- A query string on a path that takes no parameters is ignored (#199): `/api/stats?x=1`, `/api/status?pretty`,
  `/text?x` and the web page's files answer as without it, where they answered 404. Tools that add one to
  bypass a cache or to tag a request get the reading. `/api/history` and the replay endpoints still answer 400
  to parameters they do not know.
- The HTTP server takes at most 8 of its 32 connections from one client address (#196): a host that opened
  32 idle connections held every slot until their 10 s deadline, closing the web page's, the `platmon`
  command's and platmon-hub's connections meanwhile. Hub polls a node with at most two connections at once.

- **Windows:** the x86_64 zip is easier to start. `platmon-server.exe` links the C runtime
  statically, so the Visual C++ Redistributable is no longer needed. The zip adds `start.cmd`, which serves
  the folder's `platmon.ini` and web page as the user and opens the page in the browser, and
  `install-service.cmd` / `uninstall-service.cmd`, run as administrator, which install, upgrade or remove the
  Windows service `platmon` in `C:\Program Files\platmon`, keeping an edited `platmon.ini`. The install script
  sets the guide's recovery actions, registers the event log source and copies the `platmon` command with the
  server. CI runs all three on its Windows runner, and the packager refuses a server that imports the Visual
  C++ runtime.

## 1.9.0 — 2026-11-18

The experimental Windows service's failures, shutdown and memory, the `platmon` command in its zip, and two
fixes on every platform (the plain screen on output that is not UTF-8, an unknown battery cycle count). The
HTTP API's schema versions, the `platmon.ini` keys and defaults and the command's options are unchanged from
1.8.2; on Linux the server's answers change only for a battery with a cycle count of -1.

- CI checks every build against platmon-hub 1.2.0 (`native/tools/equivalence/hub-requirements.txt`, pinned by
  its PyPI wheel hash), which reads what platmon 1.4.0–1.8.2 added. The compatibility table has a 1.2.0 column:
  `hub_contract.py` with Hub 1.2.0 passed against the released 1.4.0 to 1.8.2 servers.
- `platmon --once` and the plain screen no longer fail with `UnicodeEncodeError` when their output is not
  UTF-8, as a pipe or a file on Windows is (the locale's code page, such as cp949): the bars are drawn with
  `#` as the live view does without UTF-8, and a character the code page lacks prints as `?`. UTF-8 output
  does not change.
- Battery: a `cycle_count` of -1, ACPI's "unknown" count as the kernel shows it (Hyper-V's virtual battery
  under WSL, for one), is `null` instead of an `invalid_data` issue that made the battery group `partial`.
  Other negative values are still `invalid_data`.
- **Experimental (Windows):** the service says why it stopped. A configuration it refuses or a port it
  cannot listen on goes to the Application event log (source `platmon`, event 1) and the stop carries the
  exit code as the service's own (`SERVICE_EXIT_CODE` 2 or 1); a panic goes there too (event 2). The zip's
  README and the guide add the recovery actions (`sc.exe failure`, `failureflag`): a crash or an error exit
  restarts it after 5 s, as `Restart=on-failure` does on Linux. Linux does not change.
- **Windows wording:** with the Windows server (network scope `host`), `/text`, `platmon --once` and the web
  page's Network caption say "this host" where they said "this process's network namespace", which Windows
  does not have. On Windows, `platmon` names `sc.exe query platmon` and the event log when the local service
  is not running, in place of systemctl and journalctl. Linux output does not change.
- **Experimental (Windows):** the zip has the `platmon` command: `cli.py` (the terminal client, as in the
  source) and `platmon.cmd`, which runs it with the Python 3.9+ on `PATH`, as `platmon-cli` needs on Linux.
  The zip's README and the guide show how to put the folder on the user's `PATH`, and how to register the
  event log source once (the .NET Framework message file Windows includes) so that Event Viewer shows the
  service's messages without the note that their description cannot be found.
- **Experimental (Windows):** restarting or shutting down Windows stops the service cleanly. It ended itself on
  the console's shutdown notice before reporting the stop, so the service control manager logged it as ended
  unexpectedly (System log, event 7034) and counted a failure toward its recovery actions at every restart.
- **Experimental (Windows):** the server uses the segment heap (Windows 10 2004 and later), named in a
  manifest embedded in `platmon-server.exe`. With the default heap, its memory after bursts of concurrent
  pollers settled anywhere between about 31 and 65 MB under the same load, as the heap kept freed memory;
  with the segment heap it settled at 23 to 38 MB and used less CPU (native/README.md). Linux does not change.

- **Experimental:** the Windows x86_64 zip, `platmon-VERSION-windows-x86_64-experimental.zip`, is built from
  this release as for 1.8.2; it is still not supported.

## 1.8.2 — 2026-11-14

A patch release of two display fixes found in 1.8.1's screenshots and browser checks: the server, the HTTP
API and its answers, `/text`, `platmon --once`, the `platmon.ini` keys and defaults and the command's options
are unchanged from 1.8.1.

- The `platmon` live view's Network view no longer runs a Wi-Fi interface's name into its signal: a name of
  8 characters or more, such as a Jetson's `wlP1p1s0`, read `wlP1p1s0-29 dBm`. The names now take one column
  as wide as the longest, then two spaces. `/text` and `platmon --once` are unchanged.
- The web page's scrollbars take the theme's colors: desktop Firefox drew the bar under a table wider than
  the window, such as the Network table at about 600 px, white in the dark theme.

- **Experimental:** the Windows x86_64 zip, `platmon-VERSION-windows-x86_64-experimental.zip`, is built from
  this release as for 1.8.1; it is still not supported.

## 1.8.1 — 2026-11-13

A patch release of the two frontends' design (the owner's choice): the server, the HTTP API and its answers,
`/text`, `platmon --once`, the `platmon.ini` keys and defaults and the command's options are unchanged from
1.8.0. The web page and the `platmon` live view look and arrange things differently:

- The web page follows the same design: a status slot under the tabs on every view holds the not-current
  banner, a partial collection's banner (with the warnings in it) or Needs attention, and keeps its height
  when empty; a view's tab carries a dot in its worst warning's color. Bars are grey until a warning level.
  The Overview's five readings sit in one row on a wide screen and as rows of one card on a phone; CPU names
  its busiest core; Network ranks interfaces over the last ~10 answers. The data's age shows beside the status
  only when late; the subtitle reads host · power mode · uptime (on a phone the title is the host). History
  charts of percentages and temperatures use the 0–100 scale of their bars; more than eight cores are one
  chart of their mean and busiest core, each core's on request. Temperatures, interfaces (loopback last) and
  filesystems keep the server's order; partitions are folded under one line a disk; Power & battery sums the
  rails and draws fan duty; System lists the model, the version (the footer is gone) and the service; a
  phone's tab bar uses the short labels.
- **Changed live view:** the `platmon` live view is quieter and keeps its rows in place. Its Overview is the web
  Overview: CPU with its busiest core (`max CPU7 91.4 %`, `+N` more at the warning level), RAM, GPU, root
  filesystem, the hottest temperature and the busiest interfaces in fixed columns, ranked over the last
  ~10 s; the core grid, disk I/O, temperatures, power, pressure, storage and Wi-Fi lines and the sparklines
  are gone from it (each is in its view). Two lines under the tabs are kept on every view for Needs
  attention, a partial collection's reason or the not-current banner, and the tab of a view with a warning
  is marked ▲. Bars are grey until their reading reaches the warning level. The header gives the data's age
  only when it is late and no longer the OS, L4T or sample number; the footer gives the address only for a
  remote service and no longer the version, which System now lists with the service it reads.
  Temperatures and interfaces keep the server's order (loopback last) instead of being re-sorted every
  second; cores at one shared clock say it once; Power & battery sums the rails and draws the fans' duty
  as a bar; an observation's age shows only when it is no longer current. Below 60 columns (a phone's SSH
  window) the name beside the logo, the indents and the bars shrink before any reading is cut.
- The web page and the `platmon` live view name things alike: the Overview readings and the network and disk
  table columns are defined once in `frontends/ui-spec.json`, long on the web page (Root filesystem,
  ↓ Receive), short in the terminal (DISK, ↓ RX). Both write sizes in the unit that fits them (`14M / 102M`,
  not `0.0G / 0.1G`) and packets and operations per second as whole numbers, rounded the same way. The web
  Overview's RAM and root filesystem read `used / total`, as the terminal: its "free" for the root filesystem
  was the total minus used, not the space available, which the Storage view shows. `/text` and `--once` do
  not change.
- Fixed: on a phone-width web page the bottom tab bar had six columns for seven views, so System wrapped onto
  a second row behind the bar; it now has one column per view. The `platmon` live view below 100 columns cut
  the last core of each row of its Overview core grid.

- **Experimental:** the Windows x86_64 zip, `platmon-VERSION-windows-x86_64-experimental.zip`, is built from
  this release as for 1.8.0 and carries the new web page; it is still not supported.

## 1.8.0 — 2026-11-12

- **Security, changes what is answered:** a request whose `Host` header is not an address, `localhost`,
  the device's host name or that name with `.local` now answers `421 Misdirected Request`. Before, any name
  was answered, so a web page on another site could read the API from a visitor's browser by pointing a
  name of its own at the device (DNS rebinding). **If you reach a device under another DNS name or through
  a reverse proxy, add that name to the new `[http] hosts` key** (`hosts = *` restores the old behavior).
  Requests by address, the `platmon` command on the device and platmon-hub by address or host name are not
  affected (docs/reference/api.md, "Host header").
- **New:** the web page and its files are sent with `X-Content-Type-Options`, `X-Frame-Options: DENY` and a
  `Content-Security-Policy` limited to this server. The API's answers are unchanged.
- **New, off by default:** a `processes` observation (`[processes] enabled = yes`, Linux only): every 5 s the
  10 busiest processes by CPU and the 10 largest by memory (name, state, CPU in % of one core, resident
  memory, threads, cgroup unit) and the host's process counts, at `/api/observations` and in replay.
  Names only, never command lines. Not shown by the web page or the `platmon` command yet, not in
  `/api/history`; platmon-hub 1.1.1 ignores it (docs/reference/processes.md). The observation-samples
  error for an unknown group now lists `processes`.
- **Experimental:** a Windows x86_64 zip of the server among the release files,
  `platmon-VERSION-windows-x86_64-experimental.zip`: `platmon-server.exe`, the web page, a `platmon.ini`
  listening on 127.0.0.1 only, the licenses and a README on running it by hand or as a Windows service. It is
  not supported: checked in CI and on one laptop (Windows 11), not on Windows 10, on more than 64 CPUs or with
  a discrete GPU's temperature. It needs the Visual C++ 2015-2022 Redistributable (x64), which it does not
  include. No installer. A Wi-Fi link going down is reported as `unknown` instead of an RSSI error (#154).
- `.rpm` packages are among the release files: `platmon` (x86_64, aarch64) and `platmon-cli` (noarch), from
  the same servers as the `.deb` packages and in the same `SHA256SUMS`. There is no DNF repository and no
  signing. `BUILD.json` also lists the Windows server's SHA-256.
- Battery: `temp_c` (°C) in each battery's entry of the `battery` observation, from the `power_supply`
  class's `temp` on Linux (fuel gauges; ACPI batteries have none, then `null`) and `BatteryTemperature` on
  Windows. The web page, `/text` and the `platmon` command show it beside the cycle count.
- **Changed text format:** `/text` and the `platmon` command put a space between a reading and its unit, as
  the live terminal view and the web page now all do: `12.5 %`, `51.2 °C` (were `12.5%`, `51.2°C`). Scripts
  that parse that text need the space. The JSON API does not change.
- The web page and the `platmon` live view agree on their design: the views, status levels, colors and
  system fields are defined once in `frontends/ui-spec.json` and checked in both. The live view's Network view
  draws the Wi-Fi signal as a bar from −90 to −30 dBm as the web page does; its Overview lists CPU, RAM, GPU,
  disk in the web page's order; Needs attention no longer lists filesystems from a stale storage observation;
  the web page's Memory card is named RAM.
- Packaging: `platmon-cli` breaks and replaces only the `platmon` releases before 1.7.0, which had the
  command, instead of every release before its own version, so that rolling `platmon` back alone
  (`apt install --allow-downgrades platmon=VERSION`) keeps the installed `platmon-cli`.
- The HTTP server gives a client 10 s for its whole request line and headers, not 10 s per read: a client
  that sends a byte now and then can no longer hold one of the 32 connections indefinitely, and 32 of them
  can no longer keep the API from everyone else. A request sent at once is answered as before.
- Packaging: the first installation of the `.deb` or `.rpm`, and the first run of `deploy/systemd/install.sh`,
  say where the service listens and that it has no authentication, with how to restrict it when the bind is
  not a loopback address (#175). Upgrades say nothing new.
- `config-check` refuses an `[http] bind` that is not an IPv4 address (`::`, `[::1]`, a host name, an empty
  value, `999.1.1.1`), which `serve` could not listen on: before, the check passed and the service then
  failed to start, which the package's install and upgrade and `deploy/systemd/install.sh` did not catch.
- When the local service does not answer, the `platmon` command's first hint is `systemctl status platmon`
  (and `journalctl -u platmon`), which a package installation has, before the checkout's scripts (#178).
- Documentation: a security policy (`SECURITY.md`: how to report, what is in scope, known limitations,
  hardening), a contributing guide, issue and pull request templates, a README for a first-time visitor
  with screenshots and where platmon has run, and one table of which platmon-hub release reads which
  platmon release (docs/reference/hub-compatibility.md).
- Internal: CI checks every build against the released platmon-hub (1.1.1, pinned by its PyPI hash): its
  validators, a raw-capture Hub through a server restart and its database (`hub_contract.py`).
- Internal: the soak and deployment tools run the candidate in the login user's systemd without sudo
  (#150), count a candidate's descriptors when one closes during the reading (#152) and judge a soak's
  settled memory by a segment baseline and its growth (#153).

## 1.7.0 — 2026-10-31

- **Breaking:** the Python server (`platmon.py`, `collector/`, `runtime/`), deprecated in 1.5.0, is
  removed, with `benchmarks/` and its tests: `python3 platmon.py` no longer runs a service. Every
  installation already runs `platmon-server`; the HTTP API, `platmon.ini` keys and command options do not
  change, and the `platmon` command stays the Python client. Its tests were ported to Rust or are shown by
  the native checks against its recorded answers (docs/development/python-test-port.md).
- The Debian package no longer depends on python3. The `platmon` command moves to the new package
  `platmon-cli` (`Architecture: all`, needs Python 3.9+), which `platmon` recommends: `apt install platmon`
  and `apt upgrade` install it (`apt-get upgrade` keeps `platmon` back at the old version until `apt install
  platmon`), and `--no-install-recommends` leaves it out on a headless device. The maintainer scripts check the
  configuration and the started service with `platmon-server config-check` and `health` instead of Python.
- The server binary is `platmon-server` (it was `platmon-native`, named apart from the Python server, which
  is gone): `/usr/lib/platmon/platmon-server` in the package, `/opt/platmon/platmon-server` in the source
  installation and the container, and `native/target/<target>/release/platmon-server` from the build. A
  `platmon-native` link beside it keeps scripts that call the old path working. Its log lines, `--version`
  and the HTTP `Server` header say `platmon-server`; the package stays `platmon` and its options do not
  change.
- The source installation and the container run the native server, as the Debian package does: the
  Python server is no longer installed by any of them. `deploy/systemd/install.sh` installs this
  checkout's build (`native/build.sh`, or `native/build-armhf.sh` on 32-bit ARM, run first; both need
  Docker) and the web page, with the package's unit. The Dockerfile builds the server in a
  `rust:1.88-slim` stage and runs it on `debian:13-slim` (no Python in the image). `platmon-server health
  [CONFIG]` is the image's health check: it asks `/api/stats` where the configuration listens.
- `platmon-server --version` prints the release (the `VERSION` file, read at build time; a server started
  by hand no longer reports 0.0.0), and `--help` lists the user commands (`serve`, `health`,
  `config-check`, `collect`, `service`). `config-check` exits 1 for a file it refuses (the output does not
  change). At start the server logs whether it serves the web page, and from which directory.
- `/text` answers 500 (`text/plain`, pointing at `/api/stats`) for a snapshot its screen cannot show,
  instead of closing the connection without an answer; its screen is checked against the `platmon`
  command's. Every HTTP answer has a status line: a request without a version gets 400 and a version
  other than 1.x gets 505 (HTTP/0.9 is no longer answered with a bare body).
- `.rpm` packages for Fedora and Enterprise Linux 9+: `scripts/packaging/package_rpm.py` builds `platmon`
  (x86_64, aarch64) and `platmon-cli` (noarch, needs Python 3.9+) from the same server builds and files as
  the `.deb` packages. The first install enables and starts the service, an upgrade checks the kept INI
  before the restart and the service's answer after it, and `dnf remove` keeps an edited INI as `.rpmsave`.
  CI builds them, runs rpmlint and checks the packages under systemd in Fedora 44, AlmaLinux 9 and CentOS
  Stream 10; they are not among the release files yet (build them from the source archive or a checkout).
  The source installer refuses an rpm-installed platmon, as it does a dpkg one.
- The `platmon` command no longer keeps its own copy of the board temperature levels for servers older than
  1.0.0, which sent none: it uses the level the server sends, and 80/90 °C when `/api/status` cannot be
  read, as the web page does.
- `platmon` writing to a pipe or a log no longer puts screen-clearing escapes before each snapshot: the
  snapshots follow one another with a blank line between them. A console that is not an interactive Unix
  terminal (Windows) still redraws in place.
- Internal: the application version is the `VERSION` file. `native/tools/` is split into `equivalence/`,
  `perf/` and `deploy/`; the measurement tools compare native builds. The recorded answers the equivalence
  checks compare with are regression data that `--bless` rewrites after an intended change: the server
  keeps the versioning contract (HTTP API, `platmon.ini`, command options), not the Python service's
  answers (docs/development/adr/0002-api-contract-not-python-answers.md).
- Internal: the Windows build runs as a Windows service and reads the CPU clocks (every processor group,
  hybrid CPUs), temperatures, the GPU, storage, the battery and Wi-Fi, with network and disk history
  (#112 to #127). It is still not released (native/README.md, "Windows").

## 1.6.0 — 2026-10-25

- armhf (32-bit ARM) is released again: `platmon_1.6.0-1_armhf.deb` runs the native server, so armhf hosts
  can upgrade from 1.3.0 like the other architectures (the APT repository lists all three). It was checked
  under QEMU only: in CI on Debian 13 and Ubuntu 24.04 armhf (package smoke and the dpkg lifecycle:
  install, config-preserving upgrade and downgrade, disabled and masked states, remove and purge), and
  once by hand on Debian 13 armhf from the released `platmon_1.3.0-1_all.deb` to this package (the same
  lifecycle). **No real armhf device and no systemd service start** were checked for this release.
- Internal: the native server builds for Windows (x86_64) and, there, collects the required data,
  network and disk counters and runs the probe, checked in CI only. It is not released and not supported
  (native/README.md, "Windows"). The history leaves out a disk without a device number instead of
  failing (only Windows reports such disks) (#105 to #111).
- The Linux server's behavior, API and configuration do not change (#109 to #111 add no Linux work per
  collection), but its binaries are no longer byte for byte 1.5.0's: the collectors moved into
  `native/src/collect/` (#105).

## 1.5.0 — 2026-10-24

- Deprecated: the Python server (`platmon.py`, `collector/`, `runtime/`), which the source installation
  and the container run, will be removed in a later release. The Debian package already runs the native
  server; the source installation and the container will move to it, or be replaced, in that release.
  The HTTP API, `platmon.ini`, the `platmon` command and the web page do not change.
- armhf (32-bit ARM) is still not released: 1.5.0 has no armhf package, so armhf hosts stay on 1.3.0.
  The server is kept ready for it: `native/build-armhf.sh` builds it, `package.py --binary armhf=PATH`
  packages it, CI builds it, and its raw system calls now pass C longs, which 32-bit ARM needs (every
  sysfs read failed there before).
- Internal: the native server's OS calls outside the collectors are in `native/src/platform/`, and it
  builds and runs its unit tests on Windows (x86_64, in CI), where it does not collect yet: the commands
  that would exit (native/README.md, "Windows"). The Linux server's behavior, API and configuration do not
  change, but its amd64 and arm64 binaries are no longer byte for byte 1.4.0's, and its start line no
  longer ends in "(step 3 runtime)".
- The APT source in the guides sets `Architectures` to the host's (`dpkg --print-architecture`), so a
  host with a foreign architecture enabled (i386 on a PC) no longer warns on every `apt update`; getting
  started shows how to add it to an existing source (#99).
- Internal: the package checks' OS tools are installed once per CI cell, with retries (#100); a native
  unit test no longer fails at random with ETXTBSY (#102); the candidate service checks
  (`native/tools/deploy_check.py`, `hub_check.py`) run the native server alone, without the Python unit
  the 1.4.0 package can no longer start (#103).

## 1.4.0 — 2026-10-23

- The Debian package runs a static native server (Rust, built from `native/` by `native/build.sh`)
  instead of the Python server, as one package per architecture: `platmon_<version>-<revision>_amd64.deb`
  and `_arm64.deb` replace `_all.deb`. It reads the same `platmon.ini` (same keys, defaults and refusal
  messages) and answers the same HTTP API, web page and replay; the `platmon` command stays Python and
  still needs the host's Python 3.9+. Upgrading from 1.3.0 keeps the INI and swaps the server in the same
  `platmon.service` (one restart: a new `instance_id`, 409 for a previous replay cursor, history starts
  again); `apt install --allow-downgrades platmon=1.3.0-1` goes back. Measured against the Python service
  (native/README.md, CANDIDATE.md): about 30 % less CPU on a PC and 60–70 % less on Jetson Orin Nano and
  Raspberry Pi 4, and 47–77 % less memory (PSS) with full buffers. Serving one large replay backlog to
  several clients at once costs more CPU than before. The source installation and the container keep
  the Python server.
- After installing or upgrading, the package waits for the started service to answer `/api/status` ready
  (or, with HTTP off, to stay running) and fails configuration when it does not; a disabled or masked
  service is left stopped and not checked (docs/reference/packaging.md).
- CI builds and tests the server, compares it with the Python service (fake trees, configurations,
  the runtime, a live HTTP check), and checks each architecture's package on a runner of that
  architecture in Ubuntu 20.04–26.04 userspaces, including the upgrade from 1.3.0 under a booted systemd.
- Releases build their files once and run the package checker, Lintian, the dpkg lifecycle check
  and checksums on those same files before attaching them to the draft. The `.deb` and source
  archive get a GitHub build provenance attestation (`gh attestation verify`), and the release
  notes contain only the version's changelog section (docs/reference/packaging.md).
- The package homepage and copyright source point to github.com/platmon/platmon.
- Internal: the HTTP server moved from `frontends/server.py` to `runtime/server.py` and the application
  version to `runtime/__init__.py`, so the service no longer depends on its clients; `tests/test_layers.py`
  checks the import direction. No change to the API, configuration, command or package contents a user
  sees.

## 1.3.0 — 2026-10-17

- Battery charge and the connected Wi-Fi signal get warning and critical levels, `[thresholds] battery`
  (default 20, 10 %) and `wifi` (default -70, -80 dBm). Their low reading is the bad one, so the warning
  is above the critical level and a reading at or below a level reaches it. The web page and the
  `platmon` command color them and list them under Needs attention while their observation is current;
  `/api/status` `levels` carries both, and clients that do not know them ignore them.

- Begin Ubuntu 20.04–26.04 qualification: replace Python 3.9-only runtime and packaging
  operations, pin test tools and expand interpreter CI to 3.8, 3.9, 3.10, 3.12, 3.13 and 3.14.
  CI checks extracted packages using all four Ubuntu LTS default interpreters, plus package
  lifecycle on 22.04, 24.04 and 26.04. Python 3.8 and Ubuntu 20.04 are CI-only observation targets, with no official support or
  ongoing compatibility commitment. The native package minimum stays at Python 3.9. See docs/development/ubuntu-lts-qualification.md.

- Full published core snapshots and independent observations can be replayed through
  `/api/samples` and `/api/observation-samples`. A configurable bounded memory buffer
  retains complete values and provenance for Hub catch-up, reports unavailable ID ranges,
  and rejects cursors from a previous process. Live endpoints and numeric history keep
  their existing contracts. Replay is enabled by default (up to 600 s / 16 MiB of
  encoded payloads); restarting clears it. See docs/reference/replay.md.

- The HTTP server allows at most 32 active connections and closes excess connections before a request
  thread is created; request reads and response writes time out after 10 seconds without progress, so
  a stalled or disconnected client releases its slot. The overview's cached storage warnings expire with
  their observation, and one probe target's socket error no longer affects the others.

- Source checkout files are grouped by responsibility. Deployment commands move from `scripts/systemd`
  and `scripts/docker` to `deploy/systemd` and `deploy/docker`, the Dockerfile and compose files move
  to `deploy/docker`, and package build and check tools move to `scripts/packaging`. Installed
  commands, service names, configuration paths, the HTTP API and `platmon.ini` keys are unchanged;
  a source or Docker installation runs the same commands from their new paths (docs/reference/packaging.md).

- Debian packages include a CLI manual, compressed upstream and packaging changelogs,
  copyright metadata and file checksums. Default reproducible timestamps come from
  the packaging changelog instead of 1970; `SOURCE_DATE_EPOCH` still overrides them.
  CI checks both package revisions with Lintian and rejects errors and warnings.

## 1.2.1 — 2026-10-12

- NVIDIA GPU usage and graphics clocks are collected through the driver's optional `nvidia-smi`
  command when no supported DRM reader is available, including on WSL2. The service also finds the
  WSL command outside PATH. Queries time out after 0.5 seconds; unsupported fields remain null and
  failures never reuse previous readings. GPU UUIDs identify history sources and choose one GPU
  consistently when more than one is present. Python runtime dependencies remain unchanged.
- Power rails are kept in the recent history, as `power/<source id>` series in watts
  (docs/reference/history.md), and drawn in the web page's Power & battery view. They were the only numeric
  group of `/api/stats` with no series at all, which left the rails — what a consumption reading is
  made of — impossible to read back over a window. A rail is identified by its `sensor_meta` source
  id exactly as a temperature channel is, so a renamed rail or a replaced chip starts a new series.
  Rails rank above the temperature channels when the 64-series limit is reached: a board labels a few
  of them against dozens of nearly identical temperature channels.
- The battery joins them: `observation/battery/<name>/percent`, `charge_now_uah`, `energy_now_uwh` and
  `power_uw` series, drawn on the same view, so a drain is a difference over a window rather than two
  readings a minute apart. The bay's name is the identity, so a cell swapped into the same bay
  continues its series. Only the fields a reading has get a series — a gauge counts charge or energy
  and not both, a driver may report no instantaneous power, and an empty bay reports none of them — so
  a series that could never hold a value does not take a slot from one that can.

## 1.2.0 — 2026-10-11

- Batteries and external power supplies are reported, as a low-frequency group `battery` at
  `/api/observations` (docs/reference/battery.md), on by default every 60 seconds. Per battery: charge percent,
  the driver's status, the charge or energy family its gauge counts, voltage, current or power, cycle
  count and the wear its full charge shows against the design charge; per external supply, whether it
  is online. The web page shows them in a Battery card, the `platmon` live view in its Power & battery
  view with a `BATT` summary line on a wide Overview, and the plain screen (`--once`, pipes, `/text`)
  in a `BATT` block; a narrow terminal wraps the readings onto their own lines rather than dropping
  one. `/api/stats` and its schema are unchanged, and a viewer that does not know the group ignores it.
  Read on its own slow cadence because on an ACPI host one reading of a battery is a 101 ms firmware
  call behind the driver's 1 s cache, which the 1 s core interval would hit every collection, and
  because reading a battery costs the battery.
- The Temperature & power view is now two: **Temperature**, and **Power & battery** with the power
  rails, the fans, the board's power mode and the batteries. Both viewers gain the view and the keys
  become `1`-`7`; the live view's tab bar gains a shortest label set (`1 Ov 2 Re …`) so a 40-column
  terminal keeps every tab named instead of falling back to the position alone. What the board draws
  and what it has left are read together, which is how consumption is read: the draw over a window
  against the charge that window cost. It also stops a host with dozens of temperature channels from
  pushing them off the screen — on the reporting PC the battery sat on line 36 of 43 of the combined
  view and was off a 24-row terminal entirely. The Power & battery view has no Recent history panel:
  the power rails and the battery have no history series yet
  ([remaining work](docs/development/remaining-work.md)).
- A thermal zone that also appears as an hwmon chip is now recognised by the zone's path instead of its
  name, so its temperature is reported once. The kernel may name the chip after the zone rather than
  after the zone type (`acpitz_0` for a zone of type `acpitz`), and then the name no longer matched: on
  an x86_64 PC `/api/stats` listed `acpitz`, `acpitz (thermal_zone1)` and `iwlwifi_1` a second time as
  `acpitz_0 temp1`, `acpitz_1 temp1` and `iwlwifi_1_8 temp1`. Reading a channel twice also paid twice
  for a slow sensor: the duplicate Wi-Fi read alone cost about 2 ms of every collection.
- The HTTP frontend now gives a client ten seconds to send its request. A connection that sent nothing
  held its thread, and the memory behind it, for as long as it stayed connected, so a client whose
  network dropped or a port scan left threads parked for good; 150 such connections cost about 18 MB
  that did not come back, and nothing bounded them but the service's task limit. Answering is
  deliberately not bounded: a socket deadline covers a whole write, so a shared one would cut a large
  `/api/history` response off a client that reads slowly but steadily.

## 1.1.0 — 2026-10-11

- The GPU of any host is read from the standard DRM class and the NPU from the accel class, with one
  short reader per driver: `i915` reports the share of the window the GPU was not idle with its clock
  and ceiling, `amdgpu` the busy share it publishes itself, and `intel_vpu` the share the NPU worked.
  A board module is still asked first, so a Jetson keeps its own source. A card whose driver publishes
  no load is reported by name without numbers, and a host without one says `not_detected`.
- `/api/stats` gains an `npu` object and a `npu` collector entry beside `gpu`; `gpu/usage` and
  `npu/usage` join the history. `schema_version` stays 1 and every existing key is unchanged, so an
  older client ignores the additions. A GPU without a load reading is now possible, and both viewers
  handle it.
- The web page's Recent history draws every series the endpoint gives it, instead of the first twelve
  with a dropdown for the rest. A row of buttons names the kinds of series the view holds so a viewer
  can take one out, and each kind gets its own labelled section.
- `platmon` live view shows one view at a time, the same six the web page has as tabs: Overview,
  Resources, Network, Storage, Temp & power and System. `1`-`6`, Tab and the arrow keys switch them,
  `--view` picks the first one, and a tab bar in the header names them. Switching makes no request.
- Overview keeps the screen it had. The detail views show their kind in full on any terminal width, so
  a narrow terminal no longer loses disk I/O, temperatures, power rails, fans, pressure, Wi-Fi or TCP
  connect times; swap, partition counts and the GPU's maximum clock reach the live view for the first
  time. Long sensor, rail and path names keep their column; the bars give up the room instead.
- A view longer than the terminal scrolls: the up and down arrows move a line, PgUp/PgDn a page, Home
  and End its ends, and the last line says how much is out of sight. Before, a host with many sensors
  or cores ended in `+N more lines · enlarge the terminal` with no way to reach the rest.
- The offline banner wraps instead of being cut, so the errno, the retry interval and the name of the
  script to start survive on a terminal narrower than the 111 columns it needs.
- The detail beside each Overview reading takes the width the terminal has free, instead of a fixed 16
  columns that cut `x86_pkg_temp · hottest of 38` to `x86_pkg_temp · h`.
- `--once`, pipes, Windows and `/text` are unchanged: the plain screen with every section.
- Five fixes from running 1.0.0's package on an x86_64 PC (22 logical CPUs, 31 temperature channels, an
  `acpi_fan` without a tachometer): Storage reports the filesystem's read-only state rather than this
  process's mount; history keeps every core's series inside its 64-series limit; a fan speed the
  firmware withholds is reported as `no_data` instead of failing the group; the live view draws no more
  lines than the terminal has rows; and the service integration tests no longer read the host's sensors.
- The README says what to check when another machine cannot reach the service.

## 1.0.0 — 2026-10-10

First release. From this version the HTTP API (its `schema_version` contracts), the `platmon.ini` keys and
the `platmon` command's options follow MAJOR.MINOR.PATCH: a breaking change needs a new major version.
A `v0.1.0` tag was cut while validating the packaging and never published; 1.0.0 includes everything below.

- First versioned distribution of the existing platform monitor.
- Debian package with a systemd service, standalone CLI and preserved INI configuration.
- Server and CLI `--version`, source archive, build manifest and SHA-256 checksums.
- Source installer stages updates and restores previous code/unit on startup failure.
- Package and release validation workflows; an explicit version tag creates a draft release.
- Release tags must reference commits included in main; existing version tags are protected from updates/deletion.
- Web viewer redesign: sticky header with a Live/Partial/Offline status, banners for connection loss and partial
  collection, warning/critical levels with threshold ticks, a Needs attention strip, tables, chart hover readout,
  a bottom tab bar on narrow screens and the running version in the footer.
- `[thresholds]` in `platmon.ini` sets the web page's warning and critical levels; an empty temperature keeps
  the board default.
- `platmon` live terminal view on interactive terminals: colored levels from the service's `[thresholds]`,
  Needs attention, core grid, tables, sparklines, header status and an offline banner; `q` quits,
  `NO_COLOR` and `PLATMON_ASCII` are honored. `--once`, pipes and `/text` are unchanged.
- `/api/status` reports the configured `levels`; an empty `[thresholds]` temperature is sent as the board's
  default, decided once by the server.
- Network rows on the web Overview and in `platmon` list the busiest interfaces first.
