# Processes

> **TL;DR**
> - The `processes` observation: the busiest processes by CPU and by memory, and the host's process
>   counts, from `/proc/<pid>/stat` every 5 s by default. **Off by default.**
> - Names only (`comm` and the cgroup unit), never command lines, environment or owners; anyone who can
>   reach the API sees them.
> - Linux only. Not kept in `/api/history`; kept in replay like every group.

A low-frequency group ([observations.md](observations.md)) named `processes`. Each observation reads
`/proc/<pid>/stat` of every process, keeps the `top` busiest by CPU and the `top` largest by memory (the
union, at most 2 × `top` rows), and counts the processes by state. It runs on its own thread every
`[processes] interval` seconds (5 by default, 2 to 3600), so its cost never delays the core collection.

**Off by default** (`[processes] enabled = yes` turns it on): it has been measured on a Jetson Orin Nano
and an x86 PC, not on a Raspberry Pi ([design and measurements](../development/processes-design.md)).

```json
"processes": {
  "data": {
    "scope": "host",
    "total": 512, "running": 1, "blocked": 0, "zombie": 0, "threads": 2036,
    "top": 10,
    "processes": [
      {"pid": 6696, "name": "gnome-shell", "kernel": false, "state": "S", "cpu_percent": 5.2,
       "rss_bytes": 317444096, "threads": 26, "unit": "org.gnome.Shell@ubuntu.service"}
    ]
  }
}
```

## Power estimate (experimental)

**An estimate, not a reading. Off by default** (`[processes] power_estimate = yes` turns it on, with
`enabled = yes`). The measured values in `/api/stats` do not change; the estimate is only here:

```json
"power_estimate": {
  "experimental": true, "method": "cpu_share", "reason": null,
  "readings": ["VDD_IN"], "scope": "input",
  "total_w": 6.2, "idle_w": 4.1, "dynamic_w": 2.1, "idle_window_s": 600.0,
  "processes": [{"pid": 6696, "watts": 0.42}]
}
```

