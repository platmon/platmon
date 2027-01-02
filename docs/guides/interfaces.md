# CLI and web interfaces

> **TL;DR**
> - The terminal client (`platmon [host] [interval]`, `--once`, `--view`) and the web dashboard show the
>   same seven views of the published snapshot and share the `[thresholds]` levels.
> - `platmon measure [host] -- COMMAND` runs a command and prints the energy its run used, from the
>   service's energy totals.
> - `platmon set hub ADDRESS` on a device lets platmon-hub, or a browser, on that machine read it.
> - Neither triggers a collection: they read what the service last published; `/text` gives the plain
>   screen over HTTP.
> - The tray (`platmon-tray [host]`) shows the state as one icon with the readings or the attention list as
>   its tooltip; on Linux it starts only after `platmon-tray --autostart`, on Windows the installer starts it, right away and at every login.

The collector publishes a snapshot in the background. The standalone terminal client,
web dashboard and plain-text endpoint display those published values without launching
new metric reads for each request.

## Terminal client

```sh
platmon                          # this device, live view
platmon 192.168.55.53            # remote device, default port 9797
platmon 192.168.55.53 2          # refresh every 2 seconds
platmon --once                   # one full plain screen for scripts/SSH/logs
platmon --view network           # start with the Network view
```

On an interactive Linux/macOS terminal, the live UI fits the window and shares the
web viewer's warning/critical thresholds from `[thresholds]`. Under the view tabs, two
lines are kept for status on every view: the **Needs attention** entries, a partial
collection's reason, or the error banner over the previous data when the service cannot
be reached; the tab of each view with a warning is marked ▲. Bars stay grey while their
reading is fine and take the warning or critical color when it is not.

It offers the same seven views as the web dashboard:
**Overview, Resources, Network, Storage, Temperature, Power & battery, System**.
Overview shows what the web Overview shows: CPU (with its busiest core), RAM, GPU,
root filesystem and the hottest temperature, then the busiest interfaces; it fits
80×24 and a phone's SSH window. Dedicated views expose full details, including cores,
disk I/O, pressure, Wi-Fi, TCP probe times, swap, temperatures, power rails (with
their sum) and fans; System also names the client's version and the service it reads.
The header gives the data's age only when it is late, and the footer the service's
address only when it is not this device.

| Key | Action |
| --- | --- |
| `1`–`7`, `Tab`, `Left`, `Right` | Switch views |
| `Up`, `Down`, `PgUp`, `PgDn`, `Home`, `End` | Scroll a long view |
| `q` or `Ctrl+C` | Quit |

The header names the views, with shorter labels on narrow terminals.
When a view is taller than the screen, its last line indicates the hidden
content above and below. Switching views renders already received data;
it makes no additional service request.

Set `NO_COLOR=1` for monochrome output or `PLATMON_ASCII=1` for terminals
where box/block glyphs occupy two columns. With `--once` or redirected output,
the client uses a plain screen containing every section,
matching `/text`; `--view` is intended for the interactive UI. Windows has the
live view too, in Windows Terminal and in the console window of Windows 10 and
later; up to 1.13.0 it had the plain screen only.

