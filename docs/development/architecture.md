# Architecture

> **TL;DR**
> - One collector publishes snapshots; HTTP, the terminal client and the web page only read them, and slow
>   groups run on their own threads.
> - The server is the native one (`native/`, one Rust crate). The Python server it was ported from was
>   removed after 1.6.0; its recorded answers (`native/tools/equivalence/golden/`) stay as regression data,
>   rewritten with `--bless` after an intended change ([ADR 0002](adr/0002-api-contract-not-python-answers.md)).
> - Layers: collectors read the system, the runtime schedules and publishes, frontends present.

The service reads system data once and publishes snapshots for the HTTP API, terminal client and web
viewer. Runtime scheduling is independent of frontend requests.

The Debian package, the source installation and the container run the server built from `native/`.
It was ported module by module from a Python server (`platmon.py`, `collector/`, `runtime/`), deprecated in
1.5.0 and removed after 1.6.0. The server keeps the versioning contract (the HTTP API, `platmon.ini` keys
and syntax, command options), not the Python service's answers
([ADR 0002](adr/0002-api-contract-not-python-answers.md)); the answers recorded before the removal are what
the equivalence checks compare with, and an intended change rewrites them with `--bless`
([native/README.md](../../native/README.md)). Comments in `native/src/` describe the Rust code; where they name
Python, they mean its language or standard library (the recorded answers fix that behavior), the Python service
as the port's origin and the recorded answers' source, or, in the ported tests, the Python test and the functions
it called ([Python test port](python-test-port.md)). The Python modules are in the git history up to 1.6.0. `src/main.rs` loads and validates the
configuration, constructs the readers and workers, and starts the HTTP frontend.

## Collection and runtime

Arrows below follow data from readers to published state. `serve` wires the core sampler and each enabled
slow group to their own cadence; Probe gets a worker only when targets are configured.

```mermaid
flowchart TB
    Sources["OS and board data sources"] --> Core["src/collect/<br/>one recorded collection + metric readers"]
    Sources --> Slow["src/slow.rs: Slow workers<br/>storage, wifi, battery, configured probe"]
    Targets["Configured TCP targets"] --> Slow
    Core -->|"values, diagnostics, read provenance"| Sampler["src/runtime.rs: Sampler<br/>core cadence and publication"]
    Sampler --> Snapshot["Latest core snapshot<br/>and runtime status"]
    Slow --> Observations["Latest observation per group<br/>Observations view with independent ages"]
    Snapshot --> History["src/history.rs: History<br/>bounded numeric series in memory"]
    Observations --> History
    Snapshot --> Replay["src/replay.rs: Replay<br/>bounded full publications in memory"]
    Observations --> Replay
    Snapshot --> HTTP["src/http.rs<br/>read published state"]
    Observations --> HTTP
    History --> HTTP
    Replay --> HTTP
```

History and replay receive records at publication time and are independently optional; neither
triggers collection or persists across a service restart. HTTP reads do not initiate device reads.
Failed or overlong core attempts do not publish a new snapshot; live stats become unavailable once
the last good snapshot is stale.
Slow groups retain their own observation state and age, so a blocked group does not stall the core.
See the [live API](../reference/api.md), [observations](../reference/observations.md),
[numeric history](../reference/history.md) and [full-sample replay](../reference/replay.md) contracts.

`native/` is one Cargo workspace, depending only on `libc` (and `windows-sys` on Windows): the server
(`platmon-server`, the package at `native/`), `shared/` (what the server and the frontends both use) and
`frontend/` (the `platmon` command). The frontend cannot use the server's modules, nor the server the
frontend's; the compiler enforces it.

