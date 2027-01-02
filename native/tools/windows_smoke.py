"""The Windows build's smoke test (CI, native-windows).

  windows_smoke.py BINARY   (platmon-server.exe; the platmon command, platmon.exe, and the tray beside it)

- build-info: the system allocator's mark; the imports: no Visual C++ runtime DLL (the C runtime linked
  statically, so the zip needs no Redistributable);
- collect: one recorded collection (src/collect/windows), with the required data, CPU usage, the elapsed
  clock reported as "boottime", the network and disk counters with rates, each CPU clock, GPU and NPU value
  and temperature with its sensor record (a runner can have none: its group is then unavailable, never error;
  with only the Basic Render Driver gpu is null, not_detected; without a compute-only adapter npu is), and
  the other optional groups
  unsupported_platform;
- script and loop exit 2 with the usage: they are Linux's (fake trees, rusage);
- config-check without a file: the defaults, no error;
- runtime-script: answers /api/status as starting, with the given instance id;
- serve on a free local port: /api/status ready with the clock {"source": "boottime"}, /api/stats 200 with a
  snapshot, and /api/observations with the probe connecting to the server itself, the storage group
  listing the system volume, the Wi-Fi group (unavailable without a WLAN service) and the battery group
  with the AC line, then stopped by its own handle; meanwhile the platmon command (platmon.exe, also without
  a Visual C++ runtime DLL) prints its version and --once reads that server, and the tray (platmon-tray.exe,
  likewise) its version;
- service: outside the service control manager it exits 2; as a service (sc.exe create, start) it serves
  /api/status ready; with the guide's recovery actions (sc.exe failure) a crash (the process killed)
  restarts it, ready as a new instance; sc.exe stop leaves it stopped with exit code 0 and the port free;
  a configuration it refuses stops it with the service's own exit code 2 and the reason in the Application
  event log (source platmon, event 1). Needs an administrator (the CI runner is one).
- the zip's scripts, in a temporary folder laid out as the zip (package_windows.py's members), on the zip's
  port 9797: start.cmd serves; install-service.cmd installs the service "platmon" in %ProgramFiles%\\platmon,
  which serves, then upgrades it keeping an edited platmon.ini; platmon set hub and unset hub (and set and unset token) change that file and the
  firewall rule platmon-hub and restart the service; uninstall-service.cmd removes the service and
  its files but platmon.ini. Skipped where port 9797, a "platmon" service or that folder is already there.
- the installer (package_msi.py), built for VERSION and for the next patch release: msiexec installs the service
  (automatic, the guide's command line and recovery actions, the failure-actions flag), the event log source,
  the folder on the system PATH and the tray's HKLM Run value, and it serves; the next release upgrades it keeping
  an edited platmon.ini; the older package is refused (1603); removal leaves platmon.ini only. The tray:
  a silent installation starts none, a silent upgrade starts the running one again, a removal closes it, an
  installation with a UI starts it, and a second start replaces the first; its menu makes a
  click open the command in a terminal and back, and ends it and stops the service. Skipped as the scripts are.
The INI files serve and the service read (platmon-smoke.ini, platmon-service.ini, in the current directory)
and the zip's folders are removed after each part, whatever its result."""
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import urllib.request

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))
from scripts.packaging.package import version  # noqa: E402
from scripts.packaging.package_windows import CRT_DLL, command_beside, imported_dlls, members, tray_beside  # noqa: E402
from scripts.packaging.package_msi import build_msi, tables  # noqa: E402

TIMEOUT = 30
INSTANCE = "00000000-0000-4000-8000-000000000000"
OPTIONAL = ("power", "fans", "power_mode", "board_info")


def run(binary, args, stdin=""):
    # the binary writes UTF-8 (a localized interface or drive name); a locale codepage such as cp949 fails on it
    return subprocess.run([binary, *args], input=stdin, capture_output=True, encoding="utf-8", timeout=TIMEOUT)


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def get(port, path):
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{port}{path}", timeout=5) as r:
            return r.status, json.loads(r.read())
    except urllib.error.HTTPError as e:
        return e.code, None
    except OSError:
        return None, None


