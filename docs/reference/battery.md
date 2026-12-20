# Battery and external power

> **TL;DR**
> - The `battery` observation: batteries and external supplies from `/sys/class/power_supply`, every 60 s
>   by default; on by default.
> - Passive: never switches, charges, calibrates or reads a serial number; only the attributes the driver
>   exposes are read.
> - A slow group because one ACPI read can take ~100 ms; on Windows the battery class IOCTLs and the AC line.

A low-frequency group ([observations.md](observations.md)) named `battery`: the batteries and the external
supplies the kernel knows about, read from `/sys/class/power_supply` every `[battery] interval` seconds
(60 by default, 10 to 3600). **On by default** (`[battery] enabled = no` turns it off). Passive: platmon
never switches a supply, starts or stops charging, calibrates or resets a gauge, and never reads a serial
number.

The whole class is standard Linux, not one board's interface: the same attributes come from an ACPI
laptop, a phone or robot gauge on I²C, and a USB UPS. Which of them a driver exposes differs, so only the
attributes this observation found by listing are read; one a driver does not have is left out and is not
reported as a problem.

```json
"battery": {
  "data": {
    "provider": "sysfs_power_supply",
    "batteries": [
      {"name": "BAT1", "present": true, "percent": 89, "status": "Not charging",
       "capacity_level": "Normal", "technology": "Li-ion", "health": null,
       "charge_now_uah": 3026000, "charge_full_uah": 3400000, "charge_full_design_uah": 4023000,
       "energy_now_uwh": null, "energy_full_uwh": null, "energy_full_design_uwh": null,
       "current_ua": 0, "power_uw": null, "voltage_uv": 16436000, "cycle_count": 237, "temp_c": null,
       "power_changed_at": null}
    ],
    "external": [{"name": "ADP1", "type": "Mains", "online": true}]
  }
}
```

## Why it is a low-frequency group

On an ACPI host every attribute of a battery comes from one firmware call behind the driver's cache
(`/sys/module/battery/parameters/cache_time`, 1000 ms by default). Measured on an x86_64 laptop: one
reading of a whole battery takes **101 ms** elapsed, of which **0.6 ms** is CPU — the rest is waiting on
firmware. A read within the cache window costs 0.01 ms, one after it the full 101 ms.

The core interval is 1 s, which sits exactly on that cache, so a battery read in the core cycle would pay
the full 101 ms on every collection — six times the whole of the rest of a collection. Here it runs on its
own thread and cadence instead, where at 60 s it costs about 0.001 pp of one core and the core cycle is
untouched. See [performance/budget.md](../performance/budget.md).

The default is 60 s rather than the shortest allowed because battery state changes slowly and because
reading a battery costs the battery: each reading wakes the firmware of the device whose charge is being
reported.

## Fields

`batteries` holds every supply whose `type` stores charge (`Battery`, `UPS`), sorted by name:

- `name`: the directory name in the class (`BAT0`, `BAT1`, a driver's own name).
- `present`: whether a cell is in the bay. `false` means an empty bay, and then every field below is
  `null`: what the attributes still hold is not a reading of something that is not there.
- `percent`: `capacity`, 0 to 100. `null` where the driver does not report it; `capacity_level`
  (`Full`, `Normal`, `Low`, `Critical`, …) may still be there.
- `status`, `capacity_level`, `technology`, `health`: the driver's own words, as the kernel spells them.
  Translating them would invent states the driver never reported. At most 32 characters; anything longer
  is not one of these short enums and is reported as `invalid_data`.
- `charge_*_uah` (µAh) and `energy_*_uwh` (µWh): a gauge counts charge or energy, so a driver exposes one
  family and the other is `null`. They are never converted into each other: that needs a voltage, which
  is its own momentary reading, and the result would look like one measurement instead of two.
  `charge_full` / `energy_full` is what the gauge now calls full, `*_design` what the cell was built for;
  their ratio is the wear the viewers show as "% of design".
- `voltage_uv` (µV), `cycle_count`: non-negative; a negative value is reported as `invalid_data`, except a
  `cycle_count` of -1, which is `null` without an issue: ACPI's "unknown" count (0xFFFFFFFF) as the kernel
  shows it, for example on Hyper-V's virtual battery under WSL.
- `current_ua` (µA), `power_uw` (µW): **signed, and passed through**. Drivers differ: some report a
  negative current while discharging, others a positive one with a `Discharging` status. platmon does not
  reinterpret the sign, so a reader must use `status` to tell charging from discharging.
- `temp_c` (°C): the battery's own temperature sensor, `temp` in tenths of a degree, signed (a cell can be
  below 0 °C). Fuel-gauge drivers (an I²C gauge on a board or a phone) have it; ACPI laptop batteries do
  not, and there it is `null`. It stays with the battery it belongs to rather than in `/api/stats`'s
  `temperature` table: it is read on this group's cadence, never in the 1 s cycle.
