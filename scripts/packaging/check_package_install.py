#!/usr/bin/env python3
"""Check real dpkg lifecycle inside a disposable container, with read-only artifacts.

Uses a local Ubuntu image by default. Only the test container installs OS tools, and only when the
image lacks them (CI passes one from prepare_test_image.py); no host service, dpkg database, source
checkout or Docker socket is mounted in it.
"""
import argparse
import os
from pathlib import Path
import subprocess
import uuid

NOTICE = ("platmon serves http://127.0.0.1:9797 without authentication.\n"
          "Only this host can reach it. To let platmon-hub or a browser on another machine read it:\n"
          "  sudo /usr/lib/platmon/platmon-server set hub <that machine's IP address>\n"  # platmon-frontend is not there yet
          "https://github.com/platmon/platmon/blob/main/docs/guides/deployment.md#reading-a-device-from-another-machine")


def invoke(*args, success=True):
    result = subprocess.run(args, text=True, capture_output=True)
    if (result.returncode == 0) != success:
        raise RuntimeError("command failed expectation: " + " ".join(args) + "\n" + result.stdout + result.stderr)
    return result.stdout.strip()


PAGE = "/usr/share/platmon/frontends/web/index.html"


def frontend_beside(package):
    """platmon-frontend's .deb of the same version and architecture, beside package (package.py writes them together)."""
    path = package.parent / ("platmon-frontend_" + invoke("dpkg-deb", "-f", str(package), "Version") + "_"
                             + invoke("dpkg-deb", "-f", str(package), "Architecture") + ".deb")
    if not path.is_file():
        raise RuntimeError(f"no {path.name} beside {package.name}")
    return path


def inside(first, second):
    # This entry point is used only in the disposable, root-owned test container.
    if not Path("/.dockerenv").is_file() or os.environ.get("PLATMON_PACKAGE_TEST_CONTAINER") != "1":
        raise RuntimeError("inside mode requires the disposable package test container")
    if Path("/proc/1/comm").read_text().strip() == "systemd":
        raise RuntimeError("this lifecycle test must not run against a live systemd host")
    ini = Path("/etc/platmon/platmon.ini")
    unit = Path("/etc/systemd/system/platmon.service")
    first_version = invoke("dpkg-deb", "-f", str(first), "Version")
    second_version = invoke("dpkg-deb", "-f", str(second), "Version")
    invoke("dpkg", "--compare-versions", first_version, "lt", second_version)
    first_frontend, second_frontend = frontend_beside(first), frontend_beside(second)
    # The server installs and runs without platmon-frontend (only recommended), then the command and the web
    # page come with it.
    out = invoke("dpkg", "-i", str(first))
    assert NOTICE in out, out  # the first installation says where it listens, once
    assert invoke("dpkg-query", "-W", "-f=${Version}", "platmon") == first_version
    assert not Path("/usr/bin/platmon").exists() and not Path("/usr/share/platmon").exists()
    # the server's name up to 1.6.0 still runs it
    assert invoke("/usr/lib/platmon/platmon-native", "--version") == "platmon-server " + first_version.split("-")[0]
    invoke("dpkg", "-i", str(first_frontend))
    assert invoke("/usr/bin/platmon", "--version") == "platmon " + first_version.split("-")[0]
    assert invoke("/usr/bin/platmon-tray", "--version") == "platmon-tray " + first_version.split("-")[0]
    assert not Path("/etc/xdg/autostart/platmon-tray.desktop").exists()  # the tray starts only for users who ask
    assert invoke("dpkg", "-S", "/usr/bin/platmon") == "platmon-frontend: /usr/bin/platmon"
    assert invoke("dpkg", "-S", PAGE) == "platmon-frontend: " + PAGE
    invoke("systemctl", "is-enabled", "platmon.service")
    custom = "[http]\nbind = 127.0.0.1\nport = 19797\n[history]\nenabled = no\n"
    ini.write_text(custom)
    # An INI the upgrade replaces, as an untouched one from a release that listened on every interface.
    ini.write_text("[http]\nbind = 0.0.0.0\n")
    # confask: both packages ship the same INI, which dpkg otherwise leaves alone.
    out = invoke("dpkg", "--force-confask,confnew", "-i", str(second))
    assert "NOTICE: platmon now listens on 127.0.0.1 only (before: 0.0.0.0)" in out, out
    assert "sudo platmon set hub <their IP addresses>" in out, out  # platmon-frontend is installed
    invoke("dpkg", "--force-confold", "-i", str(first))
    ini.write_text(custom)
    invoke("systemctl", "disable", "platmon.service")
    out = invoke("dpkg", "--force-confold", "-i", str(second), str(second_frontend))
    assert "without authentication" not in out and "NOTICE" not in out, out  # an upgrade does not repeat it
    assert ini.read_text() == custom
    assert invoke("dpkg-query", "-W", "-f=${Version}", "platmon") == second_version
    assert invoke("dpkg-query", "-W", "-f=${Version}", "platmon-frontend") == second_version
    assert invoke("systemctl", "is-enabled", "platmon.service", success=False) == "disabled"
    # Within one release, rolling platmon back moves it alone; the newer platmon-frontend stays and keeps the
    # command and the page.
    invoke("dpkg", "--force-confold", "-i", str(first))
    assert invoke("dpkg-query", "-W", "-f=${Version}", "platmon") == first_version
    assert invoke("dpkg-query", "-W", "-f=${Version} ${Status}", "platmon-frontend") == second_version + " install ok installed"
    assert invoke("dpkg", "-S", "/usr/bin/platmon") == "platmon-frontend: /usr/bin/platmon"
    assert invoke("dpkg", "-S", PAGE) == "platmon-frontend: " + PAGE
    invoke("systemctl", "mask", "platmon.service")
    invoke("dpkg", "--force-confold", "-i", str(first), str(first_frontend))
    assert unit.is_symlink() and os.readlink(unit) == "/dev/null"
    assert ini.read_text() == custom
    invoke("systemctl", "unmask", "platmon.service")
    invoke("dpkg", "--remove", "platmon")
    assert ini.read_text() == custom
    assert not Path("/usr/lib/platmon/platmon-server").exists()
    assert not os.path.lexists("/usr/lib/platmon/platmon-native")
    assert Path("/usr/bin/platmon").exists() and Path(PAGE).exists()  # their own package
    invoke("dpkg", "--remove", "platmon-frontend")
    assert not Path("/usr/bin/platmon").exists() and not Path("/usr/bin/platmon-tray").exists() and not Path(PAGE).exists()
    invoke("dpkg", "--purge", "platmon")
    assert not ini.exists()
    # A source unit must be refused before it or any source-installed code is lost.
    unit.parent.mkdir(parents=True, exist_ok=True)
    unit.write_text("[Service]\nExecStart=/old/platmon.py\n")
    invoke("dpkg", "-i", str(first), success=False)
    assert unit.read_text().endswith("ExecStart=/old/platmon.py\n")
    assert not Path("/usr/lib/platmon/platmon-server").exists()
    unit.unlink()  # Only the fixture created above is removed.
    # Migration preserves a pre-existing INI and administrator-owned local command.
    ini.parent.mkdir(parents=True, exist_ok=True)
    ini.write_text(custom)
    local = Path("/usr/local/bin/platmon")
    local.parent.mkdir(parents=True, exist_ok=True)
    local.write_text("retained local command\n")
    out = invoke("dpkg", "--force-confold", "-i", str(first), str(first_frontend))
    assert ini.read_text() == custom and local.read_text() == "retained local command\n"
    # a first installation again, of the kept INI: its address, and no advice to restrict a loopback bind
    assert "platmon serves http://127.0.0.1:19797 without authentication." in out and "To restrict" not in out, out
    # Invalid configuration fails configure instead of silently starting with defaults.
    ini.write_text("[http]\nprot = 9797\n")
    invoke("dpkg", "--force-confold", "-i", str(second), success=False)
    assert ini.read_text() == "[http]\nprot = 9797\n"
    ini.write_text(custom)
    invoke("dpkg", "--configure", "platmon")
    extra = ini.parent / "retained-backup.ini"
    extra.write_text("local backup\n")
    invoke("dpkg", "--purge", "platmon", "platmon-frontend")
    assert not ini.exists() and extra.read_text() == "local backup\n"
    assert local.read_text() == "retained local command\n"
    print("dpkg lifecycle passed: the server without platmon-frontend, then with it, config-preserving "
          "upgrade/downgrade, platmon rolled back alone beside platmon-frontend, disabled/masked state, the listen notice on first installs only, remove/purge, migration refusal and invalid config recovery")