def main(binary):
    failures = []

    def check(name, ok, detail):
        print(("ok    " if ok else "FAIL  ") + name)
        if not ok:
            failures.append(name)
            print("      " + detail[:800].replace("\n", "\n      "))  # a collection's output is long

    r = run(binary, ["build-info"])
    check("build-info", r.returncode == 0 and r.stdout.strip() == "platmon-server-allocator=system;", repr(r))
    dlls = imported_dlls(Path(binary).read_bytes()) or []
    check("static C runtime", dlls and not any(CRT_DLL.match(d) for d in dlls), json.dumps(dlls))

    r = run(binary, ["collect"])
    out = json.loads(r.stdout) if r.returncode == 0 else {}
    stats = out.get("stats", {})
    memory, disk = stats.get("memory", {}), stats.get("disk", {})
    check("collect", out.get("clock") == "boottime" and stats.get("platform") == "Windows"
          and memory.get("total", 0) > 0 and 0 <= memory.get("used", -1) <= memory["total"]
          and disk.get("total", 0) > 0 and stats.get("uptime", 0) > 0
          and all(isinstance(c.get("usage"), float) for c in stats.get("cpu", []))
          and len(stats.get("cpu", [])) + len(stats.get("cpu_sampling", {}).get("unavailable", [])) > 0
          and list(out.get("required", {})) == ["cpu", "memory", "disk", "uptime"]
          and all(out["required"].values()), repr(r))
    collectors = stats.get("collectors", {})
    check("collect: optional groups", all(collectors.get(g, {}).get("reason") == "unsupported_platform" for g in OPTIONAL),
          json.dumps(collectors))
    sensors = out.get("sensors", {})
    cpus = stats.get("cpu", [])
    check("collect: cpu_frequency", collectors.get("cpu_frequency", {}).get("state") in ("ok", "unavailable")
          and all((isinstance(c.get("freq"), int) and c["freq"] > 0 and sensors.get(f"/cpu/{i}/freq", {}).get("span"))
                  or (c.get("freq") is None and f"/cpu/{i}/freq" in sensors) for i, c in enumerate(cpus)),
          json.dumps([c.get("freq") for c in cpus]) + " " + json.dumps(collectors.get("cpu_frequency")))
    for group in ("gpu", "npu"):
        unit = stats.get(group)
        check("collect: " + group, (unit is None and collectors.get(group, {}).get("reason") == "not_detected")
              or (unit.get("provider") == "pdh_gpu_engine" and collectors.get(group, {}).get("state") in ("ok", "unavailable")
                  and all((isinstance(unit.get(k), (int, float)) and unit[k] >= 0 and sensors.get(f"/{group}/{k}", {}).get("span"))
                          or (unit.get(k) is None and f"/{group}/{k}" in sensors) for k in ("usage", "freq", "max_freq"))),
              json.dumps(unit) + " " + json.dumps(collectors.get(group)))
    temps = stats.get("temperature", {})
    check("collect: temperature", collectors.get("temperature", {}).get("state") in ("ok", "unavailable")
          and all(isinstance(t, float) and sensors.get("/temperature/" + k.replace("~", "~0").replace("/", "~1"), {}).get("span")
                  for k, t in temps.items()), json.dumps(temps) + " " + json.dumps(collectors.get("temperature")))
    network = stats.get("network", {})
    interfaces = network.get("interfaces", [])
    check("collect: network", network.get("provider") == "if_table2" and network.get("scope") == {"kind": "host", "id": None}
          and interfaces and all(i.get("reason") in (None, "warmup", "counter_regressed") for i in interfaces)
          and any(i.get("rates") for i in interfaces) and collectors.get("network", {}).get("state") in ("ok", "partial")
          and out.get("passive", {}).get("network"), json.dumps(network))
    disk_io = stats.get("disk_io", {})
    disks = disk_io.get("disks", [])
    check("collect: disk_io", disk_io.get("provider") == "ioctl_disk_performance"
          and disk_io.get("scope") == {"kind": "host_block_devices"} and disks
          and all(d.get("major") is None and d.get("read", {}).get("merges", 0) is None
                  and d.get("reason") in (None, "warmup", "counter_regressed") for d in disks)
          and any(isinstance((d.get("rates") or {}).get("io_time_ratio"), float) for d in disks)
          and collectors.get("disk_io", {}).get("state") in ("ok", "partial")
          and out.get("passive", {}).get("disk_io"), json.dumps(disk_io) + " " + json.dumps(collectors.get("disk_io")))
    print("      " + json.dumps({k: stats.get(k) for k in ("model", "system", "uptime", "memory", "disk", "cpu_sampling")}))
    print("      " + json.dumps({"freq": [c.get("freq") for c in cpus], "gpu": stats.get("gpu"), "npu": stats.get("npu"), "temperature": temps,
                                 "collectors": {g: collectors.get(g) for g in ("cpu_frequency", "gpu", "npu", "temperature")}},
                                ensure_ascii=False))
    print("      " + json.dumps([(i["name"], i["reason"], i["rates"]) for i in interfaces], ensure_ascii=False))
    print("      " + json.dumps([(d["name"], d["in_flight"], d["reason"], d["rates"]) for d in disks]))
    for command in ("script", "loop"):
        r = run(binary, [command])
        check(command + " exits", r.returncode == 2 and not r.stdout and "usage:" in r.stderr, repr(r))

    r = run(binary, ["config-check"])
    config = json.loads(r.stdout) if r.returncode == 0 else {}
    check("config-check", "error" not in config and config.get("http", {}).get("port") == 9797, repr(r))
    ops = [{"op": "setup", "interval": 1.0, "instance_id": INSTANCE, "clock": "monotonic", "slow": [],
            "levels": {}, "history": None, "replay": None},
           {"op": "http", "now": 10**12, "request": "GET /api/status HTTP/1.0\r\n\r\n"}]
    r = run(binary, ["runtime-script"], "".join(json.dumps(op) + "\n" for op in ops))
    lines = r.stdout.splitlines()
    response = json.loads(lines[1]).get("response", "") if r.returncode == 0 and len(lines) == 2 else ""
    head, _, body = response.partition("\r\n\r\n")
    status = json.loads(body) if head.startswith("HTTP/1.0 ") else {}
    check("runtime-script /api/status", status.get("instance_id") == INSTANCE and status.get("state") == "starting",
          repr(r))

    port = free_port()
    with open("platmon-smoke.ini", "w") as f:  # the probe connects to the server itself
        f.write(f"[http]\nbind = 127.0.0.1\nport = {port}\n[probe]\ninterval = 1\ntimeout = 0.5\n"
                f"targets = 127.0.0.1:{port}\n")
    server = subprocess.Popen([binary, "serve", "platmon-smoke.ini"], stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                              encoding="utf-8")
    try:
        deadline, status, stats = time.monotonic() + TIMEOUT, None, None
        while time.monotonic() < deadline and server.poll() is None:
            code, status = get(port, "/api/status")
            if code == 200 and status.get("ready"):
                break
            time.sleep(0.5)
        check("serve /api/status", bool(status) and status.get("ready") is True
              and status.get("clock") == {"source": "boottime", "suspend_aware": True},
              json.dumps(status))
        code, stats = get(port, "/api/stats")
        check("serve /api/stats", code == 200 and stats.get("platform") == "Windows"
              and stats.get("sample", {}).get("data_age_basis") == "oldest_current_read_start", f"{code} {json.dumps(stats)}")
        deadline, probe = time.monotonic() + TIMEOUT, {}
        while time.monotonic() < deadline:
            code, observations = get(port, "/api/observations")
            groups = (observations or {}).get("groups", {})
            probe, storage, battery = groups.get("probe", {}), groups.get("storage", {}), groups.get("battery", {})
            wifi = groups.get("wifi", {})
            if all(g.get("state") not in (None, "starting") for g in (probe, storage, battery, wifi)):
                break
            time.sleep(0.5)
        targets = (probe.get("data") or {}).get("targets", [])
        check("serve /api/observations probe", sorted((observations or {}).get("groups", {})) == ["battery", "probe", "storage", "wifi"]
              and probe.get("state") == "ok" and len(targets) == 1 and isinstance(targets[0].get("connect_ms"), float)
              and targets[0].get("reason") is None, json.dumps(probe))
        system = os.environ.get("SystemDrive", "C:") + "\\"
        filesystems = (storage.get("data") or {}).get("filesystems", [])
        check("serve /api/observations storage", storage.get("state") in ("ok", "partial")
              and any(p.get("path") == system and fs.get("device", "").startswith("Volume{") and fs.get("total_bytes")
                      for fs in filesystems for p in fs.get("mount_points", [])), json.dumps(storage))
        power = battery.get("data") or {}
        check("serve /api/observations battery", battery.get("state") in ("ok", "unavailable")
              and power.get("provider") == "ioctl_battery" and len(power.get("external", [])) == 1
              and all(b.get("present") is False or isinstance(b.get("percent"), (int, type(None))) for b in power.get("batteries", [])),
              json.dumps(battery))
        wireless = wifi.get("data") or {}
        check("serve /api/observations wifi", wifi.get("state") in ("ok", "unavailable") and wireless.get("provider") == "wlanapi"
              and all((i.get("connected") is True) or i.get("signal_dbm") is None for i in wireless.get("interfaces", [])),
              json.dumps(wifi))
        command = str(command_beside(binary))
        dlls = imported_dlls(Path(command).read_bytes()) or []
        check("platmon.exe: static C runtime", dlls and not any(CRT_DLL.match(d) for d in dlls), json.dumps(dlls))
        r = run(command, ["--version"])
        check("platmon.exe --version", r.returncode == 0 and r.stdout.strip() == "platmon " + version(ROOT), repr(r))
        # piped, it writes the ANSI code page, not UTF-8
        r = subprocess.run([command, f"127.0.0.1:{port}", "--once"], capture_output=True, encoding="utf-8",
                           errors="replace", timeout=TIMEOUT)
        check("platmon.exe --once", r.returncode == 0 and "CPU" in r.stdout, repr(r))
        # the tray, a GUI program: piped, it writes to the pipes it was given
        tray = str(tray_beside(binary))
        dlls = imported_dlls(Path(tray).read_bytes()) or []
        check("platmon-tray.exe: static C runtime", dlls and not any(CRT_DLL.match(d) for d in dlls), json.dumps(dlls))
        r = run(tray, ["--version"])
        check("platmon-tray.exe --version", r.returncode == 0 and r.stdout.strip() == "platmon-tray " + version(ROOT), repr(r))
    finally:
        server.kill()
        output = server.communicate(timeout=TIMEOUT)[0]
        os.remove("platmon-smoke.ini")
    print("      " + output.strip().replace("\n", "\n      "))

    r = run(binary, ["service"])
    check("service outside the service control manager", r.returncode == 2 and "service control manager" in r.stderr,
          repr(r))
    port, name = free_port(), "platmon-smoke"
    ini = os.path.abspath("platmon-service.ini")
    with open(ini, "w") as f:
        f.write(f"[http]\nbind = 127.0.0.1\nport = {port}\n")

    def sc(*args):
        return subprocess.run(["sc.exe", *args], capture_output=True, text=True, timeout=TIMEOUT)

    def ready(other=None):
        """/api/status once it is ready (from another instance than other, when given), else the last one."""
        deadline, status = time.monotonic() + TIMEOUT, None
        while time.monotonic() < deadline:
            code, status = get(port, "/api/status")
            if code == 200 and status.get("ready") and status.get("instance_id") != other:
                break
            time.sleep(0.5)
        return status or {}

    def stopped_query():
        deadline, query = time.monotonic() + TIMEOUT, ""
        while time.monotonic() < deadline:
            query = sc("query", name).stdout
            if "STOPPED" in query:
                break
            time.sleep(0.5)
        return query

    created = sc("create", name, "binPath=", f'"{os.path.abspath(binary)}" service "{ini}"')
    try:
        started = sc("start", name)
        status = ready()
        check("service start", created.returncode == 0 and started.returncode == 0 and status.get("ready") is True,
              created.stdout + started.stdout + json.dumps(status))
        # the recovery actions the guide sets up: a crash (here the process killed) restarts it after 5 s
        failure = sc("failure", name, "reset=", "86400", "actions=", "restart/5000/restart/5000/restart/60000")
        pid = re.search(r"PID\s*:\s*(\d+)", sc("queryex", name).stdout)
        killed = subprocess.run(["taskkill", "/F", "/PID", pid.group(1) if pid else "0"], capture_output=True,
                                text=True, timeout=TIMEOUT)
        again = ready(other=status.get("instance_id"))
        check("service restarts after a crash", failure.returncode == 0 and killed.returncode == 0
              and again.get("ready") is True and again.get("instance_id") != status.get("instance_id"),
              failure.stdout + killed.stdout + killed.stderr + json.dumps(again))
        stopped = sc("stop", name)
        query = stopped_query()
        check("service stop", stopped.returncode == 0 and "STOPPED" in query
              and re.search(r"WIN32_EXIT_CODE\s*:\s*0\s", query) is not None and get(port, "/api/status") == (None, None),
              stopped.stdout + query)
        # a configuration it refuses: stopped with its own exit code 2 (not a crash, so no restart without
        # sc.exe failureflag) and the reason in the Application event log
        with open(ini, "w") as f:
            f.write("[http]\nport = 99999\n")
        sc("start", name)
        query = stopped_query()
        # XML: the text is the event's data; without a registered message file /f:text shows no description
        events = subprocess.run(["wevtutil", "qe", "Application", "/c:1", "/rd:true", "/f:xml",
                                 "/q:*[System[Provider[@Name='platmon'] and EventID=1 and "
                                 "TimeCreated[timediff(@SystemTime) <= 120000]]]"],
                                capture_output=True, text=True, timeout=TIMEOUT)
        check("service refuses its configuration", "STOPPED" in query
              and re.search(r"WIN32_EXIT_CODE\s*:\s*1066\s", query) is not None
              and re.search(r"SERVICE_EXIT_CODE\s*:\s*2\s", query) is not None
              and "port = 99999 is out of range" in events.stdout, query + events.stdout + events.stderr)
    finally:
        sc("stop", name)
        sc("delete", name)
        os.remove(ini)
    zip_scripts(binary, check, sc)
    msi_installer(binary, check, sc)
    if failures:
        sys.exit(f"{len(failures)} failed: {', '.join(failures)}")
    print("all passed")