- `power_changed_at`: the wall time (Unix seconds) of the reading in which the battery's power value
  (`power_uw`, else `current_ua`) differed from the reading before it; `null` until the service has seen
  a change, or without such a value. Many drivers refresh or smooth that value less often than it is
  read, so two equal readings may be one held value, or a real repeat: this says when the value last
  changed, not that a reading is fresh. Not in the server's history.

`external` holds every other supply (`Mains`, `USB` and its subtypes, `Wireless`) with `name`, `type` and
`online`. Those say whether power is coming in, not how much charge is stored, so nothing else is read
from them.

## Battery power

While a battery is `Discharging`, its draw is also a power reading in `/api/stats`, as `battery NAME`
in `power` ([api.md](api.md#power-scope)), so the energy totals and `platmon measure` include it:

- The watts are |`power_uw`|, else |`current_ua`| × `voltage_uv` (the drivers' signs differ), from this
  group's latest observation: the 1 s collection copies it and never reads the battery itself (an ACPI read
  is a firmware call). It is left out while the battery charges, is full or not charging (then it is not
  the system's draw), and when the observation is stale.
- `power_scope` `input`, or `null` where the device already has an input reading (a laptop's RAPL `psys`),
  so the two are not added up. Its `sensor_meta` entry has `read: null` (the read was this group's, not the
  collection's) and does not count in the snapshot's `data_age_ms`.
- Its energy total is `integrated` between this group's own reads (trapezoids at each observation), so it
  and its `covered_s` move together, once per `[battery] interval`. While the battery is not discharging (or the observation is stale),
  the reading and its total are both left out of `power` and `energy`; when it discharges again the total
  is back with the same `since`, its joules kept and one more `gaps`: the time in between is not counted.
  A restart starts it again.

**For a measurement**, lower the interval to its floor, 10 s:

```ini
[battery]
interval = 10
```

The cost is one battery reading every 10 s: on an ACPI laptop about 100 ms of waiting on firmware each
time (0.6 ms CPU, measured above), on its own thread, and a wake of the battery's controller. The core
cycle is untouched. Even at 10 s, a run shorter than a minute or so is too short for the battery's
reading; `power_changed_at` shows how often the driver actually refreshes the value.

## Where it is shown

The web page has a **Battery** card under **Power & battery**, beside the power rails and the fans; the
`platmon` live view carries the same readings in its **Power & battery** view (`6`), with a one-line
`BATT` summary on a wide Overview, and the plain screen (`--once`, a pipe, `/text`) prints a `BATT`
block. Rails and charge share a view because that is how consumption is read: the draw over a window
against the charge that window cost.

A narrow terminal gives up the charge bar and then wraps the readings onto their own lines; it does not
drop one. Neither viewer colours the charge, for the reason in Not included.

The view's Recent history panel draws both the power rails and this group: the charge, the gauge's own
count in µAh or µWh, and the draw where the driver reports one ([history.md](history.md)). That is what a
consumption reading is made of — the draw over a window against the charge that window cost — so the two
are graphed on the same view. The history is in memory only and keeps the last few minutes; a fleet
server is the store for longer than that.

## Diagnostics

The group's `collector` entry follows the usual rules ([api.md](api.md), Optional metrics):

- `ok`: at least one supply was read. An attribute the driver does not expose is not a problem, so a
  gauge that reports less than another's does not make the group `partial`.
- `unavailable` / `not_detected`: no `/sys/class/power_supply`, or it is empty — the usual case on a
  server or an SBC with no battery and no charger.
- `partial` or `error`: a supply is there but something could not be read (`permission_denied`) or is not
  a value (`invalid_data`, e.g. a `capacity` outside 0 to 100). A supply whose `type` cannot be read is
  left out, noted as `not_exposed`, because without the type there is no telling a battery from a charger.

A fleet server may treat any current group in `error` or `partial` as an optional-endpoint error for that
node, so the distinction above matters beyond platmon: absence is `unavailable`, not an error.

## Configuration

```ini
[battery]
enabled = yes
interval = 60
```

`interval` is 10 to 3600 seconds. The floor is 10 rather than 1 so no configuration can put the reading
near the driver's 1 s cache, where every read pays the full firmware call.

## Windows

The Windows build of the native server (from 1.8.0, supported after 1.9.0; native/README.md, Windows) reads each battery
device interface Windows lists (`GUID_DEVICE_BATTERY`) through the battery class's IOCTLs — what Windows's
own battery meter asks — with a read-only handle, and the AC line from `GetSystemPowerStatus`. Provider
`ioctl_battery`:

- `name` is `BAT0`, `BAT1`, … in Windows's order of the interfaces (the unique id Windows also offers is a
  serial number, which platmon never reads). `present` is `false` for an interface with no battery in it
  (no battery tag), and then every field is `null`, as on Linux.
- Windows counts energy in mWh: `energy_now_uwh`, `energy_full_uwh`, `energy_full_design_uwh` are those ×
  1000, and `charge_*` and `current_ua` are always `null`. A gauge that counts in its own relative units
  (`BATTERY_CAPACITY_RELATIVE`) gives no energy. `voltage_uv` is mV × 1000; `power_uw` is the rate in mW ×
  1000, signed as Windows signs it (negative while discharging). A value Windows reports as unknown is
  `null`, and so is a cycle count of 0 (no cycle counter).
- `percent` is remaining over full-charge capacity, rounded, as Windows computes its battery meter; there is
  no separate driver percentage.
- `status` uses the Linux words for Windows's flags: `Charging`, `Discharging`, or `Not charging` (on AC,
  neither); `capacity_level` is `Critical` while Windows flags the battery critical, otherwise `null`.
  `technology` is the chemistry Windows reports (`LION`, `PbAc`, …) as given; `health` is `null`.
- `temp_c` comes from the battery's `BatteryTemperature` query (tenths of a kelvin), with two decimals so
  the conversion stays exact. Most batteries do not answer that query; then, and for a reported 0, it is
  `null`, and that is not a problem.
- `external` is one entry, `{"name": "AC", "type": "Mains", "online": …}`, from the AC line status (`null`
  when Windows reports it unknown). A desktop without a battery has it too, with an empty `batteries`.

Checked 2026-10-25 on a laptop (Windows 11, one Li-ion battery, non-admin): every value equal to WMI's
`BatteryStatus`, `BatteryFullChargedCapacity` and `BatteryCycleCount` read at the same time.

## Not included

No charge or discharge control, no calibration, no battery threshold in `[thresholds]`: for a battery a
low reading is the bad one, the opposite of every other level platmon colours, so the viewers show the
charge without a warning colour. No battery history series. No `time_to_empty_now` or `time_to_full_now`
(Windows: `BatteryEstimatedTime`): those are the driver's extrapolation, not a reading, and a viewer can
work out the same from the charge and the draw. No serial number or identifying string.

Only the kernel's class is read. A host whose charge is reported by an external device rather than by
`/sys/class/power_supply` is not covered; what adding such a source would take, and why it would stay a
path platmon reads rather than one it is pushed to, is in
[development/remaining-work.md](../development/remaining-work.md).
