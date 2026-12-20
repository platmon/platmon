# Deployment and operations

> **TL;DR**
> - Pick one deployment: the Debian package (recommended), a source install under systemd, or a locally
>   built Docker image; all listen on port 9797.
> - All three run the native server: the source install from `native/build.sh`'s build of the checkout,
>   the container from its own build stage.
> - `[http] bind` and `web` choose who can read it: everything (the default), the API without the page,
>   or this host only ([Choosing what is served](#choosing-what-is-served)).
> - CPU energy (RAPL) needs an opt-in permission step, with a side-channel risk to weigh first
>   ([CPU energy](#cpu-energy-rapl)).
> - Expose the unauthenticated API only to trusted networks. The repository ships a Dockerfile, not an
>   image: publishing a built image distributes its GPL/LGPL base userland.

platmon runs one collector service on the monitored device. Choose
**one** of these deployment methods: a Debian package, source systemd
installation, or Docker. The systemd and Docker startup scripts refuse
a conflicting running or boot-enabled instance; both normally use
TCP port 9797.

```mermaid
flowchart TB
    subgraph Host["Monitored Linux host - choose one deployment"]
        Choice{"Installation method"}
        Choice --> Deb["Debian package<br/>server: /usr/lib/platmon/platmon-server"]
        Choice --> Source["Source installation<br/>code: /opt/platmon"]
        Deb --> Unit["systemd: platmon.service<br/>config: /etc/platmon/platmon.ini"]
        Source --> Unit
        Choice --> Container["Locally built Docker container<br/>code: /opt/platmon<br/>host networking"]
        Config["Checkout platmon.ini"] -->|"read-only mount"| Container
        Mounts["Host root and firmware<br/>plus configured extra mounts"] -->|"read-only, root non-recursive"| Container
        Unit --> HTTP["Host HTTP listener<br/>configured bind and port<br/>default: 0.0.0.0:9797"]
        Container -->|"no port mapping"| HTTP
    end
    Clients["CLI, browser and API consumers<br/>on the host or a trusted network"] -->|"HTTP requests"| HTTP
```

The alternatives converge on one running service, not multiple collectors. For Docker, the host
network namespace and configured filesystem mounts determine what is visible; host networking
alone does not expose every host filesystem. See [Docker observation scope](../reference/docker-scope.md).

## Debian package

For Ubuntu/Debian-derived Linux, the `.deb` is the primary distribution.
Install it from the signed APT repository, or a checksum-verified package
file with APT, then use `systemctl` and `platmon` to operate it. The package installs the service as
`platmon.service` (the static native server, `/usr/lib/platmon/platmon-server`), web files under
`/usr/share/platmon` and configuration at `/etc/platmon/platmon.ini`. The source installation and
the container below run the same server, built from the checkout.

APT preserves edited configuration across updates. Existing source or
Docker installs require an explicit migration, not an in-place switch.
Follow [getting started](getting-started.md#requirements-and-installation)
and the authoritative
[packaging, migration and rollback procedures](../reference/packaging.md).

## Source installation with systemd

From a checkout, on a Linux device with systemd and Docker (to build the server and the `platmon` command).
Build them for this machine first, then install them:

```sh
native/build.sh                        # amd64 and arm64 (native/build-armhf.sh on 32-bit ARM)
deploy/systemd/install.sh              # install/update, enable at boot, start, add CLI
deploy/systemd/start.sh                # start or restart; readiness check via /api/stats
deploy/systemd/stop.sh                 # stop now; still enabled for the next boot
deploy/systemd/uninstall.sh            # disable and remove code, unit and CLI; keep config
deploy/systemd/uninstall.sh --purge    # also remove /etc/platmon config
```

The installer validates the candidate config with the built server before changing the service.
It stages the server and the web page, then replaces `/opt/platmon` and writes the Debian package's
unit, with these paths, to `/etc/systemd/system/`. After a `git pull`, build again before installing. A failed replacement or readiness check
attempts to restore the previous code and unit. A successful update retains
the previous files in a printed recovery directory. For limitations and
manual recovery, use [rollback](../reference/packaging.md#rollback).

The installer creates `/etc/platmon/platmon.ini` only when it does not
already exist, preserving user edits. Inspect logs with
`journalctl -u platmon`. An older source config may still use the
pre-9797 default port 8080; check its `[http] port`, or explicitly change
it if desired. `start.sh` prints the effective port.

Do not use these scripts to overwrite a package-managed installation:
use APT for packages.

## Docker on native Linux

The image builds the server in a Rust build stage (as `native/build.sh` does) and runs it on a plain
Debian base; its health check is `platmon-server health`. No ready-made image is published. Build locally from the repository
(see [Container image licensing](#container-image-licensing)):

```sh
deploy/docker/start.sh    # build/start; detect Jetson override; wait for health check
deploy/docker/stop.sh     # stop/remove the container; keep the local image
```

`start.sh` builds `platmon:local` and also installs/updates the
`platmon` terminal client in `~/.local/bin` when `native/build.sh` has built it on the host
(the image's build does not leave it there; without it the script says so and goes on); `stop.sh` leaves the
client installed. To remove it explicitly, run
`scripts/install-cli.sh --user --uninstall`.

The base Compose file is `deploy/docker/compose.yaml`. On Jetson, the
start script adds `deploy/docker/compose.jetson.yaml` when its
power-mode files are present. To run Compose manually from the
checkout root:

```sh
BUILDX_NO_DEFAULT_ATTESTATIONS=1 docker compose -f deploy/docker/compose.yaml up -d --build
# Jetson: add -f deploy/docker/compose.jetson.yaml after the base -f option
```

Re-run the start script after `git pull` to rebuild and apply code or
configuration changes. The BuildKit environment variable disables default
provenance attestations: on affected Docker versions, attestations can
otherwise change the image identity despite unchanged source and allow
the running image to be removed. `compose.yaml` also sets
`provenance: false`.

The supplied Compose configuration uses **host networking** on native
Linux Docker Engine, to observe host network interfaces and Wi-Fi.
The service binds directly to the `[http] bind`/`port` from the
root `platmon.ini`; there is no Docker port mapping in host mode.
Host network mode shares the network namespace, including Probe's
loopback meaning the host. It does **not** require host PID/mount
namespaces, privileged mode or the NVIDIA container runtime. A
custom bridge configuration instead sees its own interfaces.

Important read-only mounts and their effects:

- `/sys/firmware` exposes the device tree used for board detection;
  without it, Jetson may be misidentified as a generic PC and lose
  board-specific readings.
- The host `/` is bound read-only and **non-recursively** at
  `/host/root` to read host filesystem capacity, OS and L4T release,
  without recursively exposing `/proc`, `/sys` or `/run`.
- `platmon.ini` is mounted read-only as the service configuration.
- Other host filesystems, such as `/boot/efi` or an external data
  filesystem, need explicit read-only directory mounts. Unmounted
  partitions do not automatically provide filesystem capacity.

The image runs as an unprivileged user; health is unhealthy until a
current `/api/stats` snapshot is available. The Docker setup shares
host network visibility but does not expand filesystem visibility
beyond its configured mounts. See
[Docker observation scope](../reference/docker-scope.md) for the
actual audited platform comparison, sample extra mounts and limits.
This host-network configuration was validated with **native Linux
Docker Engine**, not assumed to work identically on Docker Desktop.

## CPU energy (RAPL)

On Intel and AMD x86 hosts, platmon reads the CPU's energy counters from the powercap interface
(`/sys/class/powercap/intel-rapl:*/energy_uj`; [API](../reference/api.md#cpu-energy-rapl)). Current
kernels make these files readable by root only, and the service runs unprivileged (`DynamicUser=yes`), so
by default the readings are left out and the `power` collector reports `permission_denied`. Granting
access is an opt-in step.

**Risk first.** The counters were made root-only because of a power side channel (PLATYPUS,
CVE-2020-8694 and CVE-2020-8695): a process that can read them can learn about data other processes work
on. Grant them to a dedicated group that only the service is in, never to everyone (`chmod o+r` or
`MODE="0444"` reopens the side channel to every local user). Do not do it on a host where untrusted users
or workloads run beside the service.

For the Debian package or the source installation (systemd):

```sh
sudo groupadd --system platmon-energy
# the counters to that group, at every boot and when the driver loads
sudo tee /etc/udev/rules.d/90-platmon-rapl.rules > /dev/null << 'EOF'
SUBSYSTEM=="powercap", ACTION=="add", RUN+="/bin/sh -c 'chgrp platmon-energy /sys%p/energy_uj && chmod g+r /sys%p/energy_uj'"
EOF
sudo udevadm control --reload && sudo udevadm trigger --subsystem-match=powercap --action=add
# the service in that group: a drop-in, so the package's unit is not edited
sudo mkdir -p /etc/systemd/system/platmon.service.d
printf '[Service]\nSupplementaryGroups=platmon-energy\n' | sudo tee /etc/systemd/system/platmon.service.d/rapl.conf
sudo systemctl daemon-reload && sudo systemctl restart platmon
```

`ls -l /sys/class/powercap/intel-rapl:0/energy_uj` then shows `-r--r----- root platmon-energy`, and
`/api/stats` lists `RAPL package-0` from the second collection on. To undo it, remove the rule and the
drop-in, reload both and reboot (the files' mode returns at boot).

In the container, after the same group and udev rule on the host, add the group's number to the service
(`group_add: ["<gid>"]` under `services.platmon` in a Compose override, the number from
`getent group platmon-energy`); the container sees the host's `/sys` and its group by number only.

Not verified on hardware yet: the steps follow the kernel's powercap and systemd documentation.

## Choosing what is served

One listener serves the API (`/api/*`), `/text` and, with `web = yes`, the web page at `/`. The page is
static and reads the same API from the browser, so serving it needs the API on a reachable address. The
`platmon` command and platmon-hub are clients of the API, not parts of the service. Two `[http]` keys
choose what is served, on Linux and Windows alike:

| Use | `bind` | `web` | Who can read it |
| --- | --- | --- | --- |
| Browser, Hub and CLI (the default) | `0.0.0.0` | `yes` | the host and its networks |
| Hub and remote CLI, no page | `0.0.0.0` | `no` | the host and its networks; `/` answers 404 |
| This host only | `127.0.0.1` | `no` (or `yes`) | programs on the host: `platmon` with no address, `curl localhost:9797` |

The page's files come from the web directory (`--web DIR`): in the packages `/usr/share/platmon/frontends/web`,
which the `platmon-frontend` package installs. The server lists none of them; it sends any file there of a
type it knows (`.html`, `.js`, `.css`, `.svg` and a few more) and nothing else, and the page reads its
levels and version from `/api/status`. A package installed without `platmon-frontend`
(`--no-install-recommends`, or `apt-get upgrade` from 1.10.0, which installs no new package) keeps `web = yes`
working for the API, and `/` answers 404 naming `platmon-frontend`: install it, or set `web = no`. The source
installation, the container and the Windows zip and installer always have the page.

With `bind = 127.0.0.1` the Hub cannot reach the device. To open the page from another machine anyway, use
an SSH tunnel (`ssh -L 9797:127.0.0.1:9797 user@device`, then `http://localhost:9797` there) with `web = yes`.
A loopback listener is still open to every local user and process, as `0.0.0.0` already is; there is no
per-user access control.

The service answers requests made to an address, to `localhost`, to the device's host name and to that name
with `.local`. If you reach the device under another name (a DNS name such as `orin.lab.example`, or a
reverse proxy that forwards its own name), list it, or the service answers 421:

```ini
[http]
hosts = orin.lab.example
```

`hosts = *` accepts every name; use it only where a reverse proxy in front of a loopback listener already
decides who gets through. See [Host header](../reference/api.md#host-header).

## Network troubleshooting

The API has **no authentication**; expose it only to trusted networks.
By default `[http] bind = 0.0.0.0` listens on all IPv4 interfaces
on port 9797 (`ss -ltn` shows `0.0.0.0:9797`). For IPv6, set `bind = ::` (every IPv6 interface, `[::]:9797`),
`::1` or one of the device's IPv6 addresses, without brackets; the browser and Hub then use
`http://[address]:9797/`. An IPv6 `bind` serves IPv6 only, on Linux and Windows alike (`IPV6_V6ONLY`): one
listener serves one address family, so a device reached over both keeps `0.0.0.0` or uses `::` where its
clients have IPv6. A link-local address with a zone (`fe80::1%eth0`) is not taken. `platmon-server
config-check` refuses a host name, a bracketed address or anything else that is not an IP address before
the service is started.

If the device answers locally but another machine cannot connect,
check in this order:

1. **Local service and bind:** `curl -s localhost:9797/api/status`
   and `ss -ltn` on the device. Check the configured port, especially
   after an upgrade from a source config that used 8080.
2. **Host firewall and subnet:** allow inbound TCP only from a trusted
   subnet (example: `sudo ufw allow from 192.168.1.0/24 to any port 9797 proto tcp`,
   replacing the subnet to match your network). Confirm both hosts
   have a route between them.
3. **Network isolation:** an access point or switch may isolate clients
   despite a permissive firewall. Check the Wi-Fi/VLAN policy and
   network reachability.

If the device answers `421` with "Host ... is not this device's address or name", the connection works
and the name does not: use the device's address or host name, or add the name to `[http] hosts`
([Choosing what is served](#choosing-what-is-served)).

When `[http] bind` is `127.0.0.1`, remote access is intentionally
blocked. If using Docker's host-network mode, changing the INI affects
the host listener directly, not a Compose port mapping.

## Container image licensing

platmon itself is [Apache-2.0](../../LICENSE); the server's one dependency, the `libc` crate, is MIT or
Apache-2.0. The image's runtime base, `debian:13-slim`, and its build stage, `rust:1.88-slim`, are
Debian-based and include GPL/LGPL system software such as `bash`, `coreutils`, `apt` and `glibc`
(the built image contains the runtime base and the static server, not the build stage).

- The repository distributes the Dockerfile and Compose configuration,
  **not** a prebuilt container image. Building and running an image
  locally does not by itself distribute it.
- Publishing a built image to a registry or handing it to someone
  distributes the bundled components and creates corresponding license
  compliance obligations, such as keeping notices and providing the
  applicable source. platmon remains Apache-2.0.
- The Dockerfile uses a plain Debian base instead of an NVIDIA L4T
  image; it does not bundle NVIDIA binaries.

This summarizes the project's distribution policy and is not legal advice.