| Location | Responsibility |
| --- | --- |
| `src/main.rs` | Command dispatch (`serve`, `health`, `service` on Windows, `config-check`, `collect`, `--help`, `--version`, `build-info`, the tool commands) |
| `src/config.rs` | `platmon.ini` parsing and checks, its defaults, messages and levels |
| `src/collect/linux/`, `src/collect/windows/` | One collector per OS; `collect/mod.rs` holds the CPU counters and required-read spans both use, `collect/probe.rs` the shared probe |
| `src/collect/linux/common.rs`, `jetson.rs`, `accel.rs`, `nvidia.rs` | Generic Linux readings, board-specific extensions, DRM and accel devices, nvidia-smi (its queries on a thread of its own) |
| `src/collect/linux/passive/`, `observe/` | Network, disk I/O and pressure, one file each; the slow groups' readers (storage, Wi-Fi, battery, processes, one file each, and the probe's connection) |
| `src/collect/linux/sysfs.rs` | Filesystem access, device discovery and path identity resolution |
| `src/metadata.rs`, `src/sha256.rs` | Group diagnostics, read spans, sensor source ids and pointers |
| `src/runtime.rs` | Sampler: cadence, publication, freshness and status |
| `src/energy.rs` | Energy totals beside the power readings, integrated over published collections and broken at gaps; kept by the runtime |
| `src/elapsed.rs` | The elapsed clock's values as published (milliseconds, nanoseconds, the clock's description), for the runtime, its stores and the collectors |
| `src/slow.rs` | Low-frequency groups on their own threads |
| `src/history.rs`, `src/replay.rs` | Bounded in-memory history and full-publication replay |
| `src/http.rs`, `shared/src/render.rs` | HTTP API, `/text` (the terminal client's plain screen) and the web page's files; reads published state only |
| `shared/src/json.rs`, `src/pystr.rs` | JSON written as Python's `json` wrote it; the `str` methods the ports need |
| `src/platform/` | Clocks, random bytes, the listening socket, the stop request and the host name, per OS |
| `frontend/src/` | What the frontends share (`lib.rs`: the HTTP client `net.rs`, the screen and attention list `screen/`); `bin/platmon/` the `platmon` command (live view, terminal; `--once` prints `shared/src/render.rs`); `bin/platmon-tray/` the tray (StatusNotifierItem over D-Bus, `Shell_NotifyIconW`) |
| `src/alloc.rs` | Experimental size-class allocator cache, behind the `cache-alloc` feature (off in release builds) |
| `src/harness.rs`, `tools/` | Commands and scripts for the equivalence checks, measurements and candidate deployments |

Equivalence checks run in CI (`native` job), with the fleet server's contract below; the Windows collector is checked by its unit tests and
`tools/windows_smoke.py`. Build, support scope and results: [native/README.md](../../native/README.md).

### The fleet server's contract

platmon-hub is released separately and reads this server over HTTP; it pins no server version, so every
change here must keep the released Hub reading it. CI's `native` job installs the Hub release that
`native/tools/equivalence/hub-requirements.txt` pins (by its PyPI wheel hash) and runs
`native/tools/equivalence/hub_contract.py` against the server it built: Hub's validators, a raw-capture
Hub through a server restart, and its database afterwards ([native/README.md](../../native/README.md)). An
answer the pinned Hub refuses fails the build, also after a `--bless`. Raise the pin when a Hub release
reads a changed answer.

## Layers

Collection (`src/collect/`) ← runtime (`src/runtime.rs`, `energy.rs`, `slow.rs`, `history.rs`, `replay.rs`)
← HTTP (`src/http.rs`) ← `frontends/` (clients of that API). Readers do not depend on the runtime; the
runtime consumes collection records and metadata; the HTTP server consumes published snapshots, observations
and history. Below them all, `metadata.rs`, `elapsed.rs`, `platform/`, `pystr.rs`, `sha256.rs` and the
shared JSON depend on no layer: a collector imports these, `collect/` and, to build a slow group's reader,
the configuration; the slow groups take their reader's type (`collect::Reader`) from the collectors. `/text`
is `shared/src/render.rs`, the `platmon` command's `--once` screen (both use the shared crate;
`native/tools/equivalence/live_http.py` checks the sections, and the runtime fixture's recorded answers the
bytes). The web page is a client too, although the server serves its files.

## Frontends

`src/http.rs` serves the API, `/text` and the files of the web directory: any regular file of a known type
(by extension) under it, without a list of names, and nothing that leaves it (no `..`, no `%` decoding, no
hidden files or links); a missing `index.html` makes `/` a 404 that names `platmon-frontend`.
`frontends/web/index.html` owns markup; `styles.css` owns styling and `app.js` owns polling, navigation and
rendering, and reads the levels and the version from `/api/status` (the server fills nothing into the page).
No JavaScript build step is required.