def check(first, second, image):
    first, second = Path(first).resolve(), Path(second).resolve()
    if not first.is_file() or not second.is_file():
        raise ValueError("both package files must exist")
    name = "platmon-package-check-" + uuid.uuid4().hex[:12]
    setup = ('if ! { command -v python3 && [ -x /lib/systemd/systemd ] && command -v deb-systemd-helper; } '
             '>/dev/null; then apt-get update -qq >&2 && '
             'DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends '
             'python3 systemd init-system-helpers >&2 || exit; fi; exec python3 - "$@"')
    command = ["docker", "run", "--rm", "-i", "--name", name,
               "--security-opt=no-new-privileges", "--env", "PYTHONDONTWRITEBYTECODE=1",
               "--env", "PLATMON_PACKAGE_TEST_CONTAINER=1",
               "--mount", f"type=bind,src={first.parent},dst=/first,readonly",
               "--mount", f"type=bind,src={second.parent},dst=/second,readonly",
               image, "sh", "-c", setup, "sh", "--inside",
               f"/first/{first.name}", f"/second/{second.name}"]
    try:
        subprocess.run(command, input=Path(__file__).read_text(encoding="utf-8"), text=True,
                       check=True, timeout=300)
    finally:
        # The unique name identifies only this invocation's disposable container.
        subprocess.run(["docker", "rm", "-f", name], stdout=subprocess.DEVNULL,
                       stderr=subprocess.DEVNULL, timeout=30)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("package")
    parser.add_argument("upgrade", help="a package with a greater dpkg version")
    parser.add_argument("--image", default="ubuntu:24.04")
    parser.add_argument("--inside", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args()
    try:
        if args.inside:
            inside(Path(args.package), Path(args.upgrade))
        else:
            check(args.package, args.upgrade, args.image)
    except (OSError, ValueError, RuntimeError, AssertionError, subprocess.SubprocessError) as e:
        parser.exit(1, f"package lifecycle failed: {e}\n")


if __name__ == "__main__":
    main()