def ready(port):
    deadline, status = time.monotonic() + TIMEOUT, None
    while time.monotonic() < deadline:
        code, status = get(port, "/api/status")
        if code == 200 and status.get("ready"):
            break
        time.sleep(0.5)
    return status


def zip_scripts(binary, check, sc):
    """start.cmd, install-service.cmd (install, then upgrade) and uninstall-service.cmd, as a user of the zip runs them."""
    port, dest = 9797, Path(os.environ["ProgramFiles"]) / "platmon"
    if get(port, "/api/status") != (None, None) or sc("query", "platmon").returncode == 0 or dest.exists():
        print(f"skip  the zip's scripts: port {port}, a platmon service or {dest} is already there")
        return
    folder = Path(tempfile.mkdtemp(prefix="platmon-zip-"))
    for name, body in members(ROOT, Path(binary).read_bytes(), command_beside(binary).read_bytes(),
                              tray_beside(binary).read_bytes(), version(ROOT)):
        (folder / name).parent.mkdir(parents=True, exist_ok=True)
        (folder / name).write_bytes(body)

    def script(name):  # stdin from NUL: each pause returns at once
        return subprocess.run(["cmd", "/d", "/c", str(folder / name)], stdin=subprocess.DEVNULL, capture_output=True,
                              encoding="utf-8", errors="replace", timeout=4 * TIMEOUT)

    log = folder / "start.log"  # a file, not a pipe: the browser start.cmd opens may hold a pipe open
    try:
        with open(log, "w") as out:
            starter = subprocess.Popen(["cmd", "/d", "/c", str(folder / "start.cmd")], stdin=subprocess.DEVNULL,
                                       stdout=out, stderr=subprocess.STDOUT)
        try:
            status = ready(port)
        finally:
            subprocess.run(["taskkill", "/T", "/F", "/PID", str(starter.pid)], capture_output=True, timeout=TIMEOUT)
            starter.wait(timeout=TIMEOUT)
        printed = log.read_text(encoding="utf-8", errors="replace")
        check("start.cmd", bool(status) and status.get("ready") is True and f"http://127.0.0.1:{port}/" in printed,
              printed + json.dumps(status))
        deadline = time.monotonic() + TIMEOUT
        while get(port, "/api/status") != (None, None) and time.monotonic() < deadline:
            time.sleep(0.5)

        r = script("install-service.cmd")
        config = sc("qc", "platmon").stdout
        status = ready(port)
        check("install-service.cmd", r.returncode == 0 and "AUTO_START" in config
              and f'"{dest}\\platmon-server.exe" service "{dest}\\platmon.ini" --web "{dest}\\web"' in config
              and bool(status) and status.get("ready") is True
              and all((dest / n).is_file() for n in ("platmon-server.exe", "platmon.exe", "platmon.ini",
                                                       "web/index.html", "uninstall-service.cmd")),
              r.stdout + config + json.dumps(status))
        with open(dest / "platmon.ini", "a") as f:
            f.write("; edited\n")
        r = script("install-service.cmd")
        status = ready(port)
        check("install-service.cmd again (upgrade)", r.returncode == 0 and "Keeping" in r.stdout
              and (dest / "platmon.ini").read_text().endswith("; edited\n") and bool(status) and status.get("ready") is True,
              r.stdout + json.dumps(status))
        def command(*args):
            return subprocess.run([str(dest / "platmon.exe"), *args], capture_output=True, encoding="utf-8", errors="replace",
                                  timeout=4 * TIMEOUT)

        def rule():  # not in the runner's language only: the rule's addresses, or nothing without one
            return subprocess.run(["netsh", "advfirewall", "firewall", "show", "rule", "name=platmon-hub"], capture_output=True,
                                  encoding="utf-8", errors="replace", timeout=TIMEOUT).stdout

        r = command("set", "hub", "192.0.2.10", "192.0.2.11")
        listed = command("get", "hub").stdout.split()
        text = (dest / "platmon.ini").read_text()
        check("platmon set hub", r.returncode == 0 and "is restarted and answers" in r.stdout and listed == ["192.0.2.10", "192.0.2.11"]
              and "bind = 0.0.0.0\n" in text and text.endswith("; edited\n") and "192.0.2.11" in rule() and "9797" in rule(),
              r.stdout + r.stderr + rule())
        r = command("unset", "hub")
        check("platmon unset hub", r.returncode == 0 and "bind = 127.0.0.1\n" in (dest / "platmon.ini").read_text()
              and "192.0.2.1" not in rule() and bool(ready(port)), r.stdout + r.stderr + rule())
        r = command("set", "token")
        text = (dest / "platmon.ini").read_text()
        made = re.search(r"^  ([0-9a-f]{32})$", r.stdout, re.M)
        check("platmon set token", r.returncode == 0 and "is restarted and answers" in r.stdout and bool(made)
              and f"token_sha256 = {hashlib.sha256(made.group(1).encode()).hexdigest()}\n" in text and made.group(1) not in text
              and bool(ready(port)), r.stderr + text)  # not the output: it has the token
        r = command("unset", "token")
        check("platmon unset token", r.returncode == 0 and "\ntoken_sha256 =" not in (dest / "platmon.ini").read_text()
              and bool(ready(port)), r.stdout + r.stderr)
        r = command("set", "hub", "192.0.2.10", "--token")  # both at once; its rule goes with the service
        text = (dest / "platmon.ini").read_text()
        made = re.search(r"^  http://platmon:([0-9a-f]{32})@[0-9.]+:9797/", r.stdout, re.M)
        check("platmon set hub --token", r.returncode == 0 and "is restarted and answers" in r.stdout and bool(made)
              and hashlib.sha256(made.group(1).encode()).hexdigest() in text and "hubs = 192.0.2.10" in text, r.stderr)
        r = script("uninstall-service.cmd")
        check("uninstall-service.cmd: the firewall rule", "192.0.2.10" not in rule(), rule())
        check("uninstall-service.cmd", r.returncode == 0 and sc("query", "platmon").returncode != 0
              and get(port, "/api/status") == (None, None) and (dest / "platmon.ini").is_file()
              and sorted(p.name for p in dest.iterdir()) == ["platmon.ini"], r.stdout + sc("query", "platmon").stdout)
    finally:
        sc("stop", "platmon")
        sc("delete", "platmon")
        shutil.rmtree(dest, ignore_errors=True)
        shutil.rmtree(folder, ignore_errors=True)


