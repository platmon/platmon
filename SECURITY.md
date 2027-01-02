# Security policy

> **TL;DR**
> - Report a vulnerability privately with GitHub's **Report a vulnerability** button
>   ([new advisory](https://github.com/platmon/platmon/security/advisories/new)), not in a public issue.
> - Fixes are made for the latest release only.
> - The HTTP API is read-only and, until a token is set, has no authentication by design: anyone who can reach the
>   port can read the device's readings. That is documented behavior; what goes beyond it is a vulnerability.

## Supported versions

| Version | Security fixes |
| --- | --- |
| The latest release | yes |
| Older releases | no: upgrade to the latest release |

The APT repository's `stable` suite always carries the latest release.

## Reporting a vulnerability

Use [private vulnerability reporting](https://github.com/platmon/platmon/security/advisories/new). Please
include:

- the version (`/usr/lib/platmon/platmon-server --version`) and how it was installed (APT, release
  file, source, Docker);
- the device, OS release, kernel and architecture;
- what you changed in `platmon.ini`, if anything;
- the steps or the request that show the problem, and what an attacker gains.

platmon is a personal project maintained in spare time. Expect a first answer within about a week. A
confirmed vulnerability is fixed in a new release first and described in a published advisory afterwards;
reporters are credited unless they ask not to be.

Do not test against devices you do not own or operate.

## What the service exposes

The service answers HTTP `GET` only. No request changes the host, starts a collection or runs a command;
settings come from `platmon.ini` alone. `platmon set` and `unset` (`hub`, `token`), run by an administrator on the device, edit
that file, the host's firewall and restart the service.

There is **no TLS**, and no authentication until `platmon set token` has made a token, which every other machine must
then send; the device itself never needs it, and `platmon.ini` holds only its SHA-256. By default the service listens on `127.0.0.1:9797`,
for programs and users of the device itself (up to 1.12.0 the Linux default was `0.0.0.0:9797`, every IPv4
interface; a configuration that says so keeps it). Whoever can reach that port can read:

- the host name, board model, OS release, kernel version, architecture and uptime;
- CPU, GPU/NPU and memory use, pressure, temperatures, power rails, fans and the power mode;
- interface names with their counters and rates, disk names with their I/O, file systems with their mount
  points and capacity;
- battery state, the connected Wi-Fi interface's signal, and the configured probe targets with their
  connect times;
- with `[processes] enabled = yes` (off by default): process names, PIDs and systemd unit names.

Not collected or served: command lines, environment variables, file contents, IP or MAC addresses, SSIDs,
serial numbers.

Nothing is sent to the internet by itself. The one request there is **Check for updates** in the Windows tray's
menu: when a user chooses it, the tray (never the server) asks `api.github.com` over HTTPS for the latest
release's version, sending no version or device data, and downloads nothing.

The packaged service runs as a systemd dynamic user with `ProtectSystem=strict`, `ProtectHome=read-only`
and `NoNewPrivileges=yes`; `/root` and `/run/user` are inaccessible to it. It sees `/home` read-only, to report a separate
`/home` filesystem's capacity, and reads no file there; file permissions apply to it as to any other unprivileged user. The server accepts at most 32 connections and 8 from one address, gives a request 10 s in all, and limits
a line to 64 KiB and a request to 100 headers.

## What counts as a vulnerability

- A crash, hang or memory-safety problem caused by a network request or by the contents of `/proc` or
  `/sys` (the server aborts on a panic, which also ends collection).
- Reading a file outside the web page's allowlist, or any path that makes the service write, execute or
  change host state.
- Serving information beyond the list above, or any of it to another machine without the token where one is set.
- Script injection in the web page or the terminal client through a name the device reports (host name,
  interface, sensor, file system, process).
- A weakness in how packages are built, signed or published (the APT key, `SHA256SUMS`, build
  provenance).
- An escape from the systemd unit's sandbox.

Not a vulnerability: that without a token a reader on a reachable network can read the readings above, or that someone
who can watch the network's traffic sees the readings and the token in it.
Restrict who can reach the port instead ([below](#hardening)).

## Known limitations

<!-- Keep this list current: remove an entry when the issue that fixes it is released. -->

- Four or more client addresses that together hold 32 idle connections (at most 8 each) block other clients
  until the 10 s request limit ends them; collection is not affected.

## Hardening

- Keep the default `[http] bind = 127.0.0.1` where nothing else reads the device. Where something does, open
  it to that machine only: `platmon set hub <its address>`, a VPN address or an SSH tunnel. See
  [Reading a device from another machine](docs/guides/deployment.md#reading-a-device-from-another-machine).
- On a network you share, ask for a token too: `platmon set hub <its address> --token` ([how](docs/guides/deployment.md#a-token)).
- Serve the API without the page: `[http] web = no`.
- With any other `bind` and no `hubs`, limit the port with the host's firewall, or put a reverse proxy
  that adds TLS and authentication in front of a loopback listener.
- Leave `[processes]` off unless the readers of the API may see process names.
- Verify what you install: the APT key's fingerprint
  ([getting started](docs/guides/getting-started.md#requirements-and-installation)), `SHA256SUMS`, and
  the build provenance (`gh attestation verify`,
  [packaging](docs/reference/packaging.md)).