The device's `platmon` command is installed automatically by the package
(`/usr/bin`), source-systemd installer (`/usr/local/bin`) or Docker
start script (`~/.local/bin`, when the host has run `native/build.sh`). For a monitoring-only PC,
install the `platmon-frontend` package alone (`platmon-cli` up to 1.10.0) or the built binary via
[the CLI-only instructions](getting-started.md#view-a-running-device). The command is one static native
binary (`native/frontend/`); up to 1.10.0 it was a Python file. Compared with that file it ignores
`http_proxy` and the other proxy variables (it connects to the device directly), resolves host names
without the system's NSS modules (so mDNS `.local` names need an address instead), and reports a failure it
does not explain, such as an invalid port, in one line where Python printed a traceback.

### Letting a Hub read this device

`sudo platmon set hub ADDRESS...`, `sudo platmon unset hub [ADDRESS...]` and `platmon get hub` set and list the only
other machines the service answers: [Reading a device from another machine](deployment.md#reading-a-device-from-another-machine).
`sudo platmon set token`, `sudo platmon unset token` and `platmon get token` make it ask them for [a token](deployment.md#a-token) too; `sudo platmon set hub ADDRESS --token` does both at once.
They act on this device's installed service, through its `platmon-server`. Exit codes: 0 done, 1 not done, 2
wrong use. A host named `set`, `unset` or `get` is written with its port, `set:9797`.

### Measuring a command's energy

```sh
platmon measure -- make -j4                        # this device
platmon measure --idle 10 -- ./benchmark.sh        # 10 s idle first, then joules above idle
platmon measure 192.168.55.53 -- ssh jetson ./run  # measure that device while the command runs here
```

`measure` reads `/api/stats` before the command starts and after it ends, and prints on stderr, for
each power reading, the difference of its energy total ([api.md](../reference/api.md#energy)):
joules, the seconds the total covered, average watts and the method (`integrated` or `counter`). The
input readings (`power_scope` `input`) are added up when there are several and all were measured;
components are not, since they are part of an input. stdin, stdout and Ctrl+C stay the command's, and `measure` exits with its
exit code (128 + the signal when a signal ended it on Linux; 127 when it cannot be found, 126 when it
cannot be run).

```text
platmon measure: the run took 3.1 s; localhost:9797 collects every 1 s
reading               joules   window s     avg W  method      scope
VDD_IN                30.000        4.0      7.50  integrated  input
VDD_CPU_GPU_CV         8.400        4.0      2.10  integrated  component
```

- The window is the service's: from the collection before the command started to the first collection
  that started after it ended, so it can be up to one collection longer than the run at each end. With
  a 1 s interval, measure runs of tens of seconds or more.
- A run shorter than two collections, a service restarted during the run, and a total with a gap or
  that started again (another sensor) print "no measurement" instead of numbers, never a guess.
- Before the command runs, `measure` exits 1 if the service has no power reading (an empty `energy`
  table, as on Windows) or predates energy totals (1.11.0 and earlier).
- `--idle SECONDS` measures that long without the command first; each reading's "above idle" is its
  joules less the idle watts over its window.
- On battery, the battery's draw is measured from the battery group's readings, which change once per
  `[battery] interval` (10 s at the shortest): measure minutes, not seconds
  ([battery.md](../reference/battery.md#battery-power)).
- A host named `measure` is `measure:9797`.

## Web dashboard

Open `http://localhost:9797` on the device, or `http://<device>:9797` from a machine it is
[opened to](deployment.md#reading-a-device-from-another-machine) (with `[http] web = yes`, the default).
The **Overview** shows CPU, memory, available GPU, root filesystem
capacity and the hottest temperature, in one row on a wide screen and as rows
of one card on a phone, so all five are on its first screen. CPU is the mean
across measured cores; its detail names the busiest core. Bars stay grey while
their reading is fine and take the warning or critical color when it is not.
Network summarizes up to four non-loopback interfaces, the busiest over the last
few updates, and indicates omitted interfaces; it neither guesses an uplink nor
sums overlapping interfaces.

The **Needs attention** strip lists readings at or above their warning
threshold and links to the relevant view; that view's tab carries a dot in the
warning's color. It sits in a status slot under the tabs on every view, which
the not-current and partial-collection banners share (a partial collection's
banner carries the warnings), and which keeps its height when empty, so the
views never move as warnings come and go. By default, CPU, GPU, memory and
filesystem levels are warning at 80% and critical at 90%. Temperature defaults
are Jetson Orin 85/95 °C, Raspberry Pi 75/80 °C and other platforms 80/90 °C.
Battery charge and the connected Wi-Fi signal are the other way round, since their low reading is the
bad one: a reading **at or below** a level counts, by default battery 20%/10% and Wi-Fi −70/−80 dBm.
The Wi-Fi defaults follow a common vendor rule of thumb, not a standard: about −70 dBm is the weakest
signal for reliable data, and below −80 dBm a connection is unreliable
([MetaGeek, Understanding RSSI](https://metageek.com/training/resources/understanding-rssi/)).
The battery defaults are this project's choice. Both depend on the device: one far from its access point,
or one that must reach a charger in time, may need others.
These are instantaneous thresholds, not alerts based on persistence;
change them in the service's `[thresholds]` configuration.
Other filesystem, battery and Wi-Fi warnings come from the Storage, Battery and Wi-Fi observations, which
the page asks for at most every 10 s on every view, only while they are current; an empty bay or a
disconnected interface raises nothing, and a warning disappears when its observation becomes stale. The Power & battery and Network views color the charge and
the signal by the same levels; the signal's bar runs from −90 dBm (empty) to −30 dBm (full) in both viewers.

The **Resources, Network, Storage, Temperature** and
**Power & battery** views show details and related recent history.
Hovering or touching a chart gives the nearest value and its age. Percentages
and temperatures are drawn on the 0–100 scale of their bars; values without a
top (bytes/s, W) use their own range. More than eight cores are drawn as one
chart of their mean and the busiest core, each core's own chart on request.
Temperatures, interfaces (loopback last) and filesystems keep the server's order;
partitions are folded under one line a disk; Power & battery sums the rails and
shows, in Wh, the energy each has used since the service started reading it.
A GPU's memory is in Resources and its power, where the driver reports it, in
Power & battery, beside the rails and not added to them; several GPUs are `GPU0`, `GPU1`, and so on.
Resources also lists the busiest processes where `[processes]` is enabled
([processes.md](../reference/processes.md)). The terminal client shows the same.
**System** shows platform, uptime, OS, kernel, architecture, hostname and
board-specific information (such as Jetson L4T); power mode stays under
Power & battery. System only refreshes changed values and asks for no
history.

A shared header presents the model, host, uptime and **Live / Partial /
Offline** state on every tab. The status tooltip includes sample number and
data age. When requests fail, a banner names the error and age of retained
data, and the views are dimmed. The data's age appears beside the status only
when it is older than two updates. System lists the running version and the
service the page reads. On a phone the header names the host instead of the model.

Arrow-key focus and Enter/Space activate tabs. On narrow screens the
tabs move to the bottom. A selected tab appears in the URL fragment
(e.g. `#system`), so reloads or shared links reopen that view; an unknown
fragment falls back to Overview. Tab selection replaces the current history
entry. Only the active view renders, and detail views share cached history.
A hidden browser page suspends its polling until visible again, **without**
pausing collection or in-memory history on the device.

## Tray

`platmon-tray` shows a service's state as one icon in the desktop's tray (Linux) or notification area
(Windows): **ok**, **warning**, **critical** or **not reachable**, with the same levels as the web page
and the terminal client.

```sh
platmon-tray                     # this device (localhost:9797)
platmon-tray 192.168.55.53       # another device, default port 9797
platmon-tray --autostart         # start it at your login (with the host given), then exit
platmon-tray --no-autostart      # remove that login entry
```

- **State:** not reachable when the service does not answer or has no current data (`starting`,
  `stale`); critical when **Needs attention** has a critical entry; warning when it has a warning entry
  or the service is `degraded`; otherwise ok.
- **Icon:** platmon's icon (the favicon's "p" and cursor), drawn at the size the tray asks for. The
  cursor takes the state's color: green ok, amber warning, red critical; not reachable greys the "p"
  and the cursor.
- **Tooltip:** platmon, then the state when it is not ok (`platmon — warning`); for another device
  its name too (`platmon · orin — warning`). Then, when ok, a reading line such as
  `CPU 23% · RAM 41% · 52°C` (mean CPU, memory, hottest temperature); otherwise up to three attention
  entries, critical first. It fits Windows's 128-character limit.
- **Click:** opens `http://host:port/` in the default browser (`xdg-open` on Linux); on Windows, the interface
  selected in the menu.
- **Menu (Windows, right click):**
  - **Open platmon**, the same as a click;
  - **Select interface**: **Browser** (the default) or **Terminal**, the selected one checked. It is what a click
    opens from then on, kept for your user (`HKCU\Software\platmon`). The terminal is the `platmon` command for
    the same service in a window of its own (Ctrl+C or closing the window ends it; if it cannot read the
    service, the window stays open with the reason);
  - **Check for updates**, which asks GitHub for the latest release and says whether it is newer than this
    tray's version, offering its page. It downloads and installs nothing;
  - **Exit**, which ends the tray and stops this device's installed platmon service.
    Windows asks for administrator rights; after a No only the tray ends. While the service is stopped, the
    web page, the command and platmon-hub cannot read this device. It starts again with Windows, and the tray
    at the next login; `sc.exe start platmon` in an administrator shell starts it sooner. For another device,
    or when no installed service runs, it ends the tray only.

  Linux has no menu.
- **Requests:** `/api/status` and `/api/stats` every 10 s, `/api/observations` every 60 s (about
  0.22 requests/s); read-only. Only the Windows menu's **Exit**
  controls the service, and only this device's. Several hosts belong in platmon-hub.
  Nothing goes to the internet by itself: only **Check for updates**, when chosen, sends one request to
  `api.github.com`, with no version or device data (GitHub sees the address it comes from).

**Linux** (`platmon-frontend` package): the icon is a StatusNotifierItem on the D-Bus session bus.
KDE Plasma, XFCE and Cinnamon show it as installed; Ubuntu's GNOME (and the Jetson's) shows it through
its AppIndicator extension, which is on by default; plain GNOME (Debian, Fedora) needs that extension
installed. Without a StatusNotifierWatcher on the session bus it says so in one line and exits with
code 3. The package starts nothing by itself: `--autostart` writes
`~/.config/autostart/platmon-tray.desktop` (`$XDG_CONFIG_HOME` respected) for your user only.

**Windows** (the installer and the zip): `platmon-tray.exe`. The installer, when double-clicked, starts it
as it finishes, for the user at the desktop and without administrator rights, and at every user's
login (HKLM `Run`); uninstalling closes it and removes that. A silent installation (`msiexec /qn`) starts it
from the next login on only; a silent upgrade closes a running tray and starts it again. One tray runs per host: starting
it again replaces the one running. From the zip it starts only when
run, or at your login after `platmon-tray --autostart` (HKCU `Run`; `--no-autostart` removes it, not the
installer's entry). **Exit** in its menu ends it and stops the service; Settings > Apps > Startup turns the login start off.

## HTTP and plain-text access

The service answers on port 9797 by default. From any machine with an HTTP
client, use:

```sh
curl -s http://<device>:9797/api/status
curl -s http://<device>:9797/api/stats
curl -s http://<device>:9797/text
```

On systems with `watch`, `watch -n1 curl -s http://<device>:9797/text`
provides a repeating plain-text view. `/text` is useful without installing
the terminal client.

| Path | Purpose |
| --- | --- |
| `/api/stats` | Latest metric snapshot |
| `/api/status` | Collector health, state and freshness |
| `/api/observations` | Independently timed slow readings |
| `/api/history` | Recent numeric series held in memory |
| `/api/samples`, `/api/observation-samples` | Bounded full-publication replay for a Hub |
| `/text` | Plain-text client view |
| `/` | Web dashboard when enabled |

For exact schemas, disabled endpoints and freshness semantics, consult the
[HTTP API reference](../reference/api.md). See
[observations](../reference/observations.md),
[history](../reference/history.md) and
[full-sample replay](../reference/replay.md) for their distinct retention
and cursor contracts. Replay is bounded; it is not persistent storage.

## Data coverage and limitations

platmon detects Jetson Orin/Xavier, Raspberry Pi, PCs and other Linux hosts
and reports available data without inventing readings for unsupported hardware.
It reads kernel `/proc` and `/sys` sources directly for CPU, memory,
network, disk I/O, storage, pressure and compatible sensors.

GPU data comes from a board-specific source when supported, otherwise from
a compatible DRM class reader (including Intel `i915` or `amdgpu`).
NPU data can come from the Intel `intel_vpu` accel class. On NVIDIA
systems, including WSL2, the optional driver `nvidia-smi` command may
provide GPU readings, with memory, power and temperature. Several GPUs
are all listed in `gpus` of `/api/stats`, except one that powers itself
down when idle ([api.md](../reference/api.md#gpu)). The collector also
reports OS release, kernel, architecture and hostname, and L4T on Jetson.

Metric-specific constraints are in the
[reference index](../README.md#reference) and individual reference
documents. Data availability and collection overhead vary by platform;
consult the [performance reports](../performance/README.md) for
measured evidence rather than assuming a universal CPU budget.