def window_texts(pid, press=None):
    """The texts of a process's visible windows and their controls: what a message box says; presses the button
    with the text press."""
    import ctypes
    from ctypes import wintypes
    user, out = ctypes.WinDLL("user32"), []
    proc = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)

    def text(hwnd, _):
        buf = ctypes.create_unicode_buffer(500)
        user.GetWindowTextW(wintypes.HWND(hwnd), buf, 500)
        out.append(buf.value)
        if press and buf.value == press:
            user.PostMessageW(wintypes.HWND(hwnd), 0x00F5, 0, 0)  # BM_CLICK
        return True

    def top(hwnd, _):
        owner = wintypes.DWORD()
        user.GetWindowThreadProcessId(wintypes.HWND(hwnd), ctypes.byref(owner))
        if owner.value == pid and user.IsWindowVisible(wintypes.HWND(hwnd)):
            text(hwnd, 0)
            user.EnumChildWindows(wintypes.HWND(hwnd), child, 0)
        return True

    child = proc(text)
    user.EnumWindows(proc(top), 0)
    return out


def tray_window():
    """user32 and the window of the default host's tray (None: there is none)."""
    import ctypes
    from ctypes import wintypes
    user = ctypes.WinDLL("user32")
    user.FindWindowW.restype = wintypes.HWND
    user.FindWindowW.argtypes = [wintypes.LPCWSTR, wintypes.LPCWSTR]
    user.SendMessageW.restype = ctypes.c_void_p
    for f in (user.SendMessageW, user.PostMessageW):
        f.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
    user.IsWindowVisible.argtypes = [wintypes.HWND]
    user.GetMenuItemCount.argtypes = [wintypes.HMENU]
    user.GetMenuStringW.argtypes = [wintypes.HMENU, wintypes.UINT, wintypes.LPWSTR, ctypes.c_int, wintypes.UINT]
    user.GetMenuState.argtypes = [wintypes.HMENU, wintypes.UINT, wintypes.UINT]
    user.GetSubMenu.restype = wintypes.HMENU
    user.GetSubMenu.argtypes = [wintypes.HMENU, ctypes.c_int]
    return user, user.FindWindowW("platmon-tray", "platmon-tray localhost:9797")