The `platmon` command is `native/frontend/` (the `platmon-frontend` crate): a static binary that
`platmon-frontend` (with the web page) and `scripts/install-cli.sh` install on a client machine without the server. It depends on
`native/shared/` only, never on the server's modules, and reads `VERSION` at build time. It replaced
`frontends/cli.py` (a standard-library Python file, in the git history) after 1.10.0.

`frontends/ui-spec.json` holds the design tokens both clients share: the views and their labels, the
system fields, the status levels with their fallback thresholds, the bar scales, the connection states
and the color roles. Each client
adapts them to its medium: the web page as `styles.css` custom properties (light and dark), `app.js`
levels and the `index.html` tabs; the terminal as ANSI codes and views built from a copy in
`native/frontend/src/screen/spec.rs` (`UI_SPEC`), as its build has only `native/`. There is no generation step: `tests/frontends/test_ui_spec.py`
checks every adapter, the server's `[thresholds]` defaults in `src/config.rs` and the brand roles in
`assets/brand/brand-colors.json` against the spec. It also feeds one snapshot to both clients and
compares their Needs attention entries (the terminal's through the binary's `--screen-script`), and rejects a reading written without a space before its unit.
A design change starts in the spec.

Clients request these routes from the same HTTP server. The requests below illustrate each client's
role; clients poll independently, and the displayed order is not a shared schedule.

```mermaid
sequenceDiagram
    participant CLI as Terminal client
    participant Web as Browser dashboard
    participant HTTP as HTTP server
    participant Consumer as External API consumer
    CLI->>HTTP: GET /api/stats and /api/observations
    CLI->>HTTP: GET /api/status (thresholds)
    Web->>HTTP: GET / and allowlisted assets
    Web->>HTTP: GET /api/stats and /api/observations
    Web->>HTTP: GET /api/history (detail views)
    Consumer->>HTTP: GET /api/stats, /api/status, /api/observations
    Consumer->>HTTP: GET /api/samples and /api/observation-samples
    Note over HTTP,Consumer: Replay uses an independent cursor per stream
```

The CLI keeps the last few polled interface rates to rank the Overview's busiest interfaces; browser
detail views request `/api/history`. Neither built-in viewer uses replay. Web assets require `[http] web = yes`, while
the API and `/text` also work with `web = no`. Replay consumers manage their own per-stream cursors
and durable storage outside this service.

## Deployment and distribution

`deploy/systemd/` groups the source installation's scripts; the unit they write is the package's
(`packaging/debian/platmon.service`) with the installed paths.
`deploy/docker/` groups container configuration and scripts. Run these scripts from any working
directory; direct Compose commands in the README run from the checkout root. Compose resolves its
build context and default INI file back to that root.

`packaging/debian/` contains package metadata, the package's unit and lifecycle hooks. `scripts/packaging/`
contains the builder, extracted-package smoke check and disposable-container lifecycle and systemd service
checks. The Debian package contains the static server built from `native/` (`native/build.sh`, one package
per architecture), and `platmon-frontend` the web files of `frontends/web/` and the `platmon` command built beside it. The
source installation and the container install the same server and web files; `native/tools/` compares the
server with the Python server's recorded answers. The source archive additionally includes `native/`,
deployment files, build tools, tests and documentation.

Installed paths are `/usr/lib/platmon/platmon-server` for the Debian server and `/usr/share/platmon` for its
web files, `/opt/platmon` for the source installation's and the container's server and web files, `/etc/platmon/platmon.ini` for service configuration and
`platmon.service` for the systemd unit.

## Tests and documentation

The server's tests are Rust unit tests in `native/src/` (`native/build.sh` runs them); the equivalence checks
are in `native/tools/`. `pytest` runs the Python and web tests from the root: `tests/frontends/` (the
terminal client, the web page's harnesses and browser scripts) and `tests/packaging/` (the builder,
installers and scripts).

User-facing installation and operation guides live in `docs/guides/`, behavior contracts
in `docs/reference/`, development plans and checkpoints in `docs/development/`,
release decisions in `docs/releases/`, and measurement reports in `docs/performance/`. Each performance
report keeps the commit it measured; superseded reports are in the git history.
