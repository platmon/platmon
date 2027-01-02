# Release readiness

> **TL;DR**
> - Release gates and evidence per version, newest first (1.14.0 at the top).
> - Each gate lists what was verified (tests, native equivalence, packages, devices, soak) and what was not.
> - 1.14.0, a token per device, the live view, the tray's menu and the tray's start after the installation on Windows,
>   and two storage fixes on Linux: in preparation. CI passed on every merged change; the device checks and soaks are open.
> - 1.13.0, the Linux default bind `127.0.0.1` with `platmon set hub`, security fixes, GPU memory and several
>   GPUs, and more of the collected values on every screen: published
>   2026-12-26 and in the APT repository. CI passed on every merged change; the checks passed on the Orin, a Windows
>   laptop and a desktop with an NVIDIA GPU, and the Orin's and the laptop's 24 h soaks; the desktop's failed on one
>   2.6 s collection step, which the older service beside it had too, accepted by the owner.
> - 1.12.0, energy (power scopes, energy totals, RAPL, a battery's draw, the NVIDIA GPU's power,
>   `platmon measure`), the NPU on Windows and an experimental per-process power estimate: published
>   2026-12-22 and in the APT repository. CI passed on every merged change; the Orin's user unit and a Windows
>   laptop's candidate service passed their checks and 24 h soaks, and `platmon measure` read the Orin's
>   `VDD_IN`; the re-check of 1.11.0's Windows growth reading found noise.
> - 1.11.0, the frontends in `platmon-frontend` without Python (the web page, the `platmon` command in Rust,
>   the new tray `platmon-tray`): published 2026-11-25 and in the APT repository. CI passed on every merged change; the Orin's
>   user unit passed its checks and a 24 h soak but for one descriptor reading, and the desktop's candidate
>   service its checks and a 24 h soak but for one growth reading, both accepted by the owner (2026-11-25);
>   the tray's checks on desktops are open.
> - 1.10.0, Windows 11 supported with an installer, IPv6, a per-address connection limit, query strings
>   ignored on fixed paths and a Prometheus exporter: published 2026-11-22 and in the APT repository.
>   Its CI packages passed the Orin's package smoke, live HTTP, the user unit's checks and a 24 h soak, and the
>   desktop's installer upgrade, checks and 24 h soak (one growth reading accepted as the reading's timing,
>   2026-11-22); armhf on a real device skipped until one is ready.
> - 1.9.0, the experimental Windows service's failures, shutdown and memory and two fixes on every platform:
>   published 2026-11-18 and in the APT repository. Its Windows service passed `windows_check.py checks` and an
>   accelerated soak on the test laptop; the release workflow ran the Linux checks. The Windows 24 h soak and
>   the Orin's package checks are not part of its gate (the owner, 2026-11-18).
> - 1.8.2, two display fixes on 1.8.1's server (the live view's Wi-Fi rows, the web page's scrollbar colors),
>   passed the same local checks, the dpkg lifecycle and the Orin's package smoke and live HTTP (2026-11-14).
>   After publishing, a clean Ubuntu 24.04 container installed it from the APT repository and the Orin went
>   from 1.8.1 to 1.8.2 with a whole-system `apt-get upgrade`, the PC's Hub following it (2026-11-14).
>   Headless Firefox on the PC saw the scrollbar fix in the Orin's served page. Not verified for 1.8.2: the
>   scrollbar fix in a real desktop Firefox window, the Windows zip on a real PC, armhf on a real device.
> - 1.8.1, the frontends' design on 1.8.0's server, passed the same local checks, the dpkg lifecycle and the
>   Orin's package smoke and live HTTP (2026-11-13). After publishing, a clean Ubuntu 24.04 container
>   installed it from the APT repository and the Orin went from 1.8.0 to 1.8.1 with a whole-system
>   `apt-get upgrade`, the PC's Hub following it (2026-11-13). Its release binary then passed the root
>   candidate unit's checks, `hub_check.py` and a 24 h soak on the Orin (2026-11-13/14). The owner checked
>   the new screens on a phone and in desktop Firefox (2026-11-14): Firefox drew a white scrollbar under a
>   wide table in the dark theme; its fix is #206, after 1.8.1. Not verified for 1.8.1: the Windows zip on a
>   real PC, armhf on a real device.
> - 1.8.0's release tree passed the local checks, the dpkg lifecycle and the Orin's package smoke and live
>   HTTP (2026-11-12). After publishing, a clean Ubuntu 24.04 container installed it from the APT repository
>   and the Orin went from 1.7.0 to 1.8.0 with `apt install` (2026-11-12). Not verified for 1.8.0: the root
>   unit's checks and soak, `hub_check.py`, the Windows zip on a real PC, armhf on a real device.
> - 1.7.0's aarch64 binary passed its checks and a 24 h soak on the Orin as a user unit (2026-10-31, 11-01/02).
>   After publishing, the Orin went from 1.6.0 to 1.7.0 with `apt install platmon` (2026-11-03).
>   Not verified for 1.7.0: the root unit's soak and its sandbox, `hub_check.py`, armhf on a real device
>   under systemd, `apt upgrade` to it on a real device.

## 1.14.0 release gate (2027-01-02)