def tray_event(event):
    """What the notification area tells the tray: NIN_SELECT (a click) or WM_CONTEXTMENU (a right click)."""
    user, tray = tray_window()
    user.PostMessageW(tray, 0x8001, 0, event)  # its CALLBACK


def tray_menu(*choose):
    """Opens the tray's menu as a right click on its icon does and chooses an item, or a submenu's, with the keyboard;
    the menu's items ("" a separator, a submenu's after its own, the checked one with a *), or what went wrong."""
    import ctypes
    user, tray = tray_window()
    if not tray:
        return "no tray window"
    WM_KEYDOWN, WM_CONTEXTMENU, MN_GETHMENU, MF_BYPOSITION, MF_CHECKED = 0x100, 0x7B, 0x1E1, 0x400, 8
    VK_RETURN, VK_RIGHT, VK_DOWN = 0x0D, 0x27, 0x28
    tray_event(WM_CONTEXTMENU)
    deadline = time.monotonic() + TIMEOUT
    menu = None
    while not menu:
        if time.monotonic() > deadline:
            return "no menu"
        time.sleep(0.2)
        popup = user.FindWindowW("#32768", None)  # a menu's window class
        menu = popup and user.IsWindowVisible(popup) and user.SendMessageW(popup, MN_GETHMENU, 0, 0)

    def read(menu):
        out = []
        for i in range(user.GetMenuItemCount(menu)):
            text = ctypes.create_unicode_buffer(100)
            user.GetMenuStringW(menu, i, text, 100, MF_BYPOSITION)
            out.append((text.value, i))
        return out

    items, level, first = [], menu, True
    for text, i in read(menu):
        items.append(text)
        sub = user.GetSubMenu(menu, i)
        for t, k in read(sub) if sub else []:
            items.append(t + ("*" if user.GetMenuState(sub, k, MF_BYPOSITION) & MF_CHECKED else ""))
    for name in choose:
        found = read(level)
        at = [t for t, _ in found].index(name)
        if not first:
            user.PostMessageW(tray, WM_KEYDOWN, VK_RIGHT, 0)  # opens the submenu with its first item selected
        # the arrow keys pass over separators
        for _ in range(len([t for t, _ in found[:at + 1] if t]) - (0 if first else 1)):
            user.PostMessageW(tray, WM_KEYDOWN, VK_DOWN, 0)
        level, first = user.GetSubMenu(level, at), False
    user.PostMessageW(tray, WM_KEYDOWN, VK_RETURN, 0)
    return items


