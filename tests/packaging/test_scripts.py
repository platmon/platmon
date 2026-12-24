import os
import subprocess
from pathlib import Path

import pytest

ROOT = Path(__file__).parents[2]
SCRIPT_DIR = ROOT / "scripts"
SCRIPTS = sorted([*SCRIPT_DIR.glob("**/*.sh"), *(ROOT / "deploy").glob("**/*.sh")])


def test_expected_scripts_exist():
    assert [str(p.relative_to(ROOT)) for p in SCRIPTS] == \
           ["deploy/docker/start.sh", "deploy/docker/stop.sh",
            "deploy/systemd/install.sh", "deploy/systemd/start.sh", "deploy/systemd/stop.sh",
            "deploy/systemd/uninstall.sh", "scripts/install-cli.sh"]


@pytest.mark.parametrize("script", SCRIPTS, ids=lambda p: str(p.relative_to(ROOT)))
def test_script_is_executable_bash(script):
    assert os.access(script, os.X_OK)
    subprocess.run(["bash", "-n", str(script)], check=True)  # syntax only; they need sudo/docker to run


def built_command():
    """The platmon command native/build.sh or build-armhf.sh built for this machine, as install-cli.sh finds it."""
    triple = {"x86_64": "x86_64-unknown-linux-musl", "aarch64": "aarch64-unknown-linux-musl",
              "armv7l": "arm-unknown-linux-musleabihf"}.get(os.uname().machine)
    return SCRIPT_DIR.parent / "native/target" / str(triple) / "release/platmon"


def test_install_cli_user(tmp_path):
    """--user installs ~/.local/bin/platmon (no sudo), never overwrites a foreign file, and uninstalls."""
    if not built_command().is_file():
        pytest.skip("needs the platmon command from native/build.sh")
    script = str(SCRIPT_DIR / "install-cli.sh")
    env = dict(os.environ, HOME=str(tmp_path))
    target = tmp_path / ".local/bin/platmon"

    out = subprocess.run([script, "--user"], env=env, capture_output=True, text=True, check=True).stdout
    assert f"installed {target}" in out
    assert "is not in this shell's PATH. A new login shell often has it" in out  # temp HOME is not on PATH
    assert os.access(target, os.X_OK) and target.read_bytes() == built_command().read_bytes()
    help_text = subprocess.run([str(target), "--help"], capture_output=True, text=True, check=True).stdout
    assert help_text.startswith("usage: platmon")

    subprocess.run([script, "--user", "--uninstall"], env=env, check=True, capture_output=True)
    assert not target.exists()

    target.write_text("#!/bin/sh\necho someone else's platmon\n")
    r = subprocess.run([script, "--user"], env=env, capture_output=True, text=True)
    assert r.returncode == 1 and "not the platmon client" in r.stderr
    assert "someone else's" in target.read_text()


def test_install_cli_replaces_the_python_command_and_needs_a_build(tmp_path):
    """The Python command an earlier checkout installed is its own (its marker): uninstall removes it. Without
    a build, installing says which script makes one."""
    script = str(SCRIPT_DIR / "install-cli.sh")
    env = dict(os.environ, HOME=str(tmp_path))
    target = tmp_path / ".local/bin/platmon"
    target.parent.mkdir(parents=True)
    target.write_text("#!/usr/bin/env python3\n# platmon-cli: marker\n")
    subprocess.run([script, "--user", "--uninstall"], env=env, check=True, capture_output=True)
    assert not target.exists()
    if built_command().is_file():
        return
    r = subprocess.run([script, "--user"], env=env, capture_output=True, text=True)
    assert r.returncode == 1 and "run native/build" in r.stderr and not target.exists()