Changes since 1.13.0 (CHANGELOG.md): btrfs capacity and a separate `/home` filesystem, with `ProtectHome=read-only`
in the unit (#286); the tray started by the Windows installer, one per host (#288); the tray's menu with "Check for
updates" (#289), the selected interface and Exit (#291); the live view in a Windows console (#292); a token per
device, `platmon set token` (#294), and `platmon set hub ADDRESS --token`, which opens the device, makes its token and
asks the Hub to register it (#295). The actions of the workflows are pinned to commits (#290): this release is the
first one built with them.

The HTTP API's schema versions are unchanged from 1.13.0, and so are its answers without a token; `platmon.ini` adds
`[http] token_sha256` (empty by default), and the `platmon` command `set token`, `unset token`, `get token`
and `set hub`'s `--token` and `--hub-port`. #294 changes the HTTP server, so the soaks are 24 h on both the Orin and a Windows PC (native/README.md, "How long a release
soaks"). Their client is on the device, which needs no token: the soaks cover the server with the change, not the
401 check, which CI and the device check below cover.

The owner added #294 and #295 on 2027-01-02, after a first candidate (`f5ae051`, CI run 53230674154) had passed its checks, 9 of
9 on the Orin and on the laptop `blake-01`; its soaks were stopped after 3 of 12 hours, without a problem until then.

CI's platmon-hub is 1.4.0 (released 2027-01-02) after the candidate `10b0370` was built: only the checks' pin and the
documentation change after it, not the server.

Verified for this release so far:

| check | result |
| --- | --- |
| CI on each merged PR (#286, #288 to #292, #294, #295) | passed |
| the laptop `blake-01`, the first candidate's MSI double-clicked over 1.13.0, 2027-01-02 | the tray started one second after the installation, one tray, as the desktop's user without administrator rights (`TokenElevation` 0), the 1.13.0 tray gone; the service 1.14.0, ready |

Open before the release:

- The Orin: the arm64 deb's server as a user unit, `deploy_check.py checks` and `soak --hours 24`.
- A Windows PC: the zip's server as the candidate service, `windows_check.py checks` and
  `soak --hours 24`.
- On a device: `platmon set token`, a read from another machine without and with it, `unset token`;
  `set hub ADDRESS --token` against a released platmon-hub 1.4.0, the request approved there.
- A real Windows desktop, which CI's runner cannot show (it is elevated and has no desktop user): the tray without
  administrator rights also when the installer runs from an administrator shell; the menu and the message
  boxes of "Check for updates"; Exit's UAC prompt, accepted and declined; the live view in Windows Terminal.

Open:

- btrfs and a separate `/home` under the packaged unit on a real host.
- Carried over from 1.13.0: the upgrade of a device whose `platmon.ini` was never edited, an NVIDIA GPU's driver
  under native Linux, an AMD GPU's memory, several GPUs, RAPL and a battery's draw on real Linux hosts, the NPU under
  load on Windows, the release packages on the Orin, armhf on a real device.

## 1.13.0 release gate (2026-12-24)

Changes since 1.12.0 (CHANGELOG.md): control characters in reported names kept off the terminal (#279); the Linux
default bind `127.0.0.1`, the Windows built-in default and the container's hardening (#280); `platmon set hub`,
`unset hub` and `get hub` with the `[http] hubs` key (#281); Needs attention on the web Overview (#282);
`nvidia-smi` on its own thread, GPU memory and `gpus` (#283); the values already collected on the web page, in
the `platmon` command, in `/text` and in the Prometheus exporter (#284).

The HTTP API's schema versions are unchanged from 1.12.0; `/api/stats` adds `gpu.memory_used`,
`gpu.memory_total`, `gpus` and, on Linux, an NVIDIA GPU's `name` and temperature. `platmon.ini` adds `[http] hubs`
(empty by default), and the Linux default of `[http] bind` changes from `0.0.0.0` to `127.0.0.1`: #280 is marked
breaking, a major release by the repository's rule (docs/reference/packaging.md); the owner chose 1.13.0 over
2.0.0 (2026-12-24), with the change first in the changelog and a notice at the upgrade.

Verified for this release:

| check | result |
| --- | --- |
| CI on each merged PR (#279 to #284) | passed |
| `hub_contract.py` with platmon-hub 1.3.0, by hand on x86-64, before raising CI's pin from 1.2.0 | passed |
| CI on #285's head `20259f3` (run 51603115489); its packages are the candidate below | all 52 checks passed |
| the Orin (L4T R36.5.2), the arm64 deb's server (`3c39e8959b8b3f34`, `SHA256SUMS` OK) as a user unit (`install_user.sh`), beside the production service (1.8.2), 2026-12-24 | `deploy_check.py checks` 9 of 9 (ready, start, restart, crash, failed start, stop while collecting, stop during replay, stop with the `nvidia-smi` probe, end); `gpu` and `power` as the production service gives them (`VDD_IN` 4.48 W), its energy total 63.0 J in 14.0 s; the production service untouched (active, `NRestarts=0`) |
| the laptop `blake-01` (Core Ultra 7 155H, Windows 11 Home 26300), the zip's server (`24f0aefa758db2c2`) as the candidate service, 2026-12-24 | `windows_check.py checks --previous` 1.12.0's CI server (`120290e6ab25e86d`): 9 of 9 (ready, start, restart, crash, failed start, stop while collecting, stop during replay, upgrade, end); the platmon service (1.8.2) untouched; the integrated Intel Arc GPU gives `memory_used` 0 of 128 MiB, its dedicated memory only |
| the desktop `YURI` (Core i5-13600KF, GeForce RTX 4070 Ti, driver 610.88, Windows 11 Home 26300), the same server, 2026-12-24 | `windows_check.py checks --previous` 1.12.0's released server (`135785ba53fc55dd`): 9 of 9; the platmon service (1.11.0) untouched |
| the same, the GPU's values against `nvidia-smi`, idle and with a page drawing at about 39 % (27 and 44 readings, not simultaneous) | under load, means of 38.95 % against 39.16 %, 2454 against 2455 MHz, 2052.6 against 2044.0 MiB used, 46.4 to 50.5 against 46 to 51 °C; `memory_total` 11,994 MiB against 12,282, the difference `nvidia-smi`'s reserved 288 MiB |
| the desktop's WSL2 (Ubuntu 24.04), the amd64 deb's server (`6581e4db5869cb34`) run without installing it, against the same `nvidia-smi` (47 idle and 35 loaded readings) | `name`, `memory_total` (12,282 MiB), `power_limit` (285 W) and `max_freq` equal; under load, means of 39.23 against 39.20 %, 84.66 against 84.59 W, 2044.1 against 2044.7 MiB, 2457 MHz in both, 46 to 50 °C in both |
| the Orin, the same server, `soak --hours 24`, 2026-12-24 23:32 to 12-25 23:26 KST, judged by `report` | PASS: no restart (the planned one after hour 11 only), 105,944 Hub-like requests and 2,016 in the concurrent rounds without an error, a lost record or a problem; 84,285 collections, longest step 1.001 s, no gap; settled PSS 11,032 to 11,564 KiB (growth 39 and 28 KiB per round against 64); 6 threads (5 at 1.12.0, one more for `nvidia-smi`) and 4 descriptors throughout; CPU 0.79 to 0.94 %; the production service untouched (active, `NRestarts=0`); the candidate removed (`uninstall_user.sh`) |
| the desktop, the same server, `soak --hours 24`, 2026-12-24 23:41 to 12-25 23:35 KST, judged by `report` | FAIL on one rule: one collection step of 2.613 s in hour 0 against 1.5 s, below; otherwise no restart (the planned one only), 106,028 Hub-like requests without an error, a lost record or a problem, steps of at most 1.011 s in hours 1 to 23 and no gap; settled private bytes within 25.3 to 26.5 MiB (growth -25 and 7 KiB per round against 64), the reading before the tool's requests -68 and -23; 9 to 10 threads, 167 to 169 handles; CPU 1.28 to 1.98 %; the platmon service (1.11.0) running; the candidate removed |
| the laptop, the same server, `soak --hours 24`, 2026-12-24 23:31 KST | not finished: the tool ended at 11:27 KST after 11 hourly records, the server still running, below; those hours without an error, a lost record or a problem, steps of at most 1.011 s, settled private bytes 27,396 to 28,820 KiB (-1 KiB per round). Started again, the next line |
| the laptop again, the same server, checks 9 of 9 and `soak --hours 24`, 2026-12-25 12:36 to 12-26 12:30 KST, judged by `report` (after the release) | PASS: no restart (the planned one only), 106,022 Hub-like requests and 2,016 in the concurrent rounds without an error, a lost record or a problem; 84,312 collections, longest step 1.011 s, no gap; settled private bytes 27,292 to 29,180 KiB (growth 33 and 22 KiB per round against 64), the reading before the tool's requests -22 and -65; 10 to 11 threads, 208 to 210 handles; CPU 0.87 to 1.41 %; the platmon service (1.8.2) running |

The desktop's long step: the production service on the same PC, 1.11.0, lost 1.611 s just after 23:58:59.9 KST by the
readings its Hub stored, and the candidate 1.613 s in the same hour (the tool does not keep a step's time). 1.11.0
has none of 1.13.0's GPU code, so that code is not needed for it: most likely the whole PC paused. What paused
it is not known; the comparison with `nvidia-smi` had ended at 23:42. Accepted by the owner (2026-12-25) without
repeating the soak. Raw: the desktop's `E:\Git\platmon\soak-1.13.0\`.

The laptop's first run: from hour 1 the tool could no longer read the service through `sc.exe`, and the planned
restart after hour 11 then ended it. The app that had started the tool replaced itself with an update at
00:49 KST, between the last good reading and the first failed one; most likely that is the cause, not reproduced. The
second run was started by the Task Scheduler and read the service in every hour. Raw: the laptop's `D:\platmon-soak-1.13.0\` and
`D:\platmon-soak-1.13.0-run2\`.

The release (2026-12-26, the owner's go-ahead the same day):

| check | result |
| --- | --- |
| CI on #285's head `d3e8b25` and `main` at `1a94048` (run 51852144388) | all passed |
| the release: release run 51853103377 from the tag `v1.13.0` (`1a94048`), 15 files; `SHA256SUMS` of the downloaded draft; the attestations of the arm64 deb and the Windows zip; the notes; the assets' digests before publishing and after | all jobs passed at the first attempt; `sha256sum -c` OK; attestations verified; the CHANGELOG section; published 2026-12-25 22:01 UTC with the 15 digests unchanged |
| the released servers against the soaked ones | aarch64 `3c39e8959b8b3f34`, the Orin's: the same bytes (the arm64 deb is the CI deb, `12b99a07`); the zip's `platmon-server.exe` (`4a830bd663858abd`) differs from the soaked `24f0aefa758db2c2` in 28 bytes, where the link time and the debug identifier are, as in earlier releases |
| the APT repository (platmon.github.io run 51854494788, approved by the owner; commit `efca621`), its `Packages` read for amd64, arm64 and armhf | `platmon` and `platmon-frontend` 1.13.0-1 for each architecture, with the SHA-256 of the released `.deb` files |

Open:

- The upgrade from a released version on a device whose `platmon.ini` was never edited (the notice, then
  `platmon set hub`), and Hub reading a device opened that way.
- An NVIDIA GPU's driver under native Linux (WSL2 shows `nvidia-smi`'s real output, not the DRM and sleep
  handling), an AMD GPU's memory, and a host with several GPUs.
- Carried over from 1.12.0: RAPL and a battery's draw on real Linux hosts, the NPU under load on Windows, the
  tray on desktops, the release packages on the Orin, armhf on a real device.

## 1.12.0 release gate (2026-12-20)

Changes since 1.11.0 (CHANGELOG.md): what each power reading covers (#256, #258), energy totals (#260),
`platmon measure` (#270), CPU energy from RAPL (#271), a discharging battery as a power reading (#272, #275,
#276), the NVIDIA GPU's power (#257, #259), the NPU on Windows (#269), the experimental per-process power
estimate (#273, #274), the tray's icon (#267) and a PC's model from its main board (#268); refactors and test
fixes without a change in behavior (#261 to #266). The energy issues #246 to #255 are closed.

The HTTP API's schema versions are unchanged from 1.11.0; `/api/stats` adds `power_scope`, `power_parent`,
`energy`, `gpu.power`, `gpu.power_limit`, `gpu.energy`, RAPL and battery entries in `power` and `npu` on
Windows, and the battery observation adds `power_changed_at`. `platmon.ini` adds
`[processes] power_estimate` (default `no`). The `platmon` command adds `measure`. The packages are as in
1.11.0 but the manual pages.

Verified for this release so far:

| check | result |
| --- | --- |
| CI on each merged PR (#256 to #276) | passed |
| CI on #277's head `e2c803d` (run 50599041954) | all jobs passed, including `native`, the packages and the userspace containers |
| the Orin (L4T R36.5.2), the CI packages of `e2c803d` (`SHA256SUMS` OK, the arm64 debs checked again on the Orin): the arm64 deb's server (`ed0b54f24412a1c6`) as a user unit (`install_user.sh`), beside the production service, 2026-12-20 | `deploy_check.py checks` 9 of 9 (ready, start, restart, crash, failed start, stop while collecting, stop during replay, stop with the `nvidia-smi` probe, end); the production service untouched (active, `NRestarts=0`) |
| the same, `platmon measure localhost:19797` from the arm64 `platmon-frontend` (1 s interval) | `-- sleep 30`: `VDD_IN` 140.1 J, 4.52 W, against 4.52 W averaged from `/api/stats` over the run (30 reads); `--idle 20 --` 30 s of six `yes`: `VDD_IN` 201.6 J, 6.50 W, 63.1 J above idle, against 6.42 W from `/api/stats` (28 reads, fewer at the window's ends); `VDD_CPU_GPU_CV` 59.9 J above idle, `VDD_SOC` 0.6 J |
| the laptop `blake-01` (Core Ultra 7 155H, Windows 11 Home 26300), the CI packages of `184a410` (run 50600509981, `SHA256SUMS` OK): the zip's server (`120290e6ab25e86d`) as the candidate service, 2026-12-20 | `windows_check.py checks --previous` 1.11.0's released server (`81c1be5c49cd4853`): 9 of 9 (ready, start, restart, crash, failed start, stop while collecting, stop during replay, upgrade, end); the platmon service (1.8.2) untouched |
| the Orin, the same server, `soak --hours 24`, 2026-12-20 17:11 to 12-21 17:11 KST, judged by `report` | PASS: no restart (the planned one after hour 11 only), 107,970 Hub-like requests without an error, a lost record or a problem; settled PSS 10,832 to 11,432 KiB (growth 33 and 50 KiB per round against 64); 5 threads and 4 descriptors throughout; CPU 0.77 to 0.89 %; collection steps at most 1.015 s; the production service untouched (active, `NRestarts=0`); the candidate removed (`uninstall_user.sh`) |
| the laptop, the same server, `soak --hours 24`, 2026-12-20 17:35 to 12-21 17:29 KST, judged by `report` | PASS: no restart (the planned one only) and no reboot, 108,030 Hub-like requests without an error, a lost record or a problem; settled private bytes 24,268 to 29,100 KiB (growth -246 and 46 KiB per round against 64); the reading before the tool's requests (`rollup_kib.Pss`) 23,636 to 25,256 and 23,784 to 25,544 KiB (8 and 31 KiB per round by `report`'s rule), below; 10 to 11 threads, 208 to 210 handles; CPU 0.92 to 1.41 %; collection steps at most 1.119 s; the platmon service (1.8.2) running |

The re-check of 1.11.0's Windows failure (the owner, 2026-12-20), on the laptop `blake-01`, not the desktop of
1.10.0 and 1.11.0: the reading before the tool's requests (`rollup_kib.Pss`), with `report`'s rule (each
segment's first hour left out), grew 8 and 31 KiB per round, under 64. Read hour by hour from the raw jsonl,
it sits at two levels, 23.6 to 24.0 MiB (13 hours) and 24.8 to 25.5 MiB (11 hours), and moves between them
every hour or two (5 rises in segment 2's 10 steps); the low level rose about 100 KiB between the segments,
and segment 2's top (25,544 KiB) is 288 KiB above segment 1's, within one level's scatter. Leaving one hour out
moves segment 2's slope between -2 and 76 KiB per round. The history held 52 series and 12,870 points
throughout, with threads, handles, CPU and requests as in every hour: no cause of growth, and no climb.
Noise, as 1.11.0's was judged; the raw files are in the laptop's `D:\platmon-soak-1.12.0\`.

The release (2026-12-22, the owner's go-ahead on 2026-12-20 and for the tag and publishing on 2026-12-22):

| check | result |
| --- | --- |
| CI on #277's head `3f0c3a5` and `main` at `0834268` (run 50765884061) | all passed |
| the release: release run 50910742971 from the tag `v1.12.0` (`0834268`), 15 files; `SHA256SUMS` of the downloaded draft; the attestations of the package files, read from the GitHub API; the notes; the assets' digests just before publishing and after | all jobs passed at the first attempt; `sha256sum -c` OK; attestations present (the arm64 deb and the Windows zip checked); the CHANGELOG section; published 2026-12-21 22:28 UTC with the 15 digests unchanged |
| the released servers against the soaked ones | aarch64 `ed0b54f24412a1c6`, the Orin's: the same bytes (the arm64 deb is the CI deb, `fbad7a51`); the zip's `platmon-server.exe` (`135785ba53fc55dd`) differs from the laptop's `120290e6ab25e86d`, a separate MSVC build of the same tree, as at 1.10.0 and 1.11.0 (not compared byte by byte this time) |
| the APT repository (platmon.github.io run 50914735726, approved by the owner; commit `db9826c`), its `Packages` read for amd64, arm64 and armhf | `platmon` and `platmon-frontend` 1.12.0-1 for each architecture, with the SHA-256 of the released `.deb` files |

Open:

- RAPL on a real Intel or AMD host (zone names, the MMIO duplicate, the udev rule's effect) and a battery's
  draw on a real Linux laptop; the NPU under load on Windows.
- Carried over from 1.11.0: the tray on desktops, the release packages on the Orin, armhf on a real device.

## 1.11.0 release gate (2026-11-23)

Changes since 1.10.0 (CHANGELOG.md): the `platmon` command ported to Rust (#239) and shipped in place of
`frontends/cli.py`, with `native/` a Cargo workspace (#240); `platmon-cli` renamed `platmon-frontend` with the
web page moved into it, the server serving its web directory without a list, `/api/status`'s `version` and
`/` answering 404 without the page (#241); the tray `platmon-tray` on Linux and Windows (#242). The design is
in [remaining work](../development/remaining-work.md#decided-the-frontend-package-the-cli-in-rust-and-the-tray-2026-11-22).

The HTTP API's schema versions and the `platmon.ini` keys and defaults are unchanged from 1.10.0. Answers
change for `/` without the page (404 where the connection was closed), `/api/status` (an added `version`) and
files in the web directory other than the page's own (served when their type is known). The packages change:
`platmon-frontend` per architecture in place of `platmon-cli` (`all`, `noarch`), and the page moves into it.

Verified for this release so far:

| check | result |
| --- | --- |
| CI on each merged PR (#239 to #242) and on `main` at `33f9164` | Python tools, `native` (build, equivalence, `live_http.py`, `hub_contract.py` with platmon-hub 1.2.0, the command's tests, the tray on a private `dbus-daemon`), `native-windows` (unit tests, the smoke test with the zip, the installer's install, upgrade, refused downgrade and removal, and its `Run` value for the tray), packages, Lintian, the dpkg, service and rpm checks, userspace containers: all passed |
| the command against `cli.py` (#239) | byte for byte on 12 `--once` snapshots, 23 failures, 4552 screens and 350 key presses, a pipe and two terminal sessions; the accepted differences are in CHANGELOG.md |
| upgrades from the 1.10.0 packages, in containers with a local APT and DNF repository (#241) | `apt full-upgrade`, `apt install platmon-frontend`, `dpkg -i` of both files and `dnf upgrade` move the page and replace `platmon-cli`; `apt upgrade` and `apt-get upgrade` keep `platmon` back while `platmon-cli` is installed; rolling `platmon` back to 1.10.0 removes `platmon-frontend` |
| the tray in a container with GLib's `gdbus` and a watcher stand-in (#242) | registration, `GetAll`, `Introspect`, `Activate` opening the page, the icon and tooltip following the server; 640 KiB resident and 0.011 % of one core over 180 s, 0.216 requests/s, the server's CPU within the noise |
| the Orin (L4T R36.5.2), the CI packages of `ddd2ef0` (run 45075697627, checksums matched): the arm64 deb's server (`d3aefd099ff5fd9d`) as a user unit (`install_user.sh`), beside the production 1.8.2 service, 2026-11-24/25 | `deploy_check.py checks` 9 of 9 (ready, start, restart, crash, failed start, stop while collecting, stop during replay, stop with the `nvidia-smi` probe, end); `soak --hours 24`: no restart, no lost record or problem, settled PSS 10.7 to 11.2 MiB (growth 7 and 33 KiB per round against 64), 5 threads, CPU 0.78 to 0.92 %, collection steps at most 1.001 s, the production service untouched (active, `NRestarts=0`); the report's one failure, below |
| the desktop (Core i5-13600KF, Windows 11 25H2), the CI packages of `ddd2ef0` (run 45075697627): the zip's server (`cc19af824252cd53`) as the candidate service, 2026-11-24 | `windows_check.py checks --previous` 1.10.0's server: 9 of 9 (ready, start, restart, crash, failed start, stop while collecting, stop during replay, upgrade, end); the platmon service (1.10.0) untouched |
| the same, `soak --hours 24`, 2026-11-24 07:54 to 11-25 07:48 KST, judged by `report` | FAIL on one rule: hours 12 to 23's settled private bytes grew 116 KiB per round against 64 (hours 0 to 11: 17); otherwise no automatic restart (the planned one after hour 11 only), 106,020 Hub-like requests and 2,016 in the concurrent rounds without an error, a lost record or a problem, 84,311 collections, longest step 1.010 s, no gap; settled private bytes 25.2 to 27.1 MiB, segment baselines 26,636 and 26,484 KiB; concurrency peaks up to 75.7 MiB; 9 to 10 threads, 167 to 169 handles; CPU 1.5 to 1.9 %; stopped at the end with exit code 0, the platmon service answering. Below |

The Orin soak's failure: hour 12, the first hour after the soak's restart and so its second segment's
reference, read 5 descriptors in its settled reading; hours 0 to 11 and 13 to 23 read 4, and the rule wants
each hour equal to the reference. Its sockets (3) and threads (5) were as in every other hour, so the fifth
was a file open at the moment of the reading, not a descriptor kept: the later hours have one fewer, not more.
Accepted by the owner (2026-11-25).

The Windows soak's failure: as at 1.10.0, `report` judges the private bytes read right after the tool's own
`/api/status`, `/api/observations` and `/api/history` requests, which that gate found to sit 2 to 4 MiB above
the memory the server keeps until the next reading. Here that reading's hours 12 to 23 move between 25,792 and
27,704 KiB, and hour 22's 27,704 (0.8 MiB above its neighbours) with hours 13 and 16's low readings (25,832 and
25,792) make most of the slope. Unlike 1.10.0, the counter read just before those requests, recorded beside
it (`rollup_kib.Pss`), is also over the limit in that segment: 68 KiB per round (hours 1 to 11: -3), between
21,932 and 23,400 KiB against 21,732 to 23,244 in the first segment, so its range rose 156 KiB at the top in
12 hours. The history held 58 series throughout. Whether this is the reading's noise or growth is not settled;
the owner accepted it (2026-11-25) without repeating the soak. Raw: the desktop's
`E:\Git\platmon\soak-1.11.0\` (`checks-windows.jsonl`, `soak-24h-windows.jsonl`, `run.log`).

Open: the tray on KDE Plasma and on Ubuntu's or the Jetson's GNOME with the AppIndicator extension (the
icon, the tooltip, a click, a restarted panel), on the Windows laptop and desktop (the icon and tooltip, a click, Explorer restarted, the installer's
login start, an upgrade with the tray running, logoff), its cost on the Orin's desktop against
[budget.md](../performance/budget.md); the release packages on the Orin (package smoke and live HTTP) and the
upgrade from 1.10.0 there; armhf on a real device. The owner's go-ahead to release (2026-11-25) does not
wait for them.

The release (2026-11-25, the owner's go-ahead the same day):

| check | result |
| --- | --- |
| CI on #243's head `abe1c49` and `main` at `2026e79` (#243 on top of #244, a documentation change) | all passed; on `main` the armhf userspace job failed once to download an artifact uploaded 7 s before and passed when rerun |
| the published release: release run 45548698290 from the tag `v1.11.0` (`2026e79`), 15 files; `SHA256SUMS` of the downloaded draft; the attestations of the 13 package files, read from the GitHub API (`gh attestation verify` is not in the `gh` used, 2.45); the notes; the assets' digests just before publishing and after | all jobs passed; `sha256sum -c` OK; each file has an attestation from `.github/workflows/release.yml` at `refs/tags/v1.11.0`, run 45548698290 (its signature not verified locally); the CHANGELOG section; the published files the verified ones |
| the released servers against the soaked ones | aarch64 `d3aefd099ff5fd9d`, the Orin's: the same bytes; the zip's `platmon-server.exe` (`81c1be5c49cd4853`) differs from the desktop's `cc19af824252cd53` in 24 bytes, the link time in the PE header, its debug directory and the PDB's identifier, as at 1.10.0: the same code |
| the APT repository (platmon.github.io run 45549958210, approved by the owner), read with a private apt state under WSL Ubuntu 24.04 (nothing installed) and the guide's source stanza, amd64, arm64 and armhf | the key's fingerprint as documented; `platmon` and `platmon-frontend` candidates 1.11.0-1, `platmon-cli` 1.10.0-1 and older still listed; the six `.deb` files `apt-get download`ed byte for byte the released ones |

## 1.10.0 release gate (2026-11-21)

Changes since 1.9.0 (CHANGELOG.md): on every platform, at most 8 connections from one client address (#229,
issue #196), a query string ignored on paths without parameters (#230, #199), IPv6 in `[http] bind` (#231,
#197), and `scripts/prometheus_exporter.py` outside the server (#232, #198); on Windows, the zip's start and
service scripts with the C runtime linked statically (#211), the MSI installer built with Windows Installer
itself (#233), and Windows 11 x86_64 supported (#234), the promotion plan done (`hub_check.py` on Windows,
#227; the desktop's checks, #228).

The HTTP API's schema versions and the `platmon.ini` keys and defaults are unchanged from 1.9.0. Answers change
for a query string on a fixed path (200 where it was 404) and for a ninth concurrent connection from one
address (closed, as a 33rd was); `config-check` accepts IPv6 `bind` values and words its refusals as "not an IP
address".

Verified for this release so far:

| check | result |
| --- | --- |
| CI on each merged PR (#211, #227 to #234) | Python 3.8 to 3.14, `native` (build, equivalence, `live_http.py`, `hub_contract.py` with platmon-hub 1.2.0), `native-windows` (unit tests, the smoke test with the zip's scripts and the installer's install, upgrade, refused downgrade and removal), packages, userspace containers: all passed |
| `live_http.py` against this branch's server (WSL2, x86_64 musl), with #229 | no differences; connection limit: 8 held from one address while another is answered, 32 in all, then refused |
| `bind = ::` (WSL2) | IPv6 answered, IPv4 refused, `health` asks `::1` |
| the installer on the desktop (Core i5-13600KF, Windows 11 25H2), 1.9.0's server with the static runtime | install, upgrade to a 1.9.1 build, the older package refused (1603), removal, reinstall; recovery 5/5/60 s and the failure flag, event source, PATH, an edited `platmon.ini` kept |
| the Windows promotion evidence (#228; remaining-work.md) | the desktop's checks 9/9, `hub_check.py`, S3, hibernation, Windows restarts, 24 h soak PASS (1.9.0's server) |
| on the Jetson Orin Nano (L4T R36.5.2, Ubuntu 22.04.5, Python 3.10), in a temporary directory beside the production 1.8.2 service, 2026-11-21 15:30 KST | the CI packages of `b7466cc` (checksums matched): `check_package.py` on `platmon_1.10.0-1_arm64.deb` and platmon-cli: smoke passed (server, CLI, API, web and SVG); the deb's aarch64 server (`9a245c44896afc39`, the same as CI's artifact): `live_http.py` no differences, the connection limit (8 from one address, another answered, 32 in all, then refused), `/api/stats?x=1` 200, 320 of 320 concurrent answers verified, a burst of 200: threads 5 → 13 → 5; the production service untouched (active, `NRestarts=0`) |

| the Orin, the deb's aarch64 server as a user unit (`install_user.sh`), beside the production 1.8.2 service, 2026-11-21/22 | `deploy_check.py checks` 9 of 9 (ready, start, restart, crash, failed start, stop while collecting, stop during replay, stop with the `nvidia-smi` probe, end); `soak --hours 24` PASS: no restart, 107,982 requests without an error, a lost record or a problem, settled PSS 10.7 to 11.4 MiB (growth 36 and 48 KiB per round against 64), 5 threads and 4 descriptors throughout, CPU 0.7 to 0.9 %, collection steps at most 1.001 s; the production service untouched |
| the desktop (Core i5-13600KF, Windows 11 25H2), the CI packages of `b7466cc` (the code of the tag's `73ab4ef`: the two differ in documentation only), 2026-11-21 | the installer upgraded the MSI 1.9.0 service to 1.10.0 (exit 0): running and automatic, recovery 5/5/60 s and the failure flag, event source, the machine PATH and an edited `platmon.ini` kept, `platmon-server 1.10.0` answering; `platmon --once` through the machine PATH; the zip's `start.cmd` (a copy on port 9799) served; the 1.9.0 package over it refused (1603), 1.10.0 still running |
| the desktop, the zip's server (`38b7f1be697d11b7`) as the candidate service, 2026-11-21/22 | `windows_check.py checks --previous` 1.9.0: 9 of 9; `soak --hours 24`: no restart, 108,030 requests without an error, a lost record or a problem, 9 to 10 threads and 167 to 169 handles, CPU 1.3 to 1.8 %, collection steps at most 1.011 s; the report's one failure, hours 12 to 23 growing 75 KiB per round against 64, accepted by the owner (2026-11-22) as the reading's timing, below |

The Windows soak's failure: the settled private bytes are read right after the tool's own `/api/status`,
`/api/observations` and `/api/history` requests, and hour 23's reading (27,212 KiB, 1.3 MiB above the hours
before) alone made the slope (13 to 22 alone: 11 KiB per round). The same counter read just before those
requests, recorded beside it, stayed at 21.1 to 22.6 MiB in both segments (slope -59 and -12 KiB per round).
Reproduced on the desktop with the same server as a plain process, its history full (58 series, a 358 KB
answer): 40 readings around `/api/status` alone moved by a median of 16 KiB; around the settled reading's three
requests, 2.1 to 3.6 MiB higher just after (median 3.0) and back before the next; `/api/status` alone again,
the before readings as at first. The hour-23 reading is that transient; the memory the server keeps did not
grow. (A Hyper-V adapter appearing at 13:55 on 2026-11-22 added 6 history series in hour 22; within the 64
series and 3,602 points a series that `/api/history` holds.)

The release (2026-11-22, the owner's go-ahead the same day):

| check | result |
| --- | --- |
| CI on #237's head `55a1cc9` and `main` at `73ab4ef` (the same tree) | all passed |
| the published release: release run 45000482383 from the tag `v1.10.0` (`73ab4ef`), 12 files; `SHA256SUMS` of the downloaded draft; `gh attestation verify` (the release workflow, `refs/tags/v1.10.0`) of the 10 package files; the notes; the assets' digests just before publishing and after | all jobs passed at the first attempt; `sha256sum -c` OK; attestations verified; the CHANGELOG section; the published files the verified ones |
| the released servers against the ones checked above | aarch64 `9a245c44896afc39`, the Orin's: the same bytes; the zip's `platmon-server.exe` (`ac0bb1ac61b97eef`, `platmon-server 1.10.0`) differs from the desktop's `38b7f1be697d11b7` in 28 bytes, the link time in the PE header and its debug directory and the PDB's identifier, which MSVC's linker writes anew for each build: the same code. The installer differs with the server it holds |
| the APT repository (platmon.github.io run 45001411621, approved by the owner), read with a private apt state under WSL Ubuntu 24.04 (nothing installed) and the guide's source stanza | the key's fingerprint as documented; `platmon` and `platmon-cli` candidates 1.10.0-1 (amd64), 1.9.0-1 and older still listed; both `.deb` files `apt-get download`ed byte for byte the released ones |

Skipped by the owner (2026-11-21) until a device is ready: armhf on a real device (the package is checked under
QEMU in CI only). Not verified: an `apt install` or upgrade of 1.10.0 on a host.

## 1.9.0 release gate (2026-11-18)

Changes since 1.8.2 (CHANGELOG.md): on every platform, the plain screen on output that is not UTF-8 (#213) and
a battery cycle count of -1 read as `null` (#220); CI against platmon-hub 1.2.0 (#212); on the experimental
Windows server, the reasons for a stop in the event log and the recovery actions (#216), "this host" in place
of a network namespace (#218), the `platmon` command in the zip (#219), a clean stop when Windows shuts down
(#221) and the segment heap (#222). A minor release by the owner's choice (2026-11-18), without waiting for
the Windows 24 h soak of the promotion plan.

The HTTP API's schema versions, the `platmon.ini` keys and defaults and the command's options are unchanged
from 1.8.2. On Linux the server's answers change only for a battery whose `cycle_count` is -1; its `/text`
and fatal messages read as before (`platform::fatal` prints them as `eprintln!` did), `packaging/` but the
Debian changelog's date and `deploy/` are unchanged.

Verified for this release:

| check | result |
| --- | --- |
| the Windows service on the test laptop (Core Ultra 7 155H, Windows 11 26H2), the segment heap build (`a34e4d8`'s server) | `windows_check.py checks --previous` 1.8.2: 9 of 9, twice (2026-11-17 and 18); `soak --accel --hours 20` (about 6 h) twice: settled private bytes 25.6 to 27.9 MiB, no lost or failed request; the first run 66 KiB per round in its second segment against 64, the second 24 and 5 ([remaining work](../development/remaining-work.md#windows-promotion-to-a-supported-platform-proposed-2026-11-16)) |
| CI on the release tree: #225's head `9bde100` and `main` at `fa7000d` (the same tree): pytest 3.8 to 3.14, `native/build.sh` and `build-armhf.sh`, the recorded answers, `hub_contract.py` with platmon-hub 1.2.0, the Windows build and smoke, the packages, Lintian, the dpkg, service and rpm checks | all passed |
| the published release (2026-11-18): release run 44304887701 from the tag `v1.9.0` (`fa7000d`), 11 files; `SHA256SUMS` of the downloaded draft; `gh attestation verify` (the release workflow) of the 9 package files; the Windows zip's server; the amd64 `.deb`'s server; the notes; the assets' digests just before publishing and after | all jobs passed at the first attempt; `sha256sum -c` OK; attestations verified; `platmon-server 1.9.0` with the segment heap manifest embedded, `cli.py` and `platmon.cmd` in the zip; `platmon-server 1.9.0`, package 1.9.0-1; the CHANGELOG section; the published files the verified ones |
| the APT repository (platmon.github.io run 44306887547, approved by the owner), read with a private apt state under WSL Ubuntu 24.04 (nothing installed) and the guide's source stanza | the key's fingerprint as documented; `platmon` and `platmon-cli` candidates 1.9.0-1 (amd64); both `.deb` files `apt-get download`ed byte for byte the released ones |

Not verified, and therefore open: the release packages on the Orin (package smoke and live HTTP), skipped by
the owner (2026-11-18) while the Orin was not reachable, and an `apt install` or upgrade of 1.9.0 on a host; the Windows 24 h soak and `hub_check.py` on Windows
(their tool change is not merged); a clean stop across a real Windows restart (#221); armhf on a real device
and its systemd service.

## 1.8.2 release gate (2026-11-14)

Changes since 1.8.1: the `platmon` live view's Wi-Fi rows keep a long interface name such as the Jetson's
`wlP1p1s0` apart from its signal (#203), and the web page's scrollbars take the theme's colors, which desktop
Firefox drew white in the dark theme (#206).

A patch release by the owner's choice (2026-11-14): `native/`, `packaging/` but the Debian changelog's date,
`scripts/` and `deploy/` are unchanged from 1.8.1, and so are the HTTP API and its answers, `/text`,
`platmon --once`, the `platmon.ini` keys and defaults, command options and schema versions. The server's bytes
change with `VERSION` only (local `native/build.sh` / `build-armhf.sh` of the release tree): x86_64
`e3f01ecb8359c894`, aarch64 `7c7668347df5f439`, armhf `7ee173c5f28a8a34`. The root candidate unit's checks,
`hub_check.py` and the 24 h soak were not repeated: they ran on 1.8.1's release binary, whose code this is.

Verified for this release:

| check | result |
| --- | --- |
| native equivalence on the release tree (x86_64): fake trees, configurations, runtime, live HTTP | `fixture.sh` 11/11, `config_fixture.py` 77/77, `runtime_fixture.py` 7/7 (`/text` and the CLI's screen the same), `live_http.py` no difference |
| `hub_contract.py` with platmon-hub 1.1.1 against the release tree's x86_64 server | passed |
| `pytest`, Rust unit tests | 292 passed, 2 skipped; 277/277; `platmon-server --version` prints 1.8.2 |
| `package.py` 1.8.2-1 and -2 (amd64, arm64, armhf, platmon-cli), `SHA256SUMS`, `check_package.py` (amd64, the PC), Lintian 2.117 (Ubuntu 24.04, `--pedantic --fail-on error,warning`) | built, `sha256sum -c` OK, smoke passed, clean; `BUILD.json`'s server hashes the local builds above |
| `check_package_install.py` (amd64, Ubuntu 24.04 container): 1.8.2-1 and -2 | passed, including the listen notice on first installs only |
| on the Jetson Orin Nano (Python 3.10), in a temporary directory beside the production 1.8.1 service | `check_package.py` on `platmon_1.8.2-1_arm64.deb` and platmon-cli: smoke passed; the aarch64 server's `live_http.py`: no difference |
| the fixes on their PRs (2026-11-14) | #203: the live view in a pseudo-terminal against the Orin's 1.8.1 service, `wlP1p1s0  -29 dBm`; #206: headless Firefox 159.0.1, 500 px, dark theme, Network tab: the bar a grey thumb, white before |
| the published release (2026-11-14): release run 43572221415, 11 files; `SHA256SUMS` before publishing and the assets' digests again just before; `gh attestation verify` of the 9 package files; the servers' bytes in every `.deb` and `.rpm`; `BUILD.json`'s source hashes against the tag; the source archive; the Windows zip's web page; the files again after publishing | all jobs passed at the first attempt; `sha256sum -c` OK, unchanged before publishing; attestations verified; x86_64, aarch64 and armhf the same bytes as the local build above, the four `.deb` files byte for byte; 218 source files as tagged; the archive's files as tagged; `index.html`, `app.js` and `styles.css` as tagged; the published files the verified ones |
| `apt install platmon` from <https://platmon.github.io/apt> (platmon.github.io run 43574373510) in a clean `ubuntu:24.04` container, following [getting started](../guides/getting-started.md) | the key's fingerprint as documented; `platmon` and `platmon-cli` 1.8.2-1 (amd64; arm64 and armhf listed in the index); the server's bytes as released; `platmon-server 1.8.2`, `platmon 1.8.2` |
| the Orin Nano (Ubuntu 22.04.5, the production root service) from 1.8.1-1 to 1.8.2-1 with a whole-system `apt-get upgrade` (2026-11-14 17:57 KST, with one other package), by the owner | the service active as `platmon` since 17:57:22, `NRestarts=0`, the journal's `version 1.8.2`; the server's bytes as released (aarch64); `/`, `/api/status`, `/api/stats`, `/text` 200, `/api/status` ready; the installed and served `styles.css`, and the installed `index.html` and `app.js`, as tagged; `Host: evil.example` 421, `ubuntu.local` 200; `platmon --once` on the Orin; Hub 1.1.1 on the PC took the new instance at 17:57:25, every stream from id 1 with one `agent_restart_unknown_extent` loss each. The Hub had shown the Orin offline from 16:51 to 17:56 while the PC was on another Wi-Fi network after a suspend; the Orin's own localhost poller had 4,500 answers, all 200, in that time |
| the scrollbar fix in the Orin's published 1.8.2 page (2026-11-14, after the upgrade): headless Firefox 159.0.1 (snap) on the PC, the dark theme, 560 px, the Network tab, the page as served (no local stylesheet) | the Interfaces table 602 px in a 486 px box, its 12 px bar a grey thumb (`rgb(154, 161, 171)`) on the card's background; `scrollbar-color` as in `styles.css` |

Not verified, and therefore open: the scrollbar fix in a real desktop Firefox window, the Windows zip of this
tree on a real PC (CI only; the real-PC checks ran on 2026-11-01), and armhf on a real device and its systemd
service.

## 1.8.1 release gate (2026-11-13)

Changes since 1.8.0: one design policy for the `platmon` live view and the web page (#193): a status slot on
every view, warning marks on the tabs, grey bars until a level, the Overview's five readings in both, labels
and number formats shared through `ui-spec.json`, the phone tab bar's seventh column and the narrow core grid.

A patch release by the owner's choice (2026-11-13), though the two screens change: the server's code, the
HTTP API and its answers, `/text`, `platmon --once`, the `platmon.ini` keys and defaults, command options and
schema versions are unchanged from 1.8.0. The server's bytes change with `VERSION` only (local
`native/build.sh` / `build-armhf.sh` of the release tree): x86_64 `b9eab24455da5288`, aarch64
`67b0cb1f26fa4f4c`, armhf `1c353336652cd5ca`.

Verified for this release:

| check | result |
| --- | --- |
| native equivalence on the release tree (x86_64): fake trees, configurations, runtime, live HTTP | `fixture.sh` 11/11, `config_fixture.py` 77/77, `runtime_fixture.py` 7/7 (`/text` and the CLI's screen the same), `live_http.py` no difference |
| `hub_contract.py` with platmon-hub 1.1.1 against the release tree's x86_64 server | passed |
| `pytest`, Rust unit tests | 288 passed, 3 skipped; 277/277; `platmon-server --version` prints 1.8.1 |
| `package.py` 1.8.1-1 and -2 (amd64, arm64, armhf, platmon-cli), `SHA256SUMS`, `check_package.py` (amd64, the PC), Lintian 2.117 (Ubuntu 24.04, `--pedantic --fail-on error,warning`) | built, `sha256sum -c` OK, smoke passed, clean |
| `check_package_install.py` (amd64, Ubuntu 24.04 container): 1.8.1-1 and -2 | passed, including the listen notice on first installs only |
| on the Jetson Orin Nano (Python 3.10), in a temporary directory beside the production 1.8.0 service | `check_package.py` on `platmon_1.8.1-1_arm64.deb` and platmon-cli: smoke passed; the aarch64 server's `live_http.py`: no difference |
| the design on #193 (2026-11-12): `browser_smoke.cjs`, `browser_live.cjs` 60 s against a 1.8.0 server serving the branch's web page with the PC's readings, and the live view in a pseudo-terminal against the Orin's 1.8.0 service | passed ([#193](https://github.com/platmon/platmon/pull/193)) |
| the published release (2026-11-13): release run 43306540842 (the first attempt's `rpm` check could not download a package from Fedora's mirrors; the failed jobs were run again), 11 files; `SHA256SUMS` before publishing and the assets' digests again just before; `gh attestation verify` of the 9 package files; the servers' bytes in every `.deb` and `.rpm`; `BUILD.json`'s source hashes against the tag; the Windows zip's web page | all jobs passed; `sha256sum -c` OK, unchanged before publishing; attestations verified; x86_64, aarch64 and armhf the same bytes as the local build above, the four `.deb` files byte for byte; 218 source files as tagged; `app.js` as tagged |
| `apt install platmon` from <https://platmon.github.io/apt> (platmon.github.io run 43314868051) in a clean `ubuntu:24.04` container, following [getting started](../guides/getting-started.md) | the key's fingerprint as documented; `platmon` and `platmon-cli` 1.8.1-1 (amd64; arm64 and armhf listed in the index); the server's bytes as released; `platmon-server 1.8.1`, `platmon 1.8.1` |
| the Orin Nano (Ubuntu 22.04.5, the production root service) from 1.8.0-1 to 1.8.1-1 with a whole-system `apt-get upgrade` (2026-11-13 07:01 KST, with libc6 and other updates), by the owner | the service active as `platmon` since 07:02:28, `NRestarts=0`, the journal's `version 1.8.1` and listen line; the server's bytes as released (aarch64); `/`, `/api/status`, `/api/stats`, `/text` 200, `/api/status` ready; the installed `index.html`, `app.js` and `styles.css` as tagged; `Host: evil.example` 421, the address and `ubuntu.local` 200; `platmon --once` on the Orin; Hub 1.1.1 on the PC (raw capture on) took the restarted service's instance at once, live, no transport failure |

After publishing, on the Orin, the release's aarch64 server (`67b0cb1f26fa4f4c`, extracted from
`platmon_1.8.1-1_arm64.deb`) as the root candidate unit: `install.sh` by the owner (DynamicUser, the product
unit's hardening, `/etc/platmon-candidate/platmon.ini` from the production INI with 127.0.0.1:19797), beside
the production 1.8.1 service, which stayed active and answering throughout
([remaining work](../development/remaining-work.md#next-release-2026-11-03), item 4):

| check | result |
| --- | --- |
| `deploy_check.py checks`, 2026-11-13 07:40 KST | 9/9 passed: start and restart ready in 0.1 s as the DynamicUser; back 5.26 s after SIGKILL (`NRestarts` + 1, a new instance, 409 for the old cursor); the held port: restarting until released, then serving; every stop within 0.05 s, `Result=success`, nothing left, including while 4 clients fetched replay pages; the fake nvidia-smi not reached (the Orin's collector does not call it), as before |
| `hub_check.py --hosts orin=…` with platmon-hub 1.1.1 on the PC (through an SSH tunnel), 2026-11-13 07:45 KST: an agent restart, a SIGKILL, the Hub down 60 s, the agent down 30 s | passed: the 4 instances the agent had are the 4 the Hub stored; publication ids without a hole that no loss explains, each new instance from id 1; one `agent_restart_unknown_extent` loss per stream per instance change (3); 57 core publications of the Hub's 60 s down stored after it came back; the cursor at the agent's latest id; integrity check passed |
| `deploy_check.py soak --hours 24`, 2026-11-13 07:58 to 11-14 08:00 KST, judged by `report --settled-mib 14` | PASS: 105,958 Hub-like requests and 2,016 in the concurrent rounds, no error, loss or walk problem (in odd hours a missing range only on the reconnect's first page, as expected); 84,281 collections, longest step 1.001 s, no gap; no automatic restart (the planned one after hour 11 only); CPU 0.80–0.89 % of a core per hour; settled PSS 10.6–11.4 MiB, segment baselines 10.9 and 11.0 MiB (budget 14), growth 36 and 40 KiB per round (limit 64); concurrency peaks up to 12.8 MiB; 5 threads, 4 descriptors |
| the PC's Hub 1.1.1 (raw capture on) polling the Orin's production service over Wi-Fi, 2026-11-12 23:38 to 11-14 08:01 KST (32.4 h; 1.8.0, then 1.8.1 from 07:02 on 11-13) | every raw stream stored without a hole (1.8.1's core ids 1–89,946, collections at most 1.001 s apart); the only losses the first connection's (more than 600 s after 1.8.0 started) and the upgrade's restart; 156 transport timeouts of 10–15 s (29 min in all), each caught up from replay once answered. The service kept collecting every second through them and pings to the Orin spiked to 632 ms, so the network rather than the server; the PC and the Orin are both on the same Wi-Fi with power saving on, and which end's link is at fault is not confirmed (an earlier wording cited the PC's own node as a Wi-Fi node without drops: the Hub polls that one over loopback) |

1.8.1's new screens outside Chromium (2026-11-14; headless Firefox against the Orin's production service):

| check | result |
| --- | --- |
| the owner's phone | the new design shown as intended, no problem found |
| desktop Firefox, by the owner, the window narrowed to 500–600 px, the Network tab | in the dark theme, a white bar under the table: its overflow scrollbar, drawn light because the page left scrollbar colors to the browser. The fix, after 1.8.1, gives theme colors to `.table` and `.tabs` ([#206](https://github.com/platmon/platmon/pull/206)), checked in headless Firefox; not in 1.8.1 |
| headless Firefox 159.0.1 (snap) on the PC, 1280 px: all seven views | each view live, nothing wider than the window |

Not verified, and therefore open: the Windows zip of this tree on a real PC (CI only; the real-PC checks ran
on 2026-11-01), and armhf on a real device and its systemd service.

## 1.8.0 release gate (2026-11-12)

Changes since 1.7.0: the `Host` header check against DNS rebinding with the `[http] hosts` key and the web
page's security headers (#184), `config-check` refusing an `[http] bind` that is not an IPv4 address (#189),
the listen notice after the first installation (#186), an opt-in `processes` observation (#171), a battery's
`temp_c` (#161), one UI design for the web page and the `platmon` command with a space before units (#162,
#163, #165), the command's `systemctl` hint (#185), the HTTP request timeout over the whole request (#169),
`platmon-cli`'s bounded `Breaks` (#168), `.rpm` packages and the experimental Windows zip among the release
files (#155, #160, #164), CI against the released platmon-hub (#170), the soak tools in the user's systemd
(#150, #152, #153), and the launch documents (#183, #187, #188).

A minor release by the owner's choice (2026-11-12): the HTTP API's paths and existing fields, the existing
`platmon.ini` keys and their defaults, command options and schema versions are unchanged; `[http] hosts`
and the `processes` observation are additions. Changed in what is answered: a request whose `Host` names
another site gets 421 (`hosts = *` restores the old behavior), `config-check` exits 1 for a non-IPv4 bind,
and `/text` and the command put a space before units. The server's bytes change (local `native/build.sh` /
`build-armhf.sh` of the release tree): x86_64 `287e7970e4891040`, aarch64 `cfbef9e6091184d8`, armhf
`4895bef45d9ea861`.

Verified for this release:

| check | result |
| --- | --- |
| native equivalence on the release tree (x86_64): fake trees, configurations, runtime, live HTTP | `fixture.sh` 11/11, `config_fixture.py` 77/77, `runtime_fixture.py` 7/7 (`/text` and the CLI's screen the same), `live_http.py` no difference |
| `hub_contract.py` with platmon-hub 1.1.1 against the release tree's x86_64 server | passed |
| `pytest`, Rust unit tests | 276 passed, 2 skipped (the `.rpm` builds, without `rpmbuild` on the host); 277/277; `platmon-server --version` prints 1.8.0 |
| `package.py` 1.8.0-1 and -2 (amd64, arm64, armhf, platmon-cli), `SHA256SUMS`, `check_package.py` (amd64, the PC), Lintian 2.117 (Ubuntu 24.04, `--pedantic --fail-on error,warning`) | built, `sha256sum -c` OK, smoke passed, clean |
| `check_package_install.py` (amd64, Ubuntu 24.04 container): 1.8.0-1 and -2 | passed, including the listen notice on first installs only |
| on the Jetson Orin Nano (Python 3.10), in a temporary directory beside the production 1.7.0 service | `check_package.py` on `platmon_1.8.0-1_arm64.deb` and platmon-cli: smoke passed; the aarch64 server's `live_http.py`: no difference |
| the `Host` check on the Orin (#184, 2026-11-11): by address, host name and `.local` from another computer, Hub 1.1.1 registered by host name, Chrome | passed ([#184](https://github.com/platmon/platmon/pull/184)) |
| the published release (2026-11-12): release run 43122006312, 11 files; `SHA256SUMS` before and after publishing; `gh attestation verify` (amd64 and arm64 `.deb`, x86_64 `.rpm`, Windows zip); the servers' bytes | all jobs passed; `sha256sum -c` OK; attestations verified; x86_64 and aarch64 the same bytes as the local build above |
| `apt install platmon` from <https://platmon.github.io/apt> (platmon.github.io run 43215858589) in a clean `ubuntu:24.04` container, following [getting started](../guides/getting-started.md) | the key's fingerprint as documented; `platmon` and `platmon-cli` 1.8.0-1 (amd64; arm64 and armhf listed in the index); `platmon-server 1.8.0`, `platmon 1.8.0` |
| the Orin Nano (Ubuntu 22.04.5, the production root service) from 1.7.0-1 to 1.8.0-1 with `apt install platmon platmon-cli` (2026-11-12 23:27 KST) | the service active as `platmon`, `NRestarts=0`, the journal's `version 1.8.0` and listen line; the edited `platmon.ini` kept; `/api/status` ready, `/` 200; `Host: evil.example` 421, the address and `ubuntu.local` 200 |
| CI on `main` (`046de48`): the dpkg lifecycle and the service under systemd upgraded from 1.3.0 (amd64, arm64 on Ubuntu 20.04, 22.04, 24.04, 26.04); armhf under QEMU (Debian 13, Ubuntu 24.04); the `.rpm` lifecycle (Fedora 44, AlmaLinux 9, CentOS Stream 10); the Windows build and its zip; `hub_contract.py` | passed |

Not verified, and therefore open:

- **No root candidate unit on the Orin:** `deploy_check.py checks`, a soak and `hub_check.py` of the release
  binaries ([remaining work](../development/remaining-work.md#next-release-2026-11-03), item 4) need the
  owner's sudo. The release binaries ran on the Orin as a user process only; the last soak is 1.7.0's.
- **No `hub_check.py`** since 1.4.0 (`hub_contract.py` runs in CI instead).
- **The Windows zip of this tree** is checked in CI only; the real-PC checks ran on 2026-11-01.
- **armhf on a real device and its systemd service**, as at 1.7.0.
- **No whole-system `apt upgrade`** to 1.8.0 on a real device (the Orin was upgraded with `apt install`), and no
  Hub reconnecting through it: the PC's Hub registered the Orin by its USB network address, which was not
  connected. Registered again by its LAN address after the upgrade, Hub 1.1.1 (raw capture on) reads the
  Orin's 1.8.0 as live and ready, with the service's instance (2026-11-12).

## 1.7.0 release gate (2026-10-31)

Changes since 1.6.0: the Python server removed, the source installation and the container on the native
server (#129 to #132, #136); the `platmon` command in its own package `platmon-cli`, so `platmon` no longer
depends on python3 (#142, #143; the APT repository accepts the new layout with platmon/platmon.github.io#7,
merged); the server binary named `platmon-server` with a `platmon-native` link (#144); the server's
`--version`, `--help`, `config-check` exit code and web page log (#140); `/text` 500 and a status line on
every HTTP answer (#141); the recorded answers as regression data (#139, ADR 0002); the CLI's cleanup
(#134); `.rpm` packages, built and checked in CI and not among the release files (#147, #148); the Windows
build's service, clocks, GPU, temperatures, slow groups and history (#112 to #127; not released).

A minor release by the owner's choice (docs/development/remaining-work.md, "Python server removal"): the
HTTP API's paths and fields, `platmon.ini` keys and defaults, command options and schema versions are
unchanged. Changed at their edges, as ADR 0002 allows: `config-check` exits 1 for a refused file, `/text`
answers 500 where it closed the connection, a request without a version gets 400 and HTTP/0.9 is not
answered. The server's bytes change (local `native/build.sh` / `build-armhf.sh` of the release tree):
x86_64 `5a4aadf80bbd90ae`, aarch64 `e508086baf6d69e9`, armhf `ef0cd153b112911b`.

Verified for this release:

| check | result |
| --- | --- |
| native equivalence on the release tree (x86_64): fake trees, configurations, runtime, live HTTP | `fixture.sh` 11/11, `config_fixture.py` 68/68, `runtime_fixture.py` 7/7 (57/57 answers; `/text` and the CLI's screen the same), `live_http.py` no difference |
| `pytest`, Rust unit tests | 242 passed, 2 skipped (the `.rpm` builds, without `rpmbuild` on the host); 262/262 |
| `package.py` 1.7.0-1 and -2 (amd64, arm64, armhf, platmon-cli), `SHA256SUMS`, `check_package.py` (amd64, the PC), Lintian 2.117 (Ubuntu 24.04, `--pedantic --fail-on error,warning`) | built, `sha256sum -c` OK, smoke passed, clean |
| on the Jetson Orin Nano (Python 3.10), in a temporary directory beside the production 1.6.0 service | `check_package.py` on `platmon_1.7.0-1_arm64.deb` and platmon-cli: smoke passed; the aarch64 server's `live_http.py`: no difference; `collect` reads the board and the three passive groups |
| CI on `main` (`99d201e`): the dpkg lifecycle, and the service under systemd upgraded from 1.3.0 (amd64, arm64 on Ubuntu 22.04, 24.04, 26.04); armhf under QEMU (Debian 13, Ubuntu 24.04); the `.rpm` lifecycle (Fedora 44, AlmaLinux 9, CentOS Stream 10) | passed |
| `deploy_check.py soak --hours 24` on the Orin, `main` at `0ba5e2c` (the Python server removed) as the candidate unit, 2026-10-30/31 | PASS: 105,960 Hub-like requests, no error, loss or walk problem, no automatic restart; CPU 0.77–0.90 % of a core per hour; settled PSS 10.6 → 11.4 MiB (budget 14), concurrency peaks up to 12.3 MiB; 5 threads, 4 descriptors |
| `deploy_check.py --user checks` on the Orin, the release's aarch64 server (`e508086baf6d69e9`) as a user unit of the login user (`install_user.sh`, #150), 2026-10-31 | 9/9 passed |
| `deploy_check.py --user soak --hours 24` on the Orin, the same user unit, 2026-11-01 20:18 to 11-02 20:12 KST, judged by `report` on `main` (#153) | PASS: 105,960 Hub-like requests, no error, loss or walk problem; 84,281 collections, longest step 1.012 s, no gap; no automatic restart (the planned one after hour 11 only); CPU 0.76–0.96 % of a core per hour; settled PSS 10.6–11.4 MiB, segment baselines 10.9 and 10.8 MiB (budget 14), growth 35 and 56 KiB per round (limit 64); concurrency peaks up to 13.0 MiB; 5 threads, 4 descriptors |
| after publishing, 2026-11-03: the APT repository (platmon/platmon.github.io workflow `apt`, run 41468212616), and the Orin's production service upgraded from 1.6.0-1 with `sudo apt update && sudo apt install platmon` | the `stable` indexes list `platmon` 1.7.0-1 (amd64, arm64, armhf) and `platmon-cli` 1.7.0-1; on the Orin apt installed `platmon-cli` as a recommendation (`automatic`), the server is `e508086baf6d69e9` (the soaked binary) with the `platmon-native` link, the unit restarted once (`NRestarts` 0) and logs `version 1.7.0`; `/api/status` (ready), `/api/samples`, `/api/stats` and `/` answer 200; `platmon --once` reads the board |

Not verified, and therefore open:

- **The root unit and its sandbox:** the release binary's checks and soak ran as a user unit (the owner had
  no sudo on a terminal), so the packaged unit's `DynamicUser` and sandbox ran only in CI's containers.
  Earlier tries on the Orin are kept as raw data, not as evidence: a 24 h run cut after hour 5 by a power
  loss (hours 0–5 passed), an accelerated run stopped by a tool bug (#152) and one stopped at 13 cycles
  for the PSS rule change (#153). Raw: the Orin's `~/platmon-soak-1.7.0/tools/deploy/`
  (`checks-orin.jsonl`, `soak-24h-orin.jsonl`).
- **No `hub_check.py`** since 1.4.0.
- **armhf on a real device and its systemd service**, as at 1.6.0.
- **`apt upgrade` on a real device:** the Orin upgraded with `apt install platmon` (above), so the whole-system
  `apt upgrade` that should also install platmon-cli ran only in containers (`apt-get upgrade` keeps
  `platmon` back until `apt install platmon`). The Hub reconnecting after the upgrade was not checked.

## 1.6.0 release gate (2026-10-25)

Changes since 1.5.0: the native collectors moved into `native/src/collect/` (#105), the Windows build's
clocks, collector, network, probe and disk counters (#106 to #108, #110, #111; built and
checked in CI, not released), and the armhf package released again (#109; the APT repository accepts it
with platmon/platmon.github.io#6, merged). A minor release by the owner's choice: the HTTP API,
`platmon.ini` keys and defaults, command options, status codes and schema versions are unchanged. The
server's bytes change: x86_64 `efb24bd170ae5575`, aarch64 `bc6b7e8854cf1df0`, armhf `9ed50c864e019973`.

Verified for this release:

| check | result |
| --- | --- |
| native equivalence on the release tree (x86_64): fake trees, configurations, runtime, live HTTP | `fixture.sh` 11/11, `config_fixture.py` 67/67, `runtime_fixture.py` 7/7, `live_http.py` no difference |
| `pytest`, Rust unit tests | 1008 passed, 2 skipped; 30/30 |
| `package.py` 1.6.0-1 (amd64, arm64, armhf), `SHA256SUMS`, `check_package.py` (amd64, the PC), Lintian (Ubuntu 24.04, `--pedantic --fail-on error,warning`) | built, `sha256sum -c` OK, smoke passed, clean |
| `check_package.py` arm64 on the Jetson Orin Nano (Python 3.10), unpacked in a temporary directory | smoke passed; the packaged server is `bc6b7e8854cf1df0` |
| armhf under QEMU (CI, #109): Debian 13 and Ubuntu 24.04 armhf, package smoke and dpkg lifecycle; by hand, Debian 13 armhf from the released `platmon_1.3.0-1_all.deb` to `platmon_1.6.0-1_armhf.deb` | passed: install, config-preserving upgrade and downgrade, disabled and masked state, remove and purge, migration refusal, invalid config recovery |
| deployed form on the Jetson Orin Nano: the release aarch64 binary as the candidate unit beside the production 1.4.0 | `deploy_check.py checks` 9/9 (start and restart ready in 0.1 s, back 5.35 s after SIGKILL, the held port, every stop), as 1.5.0's |
| `deploy_check.py soak --hours 1` on the Orin (the same candidate unit; the owner limited it to one hour): 40 min of Hub-like polling, 480 s away, the reconnect, one round of 4 concurrent pollers, 120 s settle | PASS: 3,701 requests, no error, loss or walk problem; 2,881 replayed collections, longest step 1.0 s, no gap; CPU 0.84 % of a core (1.5.0: 0.88); settled PSS 10.6 MiB (budget 14; 1.5.0: 10.6), round peak PSS 11.4 MiB (46); 5 threads, 4 descriptors, no automatic restart |
Not verified, and therefore open:

- **armhf on a real device and its systemd service:** no armhf board was available (the owner's
  choice to release on CI and QEMU); systemd does not start under qemu-user, so the service start, its
  health check and the sandbox are unchecked on armhf. The release notes say so.
- **No 24 h soak and no `hub_check.py`** at this version, as at 1.5.0: the owner limited the check to an
  hour; raw: the Orin's `~/platmon-release-1.6.0/`.
- **No real device upgrade** from 1.5.0 to 1.6.0 under apt.

After the release, on the Jetson Orin Nano (L4T R36.5.2, Ubuntu 22.04), the production install upgraded
under apt from the APT repository, checked read-only (without sudo) on 2026-10-28:

| check | result |
| --- | --- |
| `apt-get upgrade` by the owner, then a reboot | `platmon` 1.4.0-1 (`all`) → 1.6.0-1 (`arm64`, the native server), from the Python server of 1.4.0's `all` package |
| the service after the reboot | `platmon.service` enabled and active, `NRestarts=0`, no warning in its journal; the packaged binary as its DynamicUser with `ProtectSystem=strict` |
| configuration | `/etc/platmon/platmon.ini` kept: its MD5 is the one dpkg records for the conffile |
| API and clients | `/api/stats`, `/api/status`, `/api/observations`, `/api/history`, `/api/samples` and the web page 200; every group `ok` except PSI, NPU and battery, which the board does not have (`unavailable`); `platmon --once` prints the screen |

Not checked there: the Hub reconnecting, and an upgrade from 1.5.0 (the board went from 1.4.0 directly).

## 1.5.0 release gate (2026-10-24)

Changes since 1.4.0: the native server's OS calls behind `native/src/platform/` and a Windows build in CI
that does not collect (#101), a flaky unit test fixed (#102), the candidate service checks on the native
server alone (#103), the APT source's `Architectures` field in the guides (#99), the package checks' OS tools
installed once in CI (#100) and the Python server's deprecation (removal in a later release). A minor release by the
owner's choice: the HTTP API, `platmon.ini` keys and defaults, command options, status codes and schema
versions are unchanged. The server's bytes change (code moved for the platform boundary, the start line no
longer ends in "(step 3 runtime)"): x86_64 `d7b491c5ce844222`, aarch64 `0acd11a091ffe094`. armhf is still
not released (planned with the Windows work).

Verified for this release:

| check | result |
| --- | --- |
| native equivalence on the release tree (x86_64): fake trees, configurations, runtime, live HTTP | `fixture.sh` 11/11, `config_fixture.py` 67/67, `runtime_fixture.py` 7/7, `live_http.py` no difference |
| `pytest`, Rust unit tests | 1007 passed, 2 skipped; 28/28 (60 suite runs without a failure after #102) |
| `package.py` 1.5.0-1, `SHA256SUMS`, `check_package.py` (amd64, the PC), Lintian (Ubuntu 24.04, `--pedantic --fail-on error,warning`) | built, `sha256sum -c` OK, smoke passed, clean |
| deployed form on the Jetson Orin Nano: the release aarch64 binary as the candidate unit beside the production 1.4.0 | `deploy_check.py checks` 9/9 (start, restart, SIGKILL, held port, every stop) |
| `check_package.py` arm64 on the Jetson Orin Nano (Python 3.10), unpacked in a temporary directory | smoke passed; the packaged server is `0acd11a091ffe094` |
| `deploy_check.py soak --hours 1` on the Orin (the same candidate unit; the owner limited it to one hour): 40 min of Hub-like polling, 480 s away, the reconnect, one round of 4 concurrent pollers, 120 s settle | PASS: 3,701 requests, no error, loss or walk problem; 2,881 replayed collections, longest step 1.0 s, no gap; CPU 0.88 % of a core; settled PSS 10.6 MiB (budget 14; candidate 1's hour 0 was 10.5), round peak PSS 11.7 MiB (46); 5 threads, 4 descriptors, no automatic restart |

Not verified, and therefore open:

- **No 24 h soak and no `hub_check.py`** at this version: the owner limited the check to an hour. The
  memory trend over a day and the released Hub's handling rest on 1.4.0's runs, whose server logic this
  release keeps; raw: the Orin's `~/platmon-release-1.5.0/` (`checks-orin.jsonl`, `soak-orin.jsonl`).
- **No real device upgrade** from 1.4.0 to 1.5.0 under apt; CI's container checks cover the upgrade from
  1.3.0 and the package lifecycle.
- **No CPU or memory comparison with 1.4.0**: the change moves code and adds no work per collection.

## 1.4.0 release gate (2026-10-22)

Changes since 1.3.0: the Debian package runs the static native server (Rust, `native/`) instead of the
Python server, one package per architecture (`_amd64.deb`, `_arm64.deb` in place of `_all.deb`), with a
health check after install and upgrade (#94; the experiments behind it are #92 and #93). A minor
release by the repository's rule: the HTTP API, `platmon.ini` keys and defaults, command options,
status codes and schema versions are unchanged (compared byte for byte or by shape against the Python
service, native/README.md). The package's architecture and server change; armhf hosts get no 1.4.0 and
stay on 1.3.0, and the source installation and the container keep the Python server.

Verified for this release (candidate 1, binaries `027e35b1c9251b9d` x86_64 and `ff97aa9ad4e9dd28`
aarch64, rebuilt byte for byte in CI):

| check | result |
| --- | --- |
| whole-service A/B with 1.3.0 (step 3C, PC, Orin Nano, Raspberry Pi 4) | CPU −27..−38 % (PC), −60..−64 % (Orin), −59..−65 % (Pi); PSS with full buffers −47 % (PC), −61 % (Orin), −75 % (Pi) |
| final comparison of candidate 1 (A B B A, the same hosts) | every candidate run within the absolute PSS budget; serving one backlog to 4 clients at once costs more CPU than 1.3.0 (+33 to +240 % a round) |
| deployed form: hardened unit beside the production one, swap, restart, kill, stop (PC, Orin, Pi) | 11/11 checks on each |
| 24 h under a Hub-like load with a restart (Orin, Pi) | PASS: no error or loss, no automatic restart; Orin settled PSS 10.5 → 11.3 MiB (under its +10 % limit), Pi flat |
| the released Hub 1.1.1 through agent restart, SIGKILL, Hub down 60 s, agents down 30 s (PC, Orin, Pi) | PASS, the same records as with 1.3.0 |
| package: Lintian, reproducible builds, dpkg lifecycle, upgrade from the released `1.3.0-1_all.deb` under a booted systemd (failed start, downgrade recovery, disabled service, refused INI, restart) | CI on amd64 and arm64 runners, Ubuntu 20.04–26.04 |

Not verified, and therefore the gates still open before this draft is published:

- **APT repository:** `apt/tools/update.sh` accepts per-architecture releases only with
  platmon/platmon.github.io#4, which must be merged before the `apt` workflow adds 1.4.0.
- **No real device upgrade or reboot:** the upgrade and boot ran in containers; the plan is one Orin Nano
  first (apt upgrade, reboot, `/api/status`, the Hub reconnecting), the others after.
- **Long memory trend:** the Orin's settled PSS rose about 0.7 MiB in 24 h. An accelerated soak
  (2026-10-22/23, `deploy_check.py soak --accel`, 20 cycles of 18 min, each a reconnect after 480 or
  720 s away and 3 rounds of 4 concurrent pollers, a restart at cycle 10; raw
  `~/.local/state/platmon-measure/native-20261023-accel/`) put about 60 such rounds into 6 h:
  - Orin: settled PSS 11.33 → 11.92 MiB over cycles 1–9 and 11.14 → 11.76 MiB over cycles 11–19, about
    25–30 KiB per round, the same per round as the 24 h soak (0.7 MiB, 24 rounds with 40 minutes of
    polling an hour). So it grows with the backlog work, not with time or steady polling, and did not level
    off within 6 h. The tool's report says FAIL: its limit is cycle 0 + 10 %, and cycle 0 here is read
    before the buffers fill (541 records against about 1,194 in later cycles); against cycle 1 every
    cycle is within 10 %. Highest settled 11.9 MiB (budget 14), highest concurrent peak 13.0 MiB (46). No
    error, loss or automatic restart.
  - Pi: 6.16 → 6.61 and 6.30 → 6.51 MiB; PASS.
  - Meaning for a release: a Hub that stays connected polls small pages and rarely makes a backlog round,
    so the growth there should be small; it shows when Hubs reconnect after downtime, at about 1 MiB per
    35 to 40 rounds on the Orin. The canary's PSS over its first days is the next evidence; going back
    is `apt install --allow-downgrades platmon=1.3.0-1`.
  - Cause (2026-10-23, branch `diag/alloc-growth`: a build counting the bytes the program holds, and
    `growth_probe.py`, 60 backlog rounds of 4 clients against a local server): on the PC and the Orin,
    Anonymous grew about 2.2 MiB while the live bytes stayed within 10 KiB (PC 14.83 MB, Orin 8.37 MB).
    It is musl's allocator keeping freed pages, not data the server keeps: no leak. The settled reading
    cannot pass the process's high-water mark, which is the concurrent rounds' peak (VmHWM in the
    accelerated soak: Orin 40.6 to 40.9 MiB, Pi 22.0 to 22.2 MiB, within the 46 and 27 MiB peak
    budgets), though that peak also crept about 0.3 MiB over 27 rounds. Raw:
    `~/.local/state/platmon-measure/native-20261023-growth/`.
- **Known difference:** a request line with `HTTP/2.0` or an invalid version gets the body without a
  status line, as from CPython 3.13.5 and 3.14.4 (newer 3.13 releases answer with a status line).
- **Not covered:** nvidia-smi under a native Linux NVIDIA driver (verified under WSL2 and fake trees).

## 1.3.0 release gate (2026-10-17)

Changes since 1.2.1: full-publication replay (#77), bounded HTTP connections and stalled writers
with isolated probe errors and expiring storage warnings (#79), battery and Wi-Fi levels (#81, #82),
Ubuntu LTS and Python CI qualification (#80), Debian package policy (#76) and the source tree grouped
by responsibility (#75). A minor release by the repository's rule: `/api/samples` and
`/api/observation-samples` are new endpoints, `[replay]` is a new config section,
`[thresholds] battery` and `wifi` are new keys and `/api/status` `levels` gains two entries; no
endpoint, key, option, status code or schema version is removed or changed. #75 is marked breaking
for source checkouts only: their deployment and packaging scripts move, while installed commands,
service names and configuration paths stay. The versioning contract covers the HTTP API,
`platmon.ini` keys and command options, so the owner chose 1.3.0 over 2.0.0, with the moves listed in
the changelog.

Verified for this release:

| check | result |
| --- | --- |
| `pytest` at the release commit, locally (Python 3.14.4) | 989 passed, 2 skipped |
| CI on merged `main` | pass at #81, #82 and #83 (`5c761b0`, the release base) |
| `scripts/packaging/package.py` then `scripts/packaging/check_package.py` | `platmon_1.3.0-1_all.deb` smoke pass (server, CLI, API, web and SVG) |
| `SHA256SUMS` of the built files | `sha256sum -c` OK for the `.deb`, the archive and `BUILD.json` |
| dpkg lifecycle, `1.3.0-1` → `1.3.0-2`, locally in disposable containers | pass on `ubuntu:22.04`, `ubuntu:24.04` and `ubuntu:26.04`: install, config-preserving upgrade and downgrade, disabled/masked state, remove/purge, migration refusal and invalid-config recovery |
| the fleet server's contract (`platmon-hub` `main` at `17b8429`), against this release's source on an x86_64 PC | status, stats and observations accepted with no core or optional error; replay captured for core, storage, Wi-Fi, battery and probe with no losses and no rejected page; schema 7 history healthy with no invalid record; battery and Wi-Fi alert inputs present. Agent restart handling (new instance, cursor reset) was checked the same day against Hub `a48232a` and Agent `54a7885`, which already contained replay |

Not verified, and therefore the gates still open before this draft is published:

- **Lintian was not run locally** (not installed on the release host). CI runs it for both packaging
  revisions on this change; its result is the evidence.
- **No real systemd service run of 1.3.0.** The lifecycle check does not boot systemd; the x86 PC was
  not upgraded to the package for this release.
- **No ARM device acceptance**, as at 1.1.0 and 1.2.0: Orin Nano and Raspberry Pi startup, sandboxing
  and readings are unverified at this version.
- **Replay memory on boards is unmeasured.** The default 16 MiB budget counts encoded payloads, not
  process RSS; its resident cost and CPU on an ARM board have not been measured.

Publishing the draft therefore needs, at minimum, the CI Lintian result and the owner's decision on the
open ARM and service gates. The draft release and its artifacts are the review point, not a release
decision.

### After publication (2026-10-17)

CI, Lintian included, passed on the tagged commit, and the owner published 1.3.0 with the ARM gates
open. The same day the x86_64 PC (Ubuntu 26.04) was upgraded by the owner from
`1.2.0-2` to the published `platmon_1.3.0-1_all.deb`, which closes the service gate for x86 only:

| check | result |
| --- | --- |
| installed version | `dpkg-query` `1.3.0-1`; `platmon --version` and the server both report 1.3.0; `dpkg -V platmon` clean |
| service | restarted by the upgrade, `active`, `NRestarts=0`, `ExecMainStatus=0`; no journal entry at warning or above |
| sandbox | `DynamicUser=yes`, `User=platmon`, `ProtectSystem=strict`, `NoNewPrivileges=yes` |
| configuration | the unedited 1.2.0-2 `platmon.ini` was replaced by the 1.3.0 default (adds `[replay]` and the battery and Wi-Fi levels) with no `.dpkg-old` or `.dpkg-dist` left; preserving an *edited* file was not exercised here and rests on the container lifecycle check |
| API | `/api/status` ready, `levels` includes `battery` and `wifi`; `/api/samples` 200 (404 before the upgrade); `/api/observation-samples` 200 for storage, Wi-Fi and battery, 404 for probe (no target configured, as documented) |

Replay memory on this PC, sampled every minute from the restart with the default `[replay]` settings
(600 s, 16 MiB) and one core publication per second:

| minutes after start | RSS | cgroup `MemoryCurrent` | replay records |
| --- | --- | --- | --- |
| 0.7 | 35.6 MiB | 24.5 MiB | 40 |
| 5 | 42.3 MiB | 31.3 MiB | 340 |
| 9 | 48.5 MiB | 37.5 MiB | 581 |
| 10 | 49.1 MiB | 36.8 MiB | 600 (full) |
| 11 | 49.1 MiB | 38.0 MiB | 600, IDs 102–701 |

RSS grew about 1.5 MiB a minute while the buffer filled and stopped growing once it held 600 s, so
the default buffer costs about 13.5 MiB of resident memory on x86_64. The whole service used 9 s of
CPU in 11 min 46 s (about 1.3 % of one core), collection included; replay was not isolated. This is
one PC over 12 minutes: long runs and every ARM board remain unmeasured, and the ARM acceptance
gate stays open.

The journal also showed one storage line below warning level, `permission_denied` for a removable
disk mounted under `/run/media/<user>`, most likely because the sandboxed service user cannot read
that mount.

### ARM acceptance (2026-10-18)

The owner upgraded both boards to the published `platmon_1.3.0-1_all.deb` (SHA-256 checked against the
release's `SHA256SUMS`) with `apt-get install -o Dpkg::Options::=--force-confnew`. Both boards' INIs were
comment-free files with every value at its default, written on 2026-10-10; they were backed up and
replaced by the 1.3.0 default, the old file kept as `.dpkg-old`.

| check | Jetson Orin Nano devkit (Super) | Raspberry Pi 4 Model B |
| --- | --- | --- |
| system | L4T R36.5.2, Ubuntu 22.04.5, MAXN_SUPER, `schedutil`, Python 3.10.12 | Debian 13, 6.18 rpi-v8, `ondemand`, Python 3.13.5 |
| upgrade | `1.2.1-2` → `1.3.0-1` | `1.0.0-5` → `1.3.0-1` |
| installed files | `dpkg -V`: only `/usr/share/man/man1/platmon.1.gz` missing, because the image's `/etc/dpkg/dpkg.cfg.d` excludes `/usr/share/man/*` for every package | `dpkg -V` clean |
| service | `active`, `enabled`, `NRestarts=0`, `ExecMainStatus=0`; no journal entry at warning or above; the server logs version 1.3.0 and board module `collector.jetson` | the same; board module none, as at 1.0.0 |
| sandbox | `DynamicUser=yes`, `User=platmon`, `ProtectSystem=strict`, `NoNewPrivileges=yes` | the same |
| API | `/api/samples` 200 (404 before); `/api/observation-samples?group=storage` 200 | the same |
| fleet server | registered in `platmon-hub` 1.1.0 (raw capture on) on the x86 PC: Live, every core publication from ID 1 captured, no replay loss | the same |

Replay memory, sampled every minute from the restart, default `[replay]` (600 s, 16 MiB), with the
fleet server polling the service. The Pi kernel runs with `cgroup_disable=memory`, so it has no cgroup
figure.

| minutes after start | Orin RSS | Orin cgroup `MemoryCurrent` | Pi RSS | replay records (Orin / Pi) |
| --- | --- | --- | --- | --- |
| 1.6–2.2 | 29.7 MiB | 23.6 MiB | 32.2 MiB | 134 / 94 |
| 5.3 | 35.2 MiB | 28.4 MiB | 33.8 MiB | 318 / 277 |
| 10.4 / 9.7 | 37.5 MiB | 31.6 MiB | 35.4 MiB | 600 (full) / 584 |
| 13.5 / 12.8 | 37.5 MiB | 31.6 MiB | 35.6 MiB | 600 / 600 |
| 17.5 / 16.9 | 37.5 MiB | 31.7 MiB | 35.6 MiB | 600 / 600 |

RSS stopped growing once the buffer held 600 s: the default buffer costs about 12.6 MiB on the Orin
(from 24.9 MiB at 54 s) and about 4 MiB on the Pi, in proportion to the core publication size (about
10.3 KB on the Orin and 5.3 KB on the Pi against 19.4 KB on the x86 PC). Over the last 6–7 minutes RSS
moved by +12 KiB (Orin) and +100 KiB (Pi). The fleet server's capture lag over ten minutes was p50
2.6 s and p95 5.0 s on both boards, its 5 s replay poll.

CPU, measured as in the [budget](../performance/budget.md): `v1.3.0` (`e767176`) from `git archive`,
natively on loopback port 19797 next to the boards' own services (which the fleet server kept
polling), the shipped INI with only `[http]` bind/port changed (A) and additionally
`[replay] enabled = no` (B), `benchmarks/service_cpu.py` with 30 s warmup + 120 s per window, one
client polling `/api/stats` every second. Both boards ran at the same time, 15:08–15:18 KST.

| board | 1: A (replay on) | 2: B (off) | 3: B (off) | 4: A (on) | replay (A − B means) | release target |
| --- | --- | --- | --- | --- | --- | --- |
| Orin Nano | 1.884 % | 1.769 % | 1.767 % | 1.875 % | +0.11 pp | every window ≤ 2.5 % |
| Raspberry Pi 4 | 2.108 % | 1.800 % | 1.942 % | 2.067 % | +0.22 pp | every window ≤ 2.5 % |

Under the previous 2.0 % target the Pi's replay-on windows would fail; the owner raised the target to
2.5 % the same day ([budget](../performance/budget.md#release-target-raised-to-25--2026-10-18)). Replay
adds about 2.2 ms per collection on the Pi, at the per-feature review criterion of about 2 ms. All 963
`/api/stats` requests answered 200; no collection failure, overrun or missing sample; collection took
at most 22 ms (Orin) and 16 ms (Pi); every window exited normally and released its port. These windows
have no replay reader: the fleet server's `/api/samples` reads add to this, and the boards' services
used 2.42 % (Orin) and 2.64 % (Pi) over the 15 minutes they were polled by it.

This closes the ARM service and replay-memory gates for 1.3.0. Still open: replay memory over hours,
and the fleet server's 24-hour compression ratio on these boards (its ADR-0006).

## 1.2.0 release gate (2026-10-11)

Changes since 1.1.0: batteries and external power supplies as the low-frequency group `battery` (#68),
the Temperature / Power & battery view split (#69), a thermal zone reported once instead of twice (#67)
and a request deadline on the HTTP frontend (#67). A minor release by the repository's rule: the
additions are a new `/api/observations` group within schema **2**, a new `[battery]` config section and
a new view, all compatible. `/api/stats` keeps every documented key, unit and type and
`schema_version` 1; what changes there is the membership of `temperature`, which the API already
declines to promise (a channel that cannot be read is left out). No endpoint, status code, 503 rule,
`no-store` header or packaging layout changes.

Verified for this release:

| check | result |
| --- | --- |
| `pytest` at the release commit, locally | 897 passed, 2 skipped (the Python 3.14 profile modes) |
| CI on Python 3.9 and 3.13, plus the package job | pass on #67, #68, #69, #70 and on merged `main` at each |
| `scripts/packaging/package.py` then `scripts/packaging/check_package.py` | `platmon_1.2.0-1_all.deb` smoke pass (server, CLI, API, web, SVG) |
| `SHA256SUMS` of the built files | `sha256sum -c` OK for the `.deb`, the archive and `BUILD.json` |
| dpkg install, upgrade and downgrade | the CI package job (`scripts/packaging/check_package_install.py`) on every change above |
| x86_64 PC (Ubuntu 26.04, kernel 7.0, 22 cores, 28 temperature channels after #67, NVMe, Intel Wi-Fi, one battery) | the package installed and restarted as the real systemd service over four revisions (1.1.0-1 → -2 → -3 → -4) with the config replaced without a prompt; `/api/observations` served the `battery` group `ok` with `duration_ms` 101.8 on its own thread, and the core collection unchanged |
| the battery group's cost, on that PC | one reading 101.20 ms elapsed and 0.594 ms thread CPU, behind the ACPI driver's 1000 ms cache; at the 60 s default about 0.001 pp of one core, with the core cycle untouched ([budget](../performance/budget.md)) |
| both viewers on that PC | the owner confirmed the battery in the `platmon` command and, after the polling fix (#70), in the web page; the page in this commit is byte-identical to the one they checked |
| the fleet server's contract (`platmon-hub`) | its own `protocol.observations()` accepts the new group, its alert rule reports no optional-endpoint error, and `/api/observations` is 4.2 kB against its 512 kB bound |

Not verified, and therefore the gates still open before this draft is published:

- **No ARM device acceptance for 1.2.0.** As at 1.1.0, neither an Orin Nano nor a Raspberry Pi 4 was
  available. The service's sandboxing, startup and the boards' own readings are unverified at this
  version, and the 1.0.0 lifecycle evidence below does not carry over.
- **No ARM CPU measurement with the battery group.** On a board with no power supply class the group
  reports `unavailable` and its thread does one listing per interval, so the added cost should be
  negligible there — but that is reasoning, not a measurement, and the 2.0 % target was last measured
  per board at 1.0.0.
- **No board with power rails ran the new Power & battery view.** `VDD_IN`, the fans and `MAXN_SUPER`
  are covered by fixtures and by the x86 PC's empty rail set, not by a Jetson.
- **The power cost of reading a battery is unmeasured.** It is the reason the default interval is 60 s
  rather than the 10 s floor, and the one number behind that choice with no measurement under it.
- **The power rails and the battery have no history series**, so neither appears in `/api/history` or in
  the Power & battery view's Recent history panel, which the view therefore does not have. Recorded in
  [remaining work](../development/remaining-work.md); not a regression, and not closed by this release.

Publishing the draft therefore needs the ARM package acceptance and a CPU window per board, recorded
here as 1.0.0's were. The draft release and its artifacts are the review point, not a release decision.

## 1.1.0 release gate (2026-10-11)

Changes since 1.0.0: generic GPU and NPU collectors (#63), the web page's history sections (#62), the
live view's six views with scrolling (#64, #65) and five fixes found by running 1.0.0 on a PC (#61).
`/api/stats` gains `npu` within `schema_version` 1; no `platmon.ini` key, endpoint or packaging layout
changes, and `--view` is the only new command option.

Verified for this release:

| check | result |
| --- | --- |
| `pytest` at the release commit, locally | 859 passed, 2 skipped (the Python 3.14 profile modes) |
| CI on Python 3.9 and 3.13, plus the package job | pass on #61, #62, #63, #64, #65 and this change |
| `scripts/packaging/package.py` then `scripts/packaging/check_package.py` | `platmon_1.1.0-1_all.deb` smoke pass (server, CLI, API, web, SVG) |
| `SHA256SUMS` of the built files | `sha256sum -c` OK for the `.deb`, the archive and `BUILD.json` |
| dpkg lifecycle, 1.0.0-1 → 1.1.0-1 in a disposable Ubuntu 24.04 container | install, config-preserving upgrade **and downgrade**, disabled/masked state, remove/purge, source-unit refusal and invalid-config recovery all pass |
| x86_64 PC (Ubuntu 26.04, 22 cores, 38 thermal zones, 4 interfaces) | the new live view driven through a pty against the installed 1.0.0 service: six views, every switching and scrolling key, resize 30–119 columns, `NO_COLOR`/`PLATMON_ASCII`, the offline banner over cached data, `q` restoring the terminal |
| GPU and NPU readers (#63), on that PC | Intel Arc (`i915`) 4.7 % idle / 43.7 % under a VA-API load; Intel AI Boost (`intel_vpu`) 0 % idle with a 1400 MHz ceiling; service CPU 0.83 % of one core, measured against 0.96 % before |

Not verified, and therefore the gates still open before this draft is published:

- **No ARM device acceptance for 1.1.0.** The 1.0.0 package was installed, run as the real systemd
  service and purged on an Orin Nano and a Raspberry Pi 4 (below); none of that was repeated for this
  version, because neither board was available to the change. The service's sandboxing, startup and the
  boards' own readings are unverified at 1.1.0.
- **No ARM CPU re-measurement.** #63 adds two collectors that run on every collection. Their cost was
  measured only on the PC above, where the whole process fell from 0.96 % to 0.83 % of one core. The
  2.0 % target was last measured on the boards at 1.0.0, before those collectors existed, so the ARM
  result does not carry over. A Jetson keeps its own GPU source and has no accel class, so its added
  path is a `not_detected` check rather than a reader, but that is reasoning, not a measurement.
- The new live view has not been run on a Jetson or a Raspberry Pi: its Jetson-specific rows (L4T,
  power rails, `MAXN_SUPER`, the 85/95 °C levels) are covered by fixtures only.
- The web page's history sections (#62) were checked in the harness and a real Chromium during #62, not
  again at this release commit.

Publishing the draft therefore needs the ARM package acceptance and a CPU window per board, recorded
here as 1.0.0's were. The draft release and its artifacts are the review point, not a release decision.

## 1.0.0 release gate (2026-10-10)

The default configuration since the enablement policy (every feature on; Probe idle without targets;
PSI on where the kernel provides it, now including the Raspberry Pi) was measured on both boards against
the unchanged target: the whole process at most 2.0 % of one core.

- Runtime: `9617806b9945dfe5acc2b3e7aceb6f75c0f211ac` (main after #59), from `git archive`, natively on a
  loopback test port next to the boards' own services. The INI is the shipped `platmon.ini` with only
  `[http]` bind/port changed (sha256 `a7ae2251538e…`, same on both boards).
- Method: `benchmarks/service_cpu.py`, 4 windows per board, each 30 s warmup + 120 s measurement, one
  client polling `/api/stats` every second. Both boards ran at the same time, 13:31–13:41 KST.
- The 1.0.0 release commit adds the web history label fix, the version and documentation on top of this
  runtime. Neither changes collection or `/api/stats`.

| board | window 1 | window 2 | window 3 | window 4 | result |
| --- | --- | --- | --- | --- | --- |
| Orin Nano | 1.742 % | 1.650 % | 1.702 % | 1.867 % | every window <= 2.0 % |
| Raspberry Pi 4 | 1.802 % | 1.579 % | 1.675 % | 1.675 % | every window <= 2.0 % |

All 963 `/api/stats` requests answered 200; no collection failure was logged; every window exited
normally (no forced kill) and released its port. RSS at the end of a window: 22.8–29.0 MiB (Orin),
25.5–28.1 MiB (Pi). The production services on port 9797 kept answering throughout.

This gate covers the default configuration only. The earlier optional all-on results above 2 % (with
configured Probe targets and history retention filled) stay as recorded below, and Storage/Wi-Fi call
p95 above 2 ms is unchanged. Raw files: `~/platmon-gate-1.0-9617806/default-{1..4}.json` on each board
(sha256 prefixes Orin `3db58330 863cd659 a23036ae 3bf2e287`, Pi `3f297379 207c587f f392f202 d01f2366`).

### Package acceptance on the devices (2026-10-10)

`platmon_1.0.0-1_all.deb`, built from the 1.0.0 release branch (head `1f97497`), installed with APT on both
boards and run as the real systemd service, then purged. The service got a loopback test INI on port
19797, placed before the install and kept by dpkg. An `/etc/platmon` left by an earlier source install on
the Orin was moved aside and restored unchanged. The package's preinst refuses to install next to a
running Docker platmon, as documented, so the Orin's Docker service was stopped for the test (about one
minute) and the same container was started again.

| check | Orin Nano (Ubuntu 22.04, Python 3.10) | Raspberry Pi 4 (Debian 13, Python 3.13) |
| --- | --- | --- |
| service active and enabled | pass | pass |
| DynamicUser (not root), NoNewPrivileges | pass | pass |
| `/api/status` ready, `/api/stats`, observations, history, web page `v1.0.0` | pass | pass |
| `platmon --version` = `platmon 1.0.0` | pass | pass |
| readings as the sandboxed user | 6 temperatures, 3 power rails, 2 fans, GPU, `MAXN_SUPER`, CPU frequency; PSI unavailable (kernel) | CPU temperature, PSI; no GPU/power/fans (board) |
| `levels.temperature` | `[85.0, 95.0]` | `[75.0, 80.0]` |
| purge: package gone, port released, prior state back | pass | pass |

Both logs end in `RESULT: PASS` (`~/platmon-acceptance-1.0.0/acceptance.log` on each board). The first Orin
attempt stopped at the preinst check before anything was installed; it left only a not-installed dpkg
entry, which the passing run removed. The Pi had rebooted at 14:47 for an unrelated reason; its
hand-started platmon (no autostart) was down before the test and was restarted afterwards.

## Earlier records

The pre-1.0.0 candidate records (2026-10-09: container visibility, the default enablement policy,
the final and resumed candidates and their integration evidence) are in this file as of `b96aba8`.
