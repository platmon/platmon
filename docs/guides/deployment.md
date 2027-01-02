# Deployment and operations

> **TL;DR**
> - Pick one deployment: the Debian package (recommended), a source install under systemd, or a locally
>   built Docker image; all listen on port 9797.
> - All three run the native server: the source install from `native/build.sh`'s build of the checkout,
>   the container from its own build stage.
> - `[http] bind` and `web` choose who can read it: this host only (the default), or other machines
>   too, with or without the page ([Choosing what is served](#choosing-what-is-served)).
> - platmon-hub on another machine needs the device opened to it: `sudo platmon set hub <its address>`, a VPN
>   address or an SSH tunnel ([how](#reading-a-device-from-another-machine)).
> - CPU energy (RAPL) needs an opt-in permission step, with a side-channel risk to weigh first
>   ([CPU energy](#cpu-energy-rapl)).
> - Expose the API only to trusted networks; `sudo platmon set token` makes it ask other machines for a token
>   ([how](#a-token)). The repository ships a Dockerfile, not an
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
        Unit --> HTTP["Host HTTP listener<br/>configured bind and port<br/>default: 127.0.0.1:9797"]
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
| This host only (the default) | `127.0.0.1` | `yes` (or `no`) | programs on the host: `platmon` with no address, a browser there, `curl localhost:9797` |
| Browser, Hub and CLI elsewhere | `0.0.0.0` | `yes` | the host and its networks |
| Hub and remote CLI, no page | `0.0.0.0` | `no` | the host and its networks; `/` answers 404 |

Up to 1.12.0 the default on Linux was `0.0.0.0`. An upgrade keeps an edited `platmon.ini`, but replaces an
untouched one, and a file without a `bind` line follows the new default: the device then answers itself only,
and the package says so as it upgrades. The Docker container reads the checkout's `platmon.ini`, so a
`git pull` changes it there. To keep a device open, set `bind` as below.

The page's files come from the web directory (`--web DIR`): in the packages `/usr/share/platmon/frontends/web`,
which the `platmon-frontend` package installs. The server lists none of them; it sends any file there of a
type it knows (`.html`, `.js`, `.css`, `.svg` and a few more) and nothing else, and the page reads its
levels and version from `/api/status`. A package installed without `platmon-frontend`
(`--no-install-recommends`, or `apt-get upgrade` from 1.10.0, which installs no new package) keeps `web = yes`
working for the API, and `/` answers 404 naming `platmon-frontend`: install it, or set `web = no`. The source
installation, the container and the Windows zip and installer always have the page.

A loopback listener is still open to every local user and process, as `0.0.0.0` already is; there is no
per-user access control.

### Reading a device from another machine

platmon-hub, a browser or the `platmon` command on another machine needs one of these. Each lets in only the
machines that should read the device; [a token](#a-token) can be asked for besides. Hub takes plain `http://` addresses
without credentials, so a proxy that asks for a password or serves HTTPS only does not work between Hub and
a device.

| Way | `[http] bind` on the device | Address in Hub | Suits |
| --- | --- | --- | --- |
| `platmon set hub` | `0.0.0.0`, set by the command | `http://<device-ip>:9797` | one trusted network |
| VPN (WireGuard, Tailscale) | the device's VPN address | `http://<vpn-ip>:9797` | separate networks; the traffic is encrypted |
| SSH tunnel | `127.0.0.1`, unchanged | `http://127.0.0.1:19801` | one or two devices |

**`platmon set hub`.** On the device, name the machines that may read it by IP address:

```sh
sudo platmon set hub 192.168.0.10                # add one, or several: set hub 192.168.0.10 192.168.0.11
platmon get hub                                  # the addresses set
sudo platmon unset hub 192.168.0.10              # take one back
sudo platmon unset hub                           # take all back: this device only again
```

On Windows run the same without `sudo` in a terminal opened with *Run as administrator*. On a device without the
`platmon` command (`--no-install-recommends`), the server has it: `sudo /usr/lib/platmon/platmon-server set hub ...`.

The command writes `hubs` and, where the service listened on this device only, `bind` to `platmon.ini`, and restarts
the service. The server then closes every connection from another address, whatever the firewall does; the
device itself is always answered. A `bind` other than a loopback address stays as it is. Up to 16 addresses, all IPv4
or all IPv6; upgrades keep them. Where ufw or firewalld is active (firewalld: its default zone), or on Windows, it
also adds the firewall rule and `unset hub` removes it; after a change of `port`, run `set hub` again and
remove the old port's rule yourself. Any program or browser on a machine you name can read the device. An
address is not a proof of identity: on a network whose members you do not trust, use a VPN. Give the Hub's machine
a fixed address (a DHCP reservation), or the device closes to it when the address changes.

The same by hand, also for the Docker container, whose `platmon.ini` is the checkout's; restart afterwards:

```ini
[http]
bind = 0.0.0.0
hubs = 192.168.0.10, 192.168.0.11
```

#### A token

`platmon set hub` goes by the address. On a network you share, or where another machine may get the Hub's address,
make the device ask for a token too:

```sh
sudo platmon set hub 192.168.0.10 --token   # opens the device to the Hub and makes a token, in one step
```

Before running it, open **Devices**, **Add device**, **Wait for devices** in platmon-hub 1.4.0 or later (started with
`--web-admin`). The device then asks the Hub to register it, with its name, port and token, and both show a code: press
**Approve** if they are the same. Nothing has to be copied. The Hub's computer must let in TCP port 9788; where the Hub waits
on another port, add `--hub-port PORT` (the Hub's page shows the whole command).

Without that, the command also prints one line with the device's address, token and name, such as
`http://platmon:<token>@192.168.0.151:9797/#orin`. Paste it into the address field of **Add device**, or into
`platmon-hub nodes --file nodes.json add --line`. Treat the line as a password. The token alone:

```sh
sudo platmon set token      # makes a token, shows it once and restarts the service
platmon get token           # whether one is set
sudo platmon unset token    # no longer ask for it
```

A browser asks for the token as the password, with any user name. Hub 1.3.0 and older cannot send one: upgrade the Hub
first. Requests from the device itself need none, so the `platmon` command, the tray and a browser
on the device work as before. The `platmon` command, the tray and the Prometheus exporter cannot send a token yet: they
cannot read such a device from another machine.

- The token is added to `hubs`, not a replacement: `set token` changes neither `bind`, `hubs` nor the firewall. For
  machines whose address changes, set `bind = 0.0.0.0` with empty `hubs` by hand and rely on the token alone.
- `set token`, or `set hub` with `--token`, again makes a new one; the old one stops working at once, and Hub misses
  the device until it has the new one. To add a second Hub, run `set hub` without `--token` and give it the same token.
- `platmon.ini` holds the token's SHA-256 only, so a lost token cannot be read back: make a new one. Tokens are always
  made by the command, since a short one could be found from its hash.
- It does not encrypt: whoever can read the network's traffic sees the token and the readings. Use a VPN against that.
- Requests through a reverse proxy or an SSH tunnel that ends on the device come from the device itself, so none is
  asked; Hub's own page shows its devices to every user of the Hub's computer.
- Before going back to 1.13.0 or older, run `unset token`: those releases refuse a `platmon.ini` with the key and do
  not start.

For the Docker container, `platmon-server set token --print` makes a token and the line to put in the checkout's
`platmon.ini`, and changes nothing:
`docker compose -f deploy/docker/compose.yaml exec platmon /opt/platmon/platmon-server set token --print`. Restart the container afterwards.

**VPN.** With the device's VPN address as `bind`, only that network reaches the port; the Hub's machine must
be in it. `platmon` on the device then needs the address too (`platmon <vpn-ip>`). If the VPN is not up yet
at boot, the service fails to listen and systemd tries again every 5 s until the address is there.

**SSH tunnel.** On the Hub's machine, one tunnel and one local port per device, running for as long as Hub
should read it:

```sh
ssh -N -L 19801:127.0.0.1:9797 user@device
```

For the web page in a browser, the same tunnel serves `http://localhost:19801`.

### Names a request may use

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

Without [a token](#a-token) the API has **no authentication**; expose it only to trusted networks.
By default `[http] bind = 127.0.0.1` listens on port 9797 for this host only (`ss -ltn` shows
`127.0.0.1:9797`); `bind = 0.0.0.0` listens on all IPv4 interfaces (`0.0.0.0:9797`).
For IPv6, set `bind = ::` (every IPv6 interface, `[::]:9797`),
`::1` or one of the device's IPv6 addresses, without brackets; the browser and Hub then use
`http://[address]:9797/`. An IPv6 `bind` serves IPv6 only, on Linux and Windows alike (`IPV6_V6ONLY`): one
listener serves one address family, so a device reached over both uses `0.0.0.0`, or `::` where its
clients have IPv6. A link-local address with a zone (`fe80::1%eth0`) is not taken. `platmon-server
config-check` refuses a host name, a bracketed address or anything else that is not an IP address before
the service is started.

If the device answers locally but another machine cannot connect,
check in this order:

1. **Local service and bind:** `curl -s localhost:9797/api/status`
   and `ss -ltn` on the device. `127.0.0.1:9797` there is the default, which no other machine
   reaches ([open it](#reading-a-device-from-another-machine)). Check the configured port,
   especially after an upgrade from a source config that used 8080.
2. **Hubs, host firewall and subnet:** with `hubs` set (`platmon get hub`), the service closes connections
   from any other address: [add the machine](#reading-a-device-from-another-machine). Without it, allow
   inbound TCP only from a trusted subnet (example: `sudo ufw allow from 192.168.1.0/24 to any port 9797
   proto tcp`, replacing the subnet to match your network). Confirm both hosts have a route between them.
3. **401:** the device asks for [a token](#a-token) and got none, or another one.
4. **Network isolation:** an access point or switch may isolate clients
   despite a permissive firewall. Check the Wi-Fi/VLAN policy and
   network reachability.

If the device answers `421` with "Host ... is not this device's address or name", the connection works
and the name does not: use the device's address or host name, or add the name to `[http] hosts`
([Choosing what is served](#choosing-what-is-served)).

When `[http] bind` is `127.0.0.1` (the default), remote access is intentionally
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