- `total_w`: the device's average power over this observation's window, from the energy totals of its
  `input` readings, else its RAPL `package` readings ([api.md](api.md#energy)), each over its own covered
  time, added up. The window is that of the snapshots the service had published at the two observations,
  so it can be off by one core collection at each end. A total that moves only at its own reads (a
  battery, read every `[battery] interval`) may not have moved since the last observation: the window then
  goes on from the same start, and `total_w` stays the last window's until it moves.
- `idle_w`: the lowest `total_w` of the windows in the last 10 minutes (`idle_window_s`: how far back that
  went, shorter after a start or after the readings changed, e.g. a laptop's battery stopped discharging
  and its RAPL package took over). Until the device has idled in that time, it is too high and `dynamic_w`
  too low.
- `dynamic_w`: `total_w - idle_w`, never below 0. Each listed process gets `dynamic_w` × its
  `cpu_percent` / the `cpu_percent` of every process read in this observation (listed or not), so the
  rows do not add up to `dynamic_w` when processes are left out. `watts` is `null` where `cpu_percent` is.
- `reason` and every value `null`: `no_power_reading` (no `input` or `package` reading, e.g. Windows, a
  Raspberry Pi), `warmup` (the first observation, or the window has a gap, a restarted total or a service
  restart).

What it cannot see: the GPU, NPU and other devices' share (all of `dynamic_w` goes to CPU time), clock
frequency and idle states (a CPU second costs the same at any clock), and power that does not follow the
CPU at all. On a Jetson, `VDD_CPU_GPU_CV` measures CPU and GPU together, so a GPU-heavy process's power
is credited to whoever uses the CPU. Read it as a ranking of who drives the power, not as watts to bill.

A process that exits during a window is not read at the end of it, so its share goes to the processes
that remain: right after a load stops, the next observation credits its watts to the others (measured
below: 2.4 to 5.9 W on a Jetson). It is right again from the observation after.

Checked on a Jetson Orin Nano (L4T R36.5.2, `VDD_IN` as the input, 5 s observations, 150 s per phase),
against the measured `VDD_IN` above its idle:

| Load | Measured | `total_w` / `dynamic_w` | Per process |
| --- | --- | --- | --- |
| idle | 4.48 W | 4.46-4.53 / 0.01-0.08 | - |
| `stress --cpu 4` | 7.18 W (2.70 above idle) | 7.19-7.24 / 2.73-2.78 | the 4 workers 2.72-2.76 W together (99 % of `dynamic_w`), within ~2 % of the measured rise |
| a CUDA busy kernel, GPU at 100 % | 10.78 W (6.30 above idle) | 10.75-10.87 / 6.3-6.4 | the GPU process 0.3-1.5 W (5-23 %); the rest spread over CPU users, up to 2 W each |

So the totals are within about 1 % of the measured power, CPU-bound work is attributed well, and GPU work
is not: its power goes to whoever uses the CPU, and the ranking is wrong too. No x86 host was checked.

Why in the server: decided on #254, as an opt-in, labelled experiment beside this observation, so a
client does not have to join `/api/observations` and `/api/stats` itself. The rule that `/api/stats`
reports only what platmon reads still holds.

## Fields

| Field | Meaning |
| --- | --- |
| `scope` | `host` when the service runs in the host's PID namespace; `container` when it has its own (Docker without `pid: host`): then only the container's processes are listed. `null` if unknown |
| `total` | processes listed in `/proc` that could be read in this observation |
| `running`, `blocked`, `zombie` | processes in state `R`, `D` (uninterruptible sleep, usually waiting for storage) and `Z` |
| `threads` | the processes' threads added up (`stat` field 20) |
| `top` | the configured rows per ranking |
| `processes` | the rows, by `cpu_percent` (highest first), then `rss_bytes`, then `pid` |
| `power_estimate` | only with `[processes] power_estimate = yes`: the experimental estimate above |

Each row:

| Field | Meaning |
| --- | --- |
| `pid` | process id |
| `name` | `comm`, the kernel's name of the process (at most 15 bytes for most processes; longer for kernel threads), bytes that are not UTF-8 replaced by U+FFFD |
| `kernel` | true for a kernel thread (`PF_KTHREAD`); they are listed, since a busy one is a real answer |
| `state` | the one-letter state of `stat` (`R`, `S`, `D`, `Z`, `T`, `t`, `I`, ...) |
| `cpu_percent` | user + system CPU since the previous observation, in **% of one core** (a process using two cores is near 200). For a process the previous observation did not list: since it started. `null` in the first observation after a start, or after `/proc` could not be listed. With 100 Hz ticks and 5 s, the resolution is 0.2 % |
| `rss_bytes` | resident memory: `VmRSS` of `/proc/<pid>/status`, as `ps` shows it; `stat`'s count where `status` has none. Shared pages count in every process that maps them; PSS needs privileges platmon does not have |
| `threads` | the process's threads |
| `unit` | the last part of its cgroup v2 path (`ssh.service`, `session-3.scope`); `null` at the root, in a container's own root, or on cgroup v1 alone |

Selection: the rows ranked by CPU use `cpu_percent`; the rows ranked by memory use `stat`'s resident count,
which recent kernels keep approximately (by up to a few MiB per process); a row's `rss_bytes` is the exact
`VmRSS`. A process that starts and exits between two observations is never listed: the host's CPU in
`/api/stats` counts it.

## Diagnostics

The group's `collector` follows the C1 rules ([api.md](api.md#optional-metrics)):

- A process that exits between the listing and its read is skipped silently: that is not a problem.
- `partial` / `permission_denied` on `/proc` when it is mounted with `hidepid` (or systemd's
  `ProtectProc=invisible`): only the processes this user may see are listed. A process whose `stat`
  cannot be read for another reason is a `partial` issue (`<pid>/stat`), and one that is not in the
  `stat` shape is `invalid_data`.
- `error` when `/proc` cannot be listed; the next observation starts the CPU numbers again (`null`).

## Configuration

```ini
[processes]
enabled = no        ; yes to observe
interval = 5        ; seconds between observations, 2 to 3600
top = 10            ; rows per ranking, 1 to 50
```

Cost, one observation on a Jetson Orin Nano with about 300 processes: about 8.4 ms of CPU, so about
0.17 % of one core at 5 s; it grows with the number of processes
([measurements](../development/processes-design.md)).

## Where it is shown

Where the group is enabled: the **Resources** view of the web page (every listed process) and of the `platmon`
command, and `/text` and `platmon --once` (both the first 12), with the estimated watts where
`power_estimate` is on. The JSON API has it at `/api/observations` and in replay
(`/api/observation-samples?group=processes`). Not in `/api/history`: process ids come and
go, and the history's series slots are already full on some hosts.

platmon-hub 1.2.0 and 1.3.0 show the group in a node's detail while it is current (counts and a table of the listed
processes) and store none of it: no history, no raw capture. platmon-hub 1.1.1 accepts it and ignores it.

## Containers

The Compose files do not share the host's PID namespace, so in the container the group lists the
container's own processes and says `scope: container`. Sharing it (`pid: host`) lists the host's
processes; it also lets the container see every host process's name, which is why it is not in the
shipped Compose files.

## Windows

Not available: the group is not started on Windows, even when enabled.

## Not included

Command lines (arguments can hold passwords and tokens, and the API has no authentication), environment,
owners, per-process I/O and PSS (not readable as the service's unprivileged user), open files, sockets,
process trees, sorting or filtering by request, and acting on a process.