def test_source_uninstall_removes_cli_from_relocated_checkout(tmp_path):
    """Only temporary paths and fake privilege checks are used; no host service is touched."""
    repo = tmp_path / "repo"
    uninstall = repo / "deploy/systemd/uninstall.sh"
    uninstall.parent.mkdir(parents=True)
    prefix = tmp_path / "installed"
    prefix.mkdir()
    (prefix / "old-code").write_text("previous installation")
    text = (ROOT / "deploy/systemd/uninstall.sh").read_text()
    text = text.replace("unit=/etc/systemd/system/platmon.service", f"unit={tmp_path / 'unit'}")
    text = text.replace("/opt/platmon", str(prefix))
    uninstall.write_text(text)
    cli = repo / "scripts/install-cli.sh"
    cli.parent.mkdir()
    cli.write_text('#!/bin/sh\n[ "$1" = --uninstall ] || exit 1\nprintf "%s\\n" "$1" > "$CLI_CALLS"\n')
    cli.chmod(0o755)
    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    for name, command in (("id", "echo 0"), ("dpkg-query", "exit 1")):
        stub = bin_dir / name
        stub.write_text("#!/bin/sh\n" + command + "\n")
        stub.chmod(0o755)
    calls = tmp_path / "cli-calls"
    env = dict(os.environ, PATH=str(bin_dir) + os.pathsep + os.environ["PATH"], CLI_CALLS=str(calls))
    result = subprocess.run(["bash", str(uninstall)], cwd=tmp_path, env=env, capture_output=True, text=True)
    assert result.returncode == 0, result.stderr
    assert not prefix.exists()
    assert calls.exists(), result.stderr
    assert calls.read_text() == "--uninstall\n"


@pytest.mark.parametrize("mode, listener, expected", [
    ("host", "127.0.0.1 9797", "look at it with: platmon\n"),  # health prints 127.0.0.1 for a bind of 0.0.0.0
    ("host", "127.0.0.1 19799", "look at it with: platmon localhost:19799"),
    ("host", "192.0.2.1 9797", "look at it with: platmon 192.0.2.1:9797"),
    ("bridge", "unused", "look at it with: platmon localhost:19800"),
])
def test_docker_start_reports_host_or_published_listener(tmp_path, mode, listener, expected):
    """Exercise the real start script without a Docker daemon or privileged commands."""
    import json
    import sys
    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    docker = bin_dir / "docker"
    docker.write_text(f"#!{sys.executable}\n" + '''import json, os, sys
args = sys.argv[1:]
with open(os.environ["DOCKER_CALLS"], "a") as f:
    f.write(json.dumps(args) + "\\n")
if args[0] == "inspect":
    field = args[2]
    print("healthy" if "Health" in field else os.environ["TEST_MODE"] if "NetworkMode" in field else "true")
elif "ps" in args:
    print("candidate")
elif "exec" in args:
    assert args[-3:] == ["/opt/platmon/platmon-server", "health", "/opt/platmon/platmon.ini"]
    print(os.environ["TEST_LISTENER"])
elif "port" in args:
    assert os.environ["TEST_MODE"] != "host", "host mode must not query port mappings"
    print("0.0.0.0:19800")
elif not ("up" in args or "logs" in args):
    raise SystemExit("unexpected Docker command: " + repr(args))
''')
    docker.chmod(0o755)
    systemctl = bin_dir / "systemctl"
    systemctl.write_text("#!/bin/sh\nexit 1\n")
    systemctl.chmod(0o755)
    calls = tmp_path / "calls.jsonl"
    env = dict(os.environ, HOME=str(tmp_path), PATH=str(bin_dir) + os.pathsep + os.environ["PATH"],
               TEST_MODE=mode, TEST_LISTENER=listener, DOCKER_CALLS=str(calls))
    result = subprocess.run([str(ROOT / "deploy/docker/start.sh")], env=env, capture_output=True, text=True, check=True)
    assert expected in result.stdout
    recorded = [json.loads(line) for line in calls.read_text().splitlines()]
    assert any("exec" in call for call in recorded) == (mode == "host")