def msi_installer(binary, check, sc):
    """The installer (package_msi.py) for this binary, as VERSION and as the next patch release: install, the
    service with its recovery actions, the event log source and the PATH entry; an upgrade keeping an edited
    platmon.ini; the older package refused; removal leaving platmon.ini only; when the tray starts and stops."""
    port, dest = 9797, Path(os.environ["ProgramFiles"]) / "platmon"
    if get(port, "/api/status") != (None, None) or sc("query", "platmon").returncode == 0 or dest.exists():
        print(f"skip  the installer: port {port}, a platmon service or {dest} is already there")
        return
    import winreg
    release = version(ROOT)
    major, minor, patch = release.split(".")
    newer = f"{major}.{minor}.{int(patch) + 1}"
    server, command, tray = Path(binary).read_bytes(), command_beside(binary).read_bytes(), tray_beside(binary).read_bytes()
    folder = Path(tempfile.mkdtemp(prefix="platmon-msi-"))
    packages = {r: folder / f"platmon-{r}.msi" for r in (release, newer)}
    codes = {r: dict(tables(members(ROOT, server, command, tray, r), r)["Property"])["ProductCode"] for r in packages}
    key = r"SYSTEM\CurrentControlSet\Services\EventLog\Application\platmon"

    asked = []  # the questions about running applications

    def msiexec(*args, ui=("/qn",)):
        log = folder / f"msiexec-{time.monotonic_ns()}.log"
        with subprocess.Popen(["msiexec.exe", *args, *ui, "/norestart", "/l*v", str(log)]) as p:
            deadline = time.monotonic() + 10 * TIMEOUT
            while time.monotonic() < deadline:
                try:
                    return p.wait(1)
                except subprocess.TimeoutExpired:
                    # with a UI: Windows Installer's own question about running applications, its default answer
                    if not ui and any("should be closed" in t for t in window_texts(p.pid)):
                        asked.append(window_texts(p.pid, press="OK"))
            print(f"msiexec {args} waits: {window_texts(p.pid)}\n" + "\n".join(
                log.read_text("utf-16", errors="replace").splitlines()[-40:]))
            p.kill()
            return None

    def event_source():
        try:
            with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, key) as k:
                return winreg.QueryValueEx(k, "EventMessageFile")
        except OSError:
            return None

    def tray_at_login():
        try:
            with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"Software\Microsoft\Windows\CurrentVersion\Run") as k:
                return winreg.QueryValueEx(k, "platmon-tray")
        except OSError:
            return None

    def processes(name):
        out = subprocess.run(["tasklist.exe", "/fi", f"imagename eq {name}", "/fo", "csv", "/nh"],
                             capture_output=True, text=True, errors="replace").stdout
        return {int(pid) for pid in re.findall(rf'^"{re.escape(name)}","(\d+)"', out, re.M)}

    def trays():
        return processes("platmon-tray.exe") - others

    others = set()
    others = trays()  # not this test's

    def one_tray(before=frozenset()):
        """The one tray's process id once there is exactly one and it is not of before; else what there is."""
        deadline = time.monotonic() + TIMEOUT
        while time.monotonic() < deadline:
            now = trays()
            if len(now) == 1 and not now & set(before):
                return now
            time.sleep(0.5)
        return trays()

    def on_path():
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment") as k:
            return str(dest).lower() in [p.rstrip("\\").lower() for p in winreg.QueryValueEx(k, "Path")[0].split(";")]

    try:
        for r, path in packages.items():
            build_msi(path, members(ROOT, server, command, tray, r), r, "0" * 64)
        code = msiexec("/i", str(packages[release]))
        config, failure = sc("qc", "platmon").stdout, sc("qfailure", "platmon").stdout
        status = ready(port)
        check("installer: install", code == 0 and "AUTO_START" in config
              and f'"{dest}\\platmon-server.exe" service "{dest}\\platmon.ini" --web "{dest}\\web"' in config
              and bool(status) and status.get("ready") is True
              and re.findall(r"Delay = (\d+)", failure) == ["5000", "5000", "60000"]
              and "TRUE" in sc("qfailureflag", "platmon").stdout
              and event_source() == (r"%SystemRoot%\Microsoft.NET\Framework64\v4.0.30319\EventLogMessages.dll", winreg.REG_EXPAND_SZ)
              and on_path() and (dest / "platmon.exe").is_file() and not (dest / "cli.py").exists()
              and (dest / "platmon-tray.exe").is_file() and tray_at_login() == (f'"{dest}\\platmon-tray.exe"', winreg.REG_SZ)
              and not (dest / "install-service.cmd").exists(), f"exit {code}\n" + config + failure + json.dumps(status))
        check("installer: a silent installation starts no tray", not trays(), str(trays()))
        subprocess.Popen([str(dest / "platmon-tray.exe")])
        first = one_tray()
        time.sleep(3)  # its window and its restart registration
        with open(dest / "platmon.ini", "a") as f:
            f.write("; edited\n")
        code = msiexec("/i", str(packages[newer]))
        status = ready(port)
        check("installer: upgrade", code == 0 and (dest / "platmon.ini").read_text().endswith("; edited\n")
              and bool(status) and status.get("ready") is True and sc("query", "platmon").returncode == 0,
              f"exit {code}\n" + json.dumps(status))
        second = one_tray(first)
        check("installer: a silent upgrade starts the running tray again", len(first) == len(second) == 1 and first != second,
              f"{first} {second}")
        code = msiexec("/i", str(packages[release]))
        check("installer: an older package refused", code == 1603 and (ready(port) or {}).get("ready") is True, f"exit {code}")
        code = msiexec("/x", str(packages[newer]))
        check("installer: removal", code == 0 and sc("query", "platmon").returncode != 0
              and get(port, "/api/status") == (None, None) and event_source() is None and not on_path() and tray_at_login() is None
              and sorted(p.name for p in dest.iterdir()) == ["platmon.ini"] and not trays(), f"exit {code} {trays()}")
        code = msiexec("/i", str(packages[release]), ui=())  # as a double-click: with a UI, which has no dialogs
        first = one_tray()
        check("installer: an installation with a UI starts the tray", code == 0 and len(first) == 1, f"exit {code} {first}")
        time.sleep(3)
        subprocess.Popen([str(dest / "platmon-tray.exe")])
        second = one_tray(first)
        check("a second tray replaces the first", len(second) == 1 and first != second, f"{first} {second}")
        time.sleep(3)
        before = processes("platmon.exe")
        menus = [tray_menu("Select interface", "Terminal")]
        time.sleep(1)
        tray_event(0x400)  # NIN_SELECT: a click
        deadline = time.monotonic() + TIMEOUT
        while not (opened := processes("platmon.exe") - before) and time.monotonic() < deadline:
            time.sleep(0.5)
        time.sleep(3)  # it stays: it reads the service
        check("tray: a click with Terminal selected runs the command", len(opened) == 1 and opened <= processes("platmon.exe"),
              f"{menus} {opened}")
        for pid in opened:
            parent = subprocess.run(["powershell", "-NoProfile", "-Command", f"(Get-CimInstance Win32_Process -Filter 'ProcessId={pid}')"
                                     ".ParentProcessId"], capture_output=True, text=True).stdout.strip()  # its terminal's cmd.exe
            subprocess.run(["taskkill.exe", "/f", "/t", "/pid", parent or str(pid)], capture_output=True)
        menus.append(tray_menu("Select interface", "Browser"))
        time.sleep(1)
        menus.append(tray_menu("Exit"))
        deadline = time.monotonic() + TIMEOUT
        while (trays() or "STOPPED" not in sc("query", "platmon").stdout) and time.monotonic() < deadline:
            time.sleep(0.5)
        state = sc("query", "platmon").stdout
        check("tray menu: Exit ends the tray and stops the service", not trays() and "STOPPED" in state, f"{trays()} {state}")
        rest = ["", "Check for updates", "", "Exit"]
        browser, terminal = (["Open platmon", "Select interface", *i, *rest] for i in (["Browser*", "Terminal"], ["Browser", "Terminal*"]))
        check("tray menu: the selected interface is checked, Browser by default", menus == [browser, terminal, browser], str(menus))
        sc("start", "platmon")
        ready(port)
        subprocess.Popen([str(dest / "platmon-tray.exe")])
        second = one_tray()
        time.sleep(3)
        code = msiexec("/i", str(packages[newer]), ui=())
        third = one_tray(second)
        time.sleep(3)  # Restart Manager and StartTray both start it: still one
        check("installer: an upgrade with a UI replaces the tray", code == 0 and len(third) == 1 and third != second
              and len(trays()) == 1, f"exit {code} {second} {third} {trays()} {asked}")
    finally:
        for pid in trays():
            subprocess.run(["taskkill.exe", "/f", "/pid", str(pid)], capture_output=True)
        for c in codes.values():
            msiexec("/x", c)
        sc("stop", "platmon")
        sc("delete", "platmon")
        shutil.rmtree(dest, ignore_errors=True)
        shutil.rmtree(folder, ignore_errors=True)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])