OPEN_IT = "Only this host can reach it. To let platmon-hub or a browser on another machine read it:"
SET_HUB = "  sudo platmon set hub <that machine's IP address>"
GUIDE = "https://github.com/platmon/platmon/blob/main/docs/guides/deployment.md#reading-a-device-from-another-machine"
LISTENING = [  # [http] as config-check prints it -> what the first installation says
    ('{"http":{"enabled":true,"bind":"0.0.0.0","port":9797,"web":true}}',
     ["platmon serves http://0.0.0.0:9797 (every IPv4 interface) without authentication.",
      "To restrict it, set [http] bind in /etc/platmon/platmon.ini and restart: systemctl restart platmon"]),
    ('{"http":{"enabled":true,"bind":"192.168.1.5","port":8080,"web":false}}',
     ["platmon serves http://192.168.1.5:8080 without authentication.",
      "To restrict it, set [http] bind in /etc/platmon/platmon.ini and restart: systemctl restart platmon"]),
    ('{"http":{"enabled":true,"bind":"127.0.0.1","port":9797,"web":true}}',  # loopback: how to open it
     ["platmon serves http://127.0.0.1:9797 without authentication.", OPEN_IT, SET_HUB, GUIDE]),
    ('{"http":{"enabled":true,"bind":"::1","port":9797,"web":true}}',
     ["platmon serves http://::1:9797 without authentication.", OPEN_IT, SET_HUB, GUIDE]),
    ('{"http":{"enabled":false,"bind":"0.0.0.0","port":9797,"web":true}}', []),  # nothing listens
    ('{"error":"[http] unknown key(s): prot"}', []),
]


@pytest.mark.parametrize("path", ["packaging/debian/postinst", "packaging/rpm/platmon.spec", "deploy/systemd/install.sh"])
@pytest.mark.parametrize("checked, said", LISTENING)
def test_the_first_installation_says_where_it_listens(tmp_path, monkeypatch, path, checked, said):
    """postinst, the RPM's %posttrans and install.sh read bind and port from config-check's JSON, without
    Python, and print the same words (issue #175)."""
    import re
    text = (ROOT / path).read_text(encoding="utf-8")
    function = re.search(r"^listen_notice\(\) \{\n.*?^\}\n", text, re.S | re.M).group(0)
    server = tmp_path / "platmon-server"
    server.write_text(f"#!/bin/sh\n[ \"$1\" = config-check ] && cat <<'JSON'\n{checked}\nJSON\n")
    server.chmod(0o755)
    function = function.replace("/usr/lib/platmon/platmon-server", str(server))
    (tmp_path / "platmon").symlink_to(server)  # the command, on PATH
    monkeypatch.setenv("PATH", str(tmp_path), prepend=os.pathsep)
    script = f'binary={server}\nconfig=/etc/platmon/platmon.ini\n{function}listen_notice\n'
    out = subprocess.run(["sh", "-c", script], text=True, capture_output=True, check=True)
    assert out.stdout.splitlines() == said and not out.stderr


@pytest.mark.parametrize("path", ["packaging/debian/postinst", "packaging/rpm/platmon.spec"])
@pytest.mark.parametrize("before, now, said", [
    ("0.0.0.0", "127.0.0.1", True), ("192.168.1.5", "::1", True), ("0.0.0.0", "0.0.0.0", False),
    ("127.0.0.1", "127.0.0.1", False), ("127.0.0.1", "0.0.0.0", False), ("", "127.0.0.1", False), (None, "127.0.0.1", False)])
def test_an_upgrade_that_closes_the_service_says_so(tmp_path, path, before, now, said):
    """An untouched platmon.ini follows the new default bind: the devices other machines read must hear of it."""
    import re
    text = (ROOT / path).read_text(encoding="utf-8")
    function = re.search(r"^closed_notice\(\) \{\n.*?^\}\n", text, re.S | re.M).group(0)
    server = tmp_path / "platmon-server"
    server.write_text(f"#!/bin/sh\necho '{{\"core\":{{}},\"http\":{{\"enabled\":true,\"bind\":\"{now}\",\"port\":9797}}}}'\n")
    server.chmod(0o755)
    left = tmp_path / "bind"
    if before is not None:
        left.write_text(before + "\n")
    function = function.replace("/usr/lib/platmon/platmon-server", str(server))
    out = subprocess.run(["sh", "-euc", f"{function}closed_notice {left}\n"], text=True, capture_output=True, check=True)
    assert out.stdout.startswith(f"NOTICE: platmon now listens on {now} only (before: {before}).") == said and not out.stderr
    assert bool(out.stdout) == said and not left.exists()
    assert ("set hub <their IP addresses>" in out.stdout) == said
