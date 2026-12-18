#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Actual dual-core health and optional native UI, using local two-hop fixtures."""

import argparse
import contextlib
import http.server
import hashlib
import json
import os
from pathlib import Path
import runpy
import socket
import socketserver
import struct
import sqlite3
import subprocess
import time
import urllib.request
import urllib.parse
import urllib.error
import uuid

helpers = runpy.run_path(str(Path(__file__).with_name("verify-front-proxy.py")))
opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))


class Origin(http.server.BaseHTTPRequestHandler):
    ip_status = 200

    def log_message(self, *args):
        pass

    def do_GET(self):
        host = self.headers.get("Host", "").split(":")[0]
        status = 200
        content_type = "application/json"
        if host.endswith(".dns.invalid"):
            body = {"request_id": host.split(".")[0], "resolvers": ["192.0.2.53"]}
        elif host == "v6.invalid":
            body = {"ip": "2001:db8::1"}
        elif self.path.startswith("/business"):
            body = "<html><head><title>Health business fixture</title></head><body>Original business tab preserved</body></html>"
            content_type = "text/html"
        else:
            status = type(self).ip_status
            body = {
                "ip": "203.0.113.42",
                "timezone": "Etc/UTC",
                "provider_secret": "NEVER_RETAIN_PROVIDER_BODY",
            }
        raw = (body if isinstance(body, str) else json.dumps(body)).encode()
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(raw)))
        self.send_header("Access-Control-Allow-Origin", "*")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Connection", "close")
        self.end_headers()
        with contextlib.suppress(
            BrokenPipeError, ConnectionResetError, ConnectionAbortedError
        ):
            self.wfile.write(raw)


class Routes(dict):
    def __init__(self, address):
        super().__init__()
        self.address = address

    def __contains__(self, target):
        return target in ("check.invalid:80", "v6.invalid:80") or target.endswith(
            ".dns.invalid:80"
        )

    def __getitem__(self, target):
        if target in self:
            return self.address
        raise KeyError(target)


class Stun(socketserver.BaseRequestHandler):
    def handle(self):
        data, sock = self.request
        if len(data) < 20 or data[4:8] != b"\x21\x12\xa4\x42":
            return
        port = self.client_address[1] ^ 0x2112
        address = bytes(
            a ^ b for a, b in zip(socket.inet_aton("203.0.113.42"), b"\x21\x12\xa4\x42")
        )
        attribute = struct.pack("!HHBBH", 0x0020, 8, 0, 1, port) + address
        sock.sendto(
            struct.pack("!HH", 0x0101, len(attribute)) + data[4:20] + attribute,
            self.client_address,
        )


def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def pages(ws):
    with opener.open(
        "http://" + urllib.parse.urlsplit(ws).netloc + "/json/list", timeout=3
    ) as answer:
        return {
            page["id"]: page["url"]
            for page in json.load(answer)
            if page["type"] == "page"
        }


def has_browser_switch(command, switch):
    # Chromium rewrites Linux argv into one process-title string. Accept that
    # layout as well as NUL-separated argv, but still match the entire switch.
    return switch in command.replace(b"\0", b" ").split()


def close_browser(ws):
    """Close an owned browser over CDP; confirm its endpoint actually exits."""

    def endpoint_closed():
        try:
            pages(ws)
        except urllib.error.HTTPError:
            return False
        except urllib.error.URLError as error:
            return isinstance(error.reason, ConnectionRefusedError)
        except ConnectionRefusedError:
            return True
        except OSError:
            return False
        return False

    if endpoint_closed():
        return
    cdp = runpy.run_path(
        str(Path(__file__).resolve().parent.parent / "core/verify/cdp.py")
    )
    control = None
    failure = None
    try:
        control = cdp["WS"](ws, timeout=3)
        control.call("Browser.close")
    except (OSError, RuntimeError) as error:
        # Browser.close may close the connection before returning its response.
        # Only the vanished endpoint below establishes successful teardown.
        failure = error
    finally:
        if control:
            control.close()
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        if endpoint_closed():
            return
        time.sleep(0.1)
    raise AssertionError(
        "The task-owned browser endpoint remained open after Browser.close"
    ) from failure


def await_report(agent, profile, timeout=42):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = agent.call("profile.health.status", {"id": profile})["report"]
        if value and value["state"] != "running":
            assert agent.call("profile.health.summary", {"id": profile}) == {
                "id": value["id"],
                "started_at": value["started_at"],
                "state": value["state"],
                "check": next(
                    (row for row in value["checks"] if row["key"] == "fingerprint"),
                    None,
                ),
            }, "The list summary projects the same actual report and no anchor or other evidence"
            return value
        time.sleep(0.2)
    raise AssertionError("Health report did not finish within its bound")


def start(agent, profile):
    return agent.call("profile.health.run", {"id": profile})


def item(report, key):
    value = next((row for row in report["checks"] if row["key"] == key), None)
    assert value is not None, f"Missing {key} evidence: {json.dumps(report)}"
    return value


def baseline_lifecycle(agent, profile, anchor=None, *, headless=False):
    """Exercise the existing IPC/browser path; all data belongs to this fixture."""
    saved = agent.call("profiles.get", {"id": profile})

    def launch():
        agent.call(
            "profile.launch",
            dict(id=profile, cdp=True, background=True, headless=headless),
        )
        agent.call(
            "page.navigate", dict(id=profile, url="http://check.invalid/business")
        )

    def check(code):
        def tabs():
            return {
                tab["id"]: tab["url"]
                for tab in agent.call(
                    "page.tabs", dict(id=profile, command={"action": "list"})
                )["tabs"]
            }

        before = tabs()
        start(agent, profile)
        report = await_report(agent, profile)
        assert report["state"] == "complete", report
        assert item(report, "identity")["verdict"] == "pass", report
        assert item(report, "fingerprint")["code"] == code, report
        assert before == tabs(), (
            "The baseline check preserves original browser tab identities and URLs"
        )
        return report["fingerprint"]

    try:
        launch()
        first = check("fingerprintMatches" if anchor else "fingerprintFirst")
        if anchor:
            assert first == anchor, (
                "The fixed anchor survives actual browser/Agent restart"
            )
        assert first["engine"] == (
            "firefox"
            if (saved["overrides"].get("core_version") or "").startswith("camoufox-")
            else "chromium"
        )
        assert check("fingerprintMatches") == first
        agent.call("profile.stop", {"id": profile})
        launch()
        assert check("fingerprintMatches") == first, (
            "A new browser run retains the fixed anchor"
        )
        agent.call("profile.stop", {"id": profile})
        agent.call("profiles.upsert", {**saved, "languages": ["fr-FR", "fr"]})
        launch()
        assert check("fingerprintConfigChanged") == first, (
            "Configuration changes never absorb a new anchor"
        )
        agent.call("profile.stop", {"id": profile})
        agent.call("profiles.upsert", saved)
        record = agent.call(
            "profiles.identity",
            dict(
                id=profile,
                action="prepare",
                request=dict(request_id=str(uuid.uuid4()), mode="reset", copy=None),
            ),
        )
        agent.call(
            "profiles.identity",
            dict(
                id=profile,
                action="reset",
                request=dict(
                    operation_id=record["plan"]["operation_id"],
                    expected_version=record["plan"]["expected_version"],
                    data_version=record["reset"]["version"],
                    ack=True,
                    erase_data=True,
                ),
            ),
        )
        assert (
            agent.call("profiles.get", {"id": profile})["fp_seed"] != saved["fp_seed"]
        ), "The actual identity reset assigns a new generation"
        launch()
        rebuilt = check("fingerprintReset")
        assert rebuilt["generation"] != first["generation"]
        assert rebuilt["report_id"] != first["report_id"]
        assert check("fingerprintMatches") == rebuilt
        agent.call("profile.health.clear", {"id": profile})
        assert agent.call("profile.health.history", {"id": profile}) == []
        assert agent.call("profile.health.status", {"id": profile})["report"] is None
        assert agent.call("profile.health.summary", {"id": profile}) is None
        fresh = check("fingerprintFirst")
        assert fresh["report_id"] != rebuilt["report_id"]
        assert check("fingerprintMatches") == fresh
        print(
            f"HEALTH_BASELINE_{first['engine'].upper()}: PASS (actual first/match, restart, configured-language change, seed generation reset, clear and fresh anchor; business tabs retained)",
            flush=True,
        )
    finally:
        agent.call("profile.stop", {"id": profile})


def run(args):
    app = None
    log = None
    profile = None
    native_before = None
    core_link = None
    with (
        helpers["fixture_home"]("fury-health-") as temporary,
        contextlib.ExitStack() as stack,
    ):
        home = Path(temporary)
        native_index = None
        if args.build_ui:
            build = runpy.run_path(
                str(Path(__file__).with_name("verify-group-tree.py"))
            )["build_embedded_ui"]
            native_index = home / "embedded-index.html"
            native_index.write_text(build(args.desktop, False), encoding="utf-8")
        stun = stack.enter_context(
            helpers["serve"](socketserver.ThreadingUDPServer(("127.0.0.1", 0), Stun))
        )
        origin = stack.enter_context(
            helpers["serve"](helpers["Server"](("127.0.0.1", 0), Origin))
        )
        exit = stack.enter_context(
            helpers["serve"](
                helpers["proxy"](
                    "exit-user", "exit-pass", Routes(origin.server_address)
                )
            )
        )
        route_name = f"exit.invalid:{exit.server_address[1]}"
        front = stack.enter_context(
            helpers["serve"](
                helpers["proxy"](
                    "front-user", "front-pass", {route_name: exit.server_address}
                )
            )
        )
        agent = helpers["Agent"](args.agent.resolve(), args.core.resolve(), home)
        agent.env["FURY_IP_CHECK"] = "http://check.invalid/ip?access=CHECKER_SECRET"
        try:
            agent.start()
            if os.name == "posix":
                probe = subprocess.run(
                    [str(args.core.resolve()), "--version"],
                    env=agent.env,
                    stdin=subprocess.DEVNULL,
                    capture_output=True,
                    timeout=4,
                )
                assert probe.returncode == 0, probe.stderr.decode(errors="replace")
                print(
                    "NATIVE_CORE_VERSION:",
                    probe.stdout.decode(errors="replace").strip(),
                    flush=True,
                )
            agent.call(
                "network.front_proxy.set",
                dict(
                    enabled=True,
                    kind="http",
                    host="127.0.0.1",
                    port=front.server_address[1],
                    username="front-user",
                    password="front-pass",
                    clear_auth=False,
                ),
            )
            proxy = agent.call(
                "proxies.upsert",
                dict(
                    id="",
                    name="Health exit",
                    kind="http",
                    host="exit.invalid",
                    port=exit.server_address[1],
                    username="exit-user",
                    password="exit-pass",
                    checker_url="http://check.invalid/ip?access=CHECKER_SECRET",
                ),
            )["id"]
            persona = next(
                p for p in agent.call("personas.list") if p["os"].startswith("Windows ")
            )
            profile = agent.call(
                "profiles.upsert",
                dict(
                    id="",
                    project_id=None,
                    name="Health fixture",
                    notes="",
                    tags=[],
                    status="",
                    persona_id=persona["id"],
                    fp_seed=17,
                    proxy_id=proxy,
                    timezone="Etc/UTC",
                    languages=["en-US", "en"],
                    overrides={},
                    start_urls=["http://check.invalid/business"],
                    allow_no_proxy=False,
                    last_opened_at=None,
                ),
            )["id"]
            assert agent.call("profile.health.summary", {"id": profile}) is None
            assert agent.call(
                "profile.health.summary",
                {"id": profile, "scope": "https://other-team.invalid"},
            ) is None
            agent.call(
                "profile.health.run", {"id": profile}, error=True, code="hc.notOpen"
            )
            launched = agent.call(
                "profile.launch",
                {
                    "id": profile,
                    "cdp": True,
                    "background": True,
                    "headless": getattr(args, "headless", False),
                },
            )
            ws = launched["ws_endpoint"]
            if os.sys.platform.startswith("linux"):
                command = (
                    Path("/proc") / str(launched["pid"]) / "cmdline"
                ).read_bytes()
                assert has_browser_switch(command, b"--headless=new") == getattr(
                    args, "headless", False
                ), "The actual native browser matches the requested display mode"
                assert not has_browser_switch(command, b"--no-sandbox"), (
                    "Native acceptance keeps the Chromium sandbox enabled"
                )
            agent.call(
                "page.navigate", {"id": profile, "url": "http://check.invalid/business"}
            )
            before = pages(ws)
            start(agent, profile)
            report = await_report(agent, profile)
            assert report["state"] == "complete", report
            assert item(report, "exit")["verdict"] == "pass", report
            assert item(report, "identity")["verdict"] == "pass", report
            assert item(report, "contexts")["verdict"] == "pass", report
            assert item(report, "location")["verdict"] == "pass", report
            assert item(report, "fingerprint")["code"] == "fingerprintFirst", report
            anchor = report["fingerprint"]
            assert (
                anchor["report_id"] == report["id"]
                and anchor["recorded_at"] == report["started_at"]
            )
            start(agent, profile)
            report = await_report(agent, profile)
            assert item(report, "fingerprint")["code"] == "fingerprintMatches", report
            assert report["fingerprint"] == anchor, (
                "A match retains the fixed first observation"
            )
            print(
                "HEALTH_FINGERPRINT_BASELINE: PASS (actual browser first observation, fixed stable digests and subsequent match; no raw probe)",
                flush=True,
            )
            assert all(
                item(report, key)["verdict"] == "unknown"
                for key in ("dns", "webrtc", "ipv6")
            )
            assert before == pages(ws), (
                "Only the diagnostic tab is reclaimed; business tabs remain unchanged"
            )
            serialized = json.dumps(report)
            assert (
                "CHECKER_SECRET" not in serialized
                and "NEVER_RETAIN_PROVIDER_BODY" not in serialized
            )
            assert not any(
                "dns.invalid" in target or "v6.invalid" in target
                for target in exit.targets
            )
            print(
                "HEALTH_BROWSER_DEFAULT: PASS (actual browser identity/contexts/timezone/exit; no extra endpoint; business tabs unchanged; owned tab reclaimed; report redacted)",
                flush=True,
            )
            config = dict(
                dns_url="http://{nonce}.dns.invalid/dns",
                dns_expected=["192.0.2.53"],
                ipv6_url="http://v6.invalid/ip",
                ipv6_expected=["2001:db8::1"],
                stun_urls=[],
                allow_http=True,
            )
            config = agent.call("profile.health.settings.save", config)
            start(agent, profile)
            report = await_report(agent, profile)
            assert item(report, "dns")["verdict"] == "pass", report
            assert item(report, "ipv6")["verdict"] == "pass", report
            assert front.targets and set(front.targets) == {route_name}, (
                "Every external browser request uses front then exit"
            )
            assert any(target.endswith(".dns.invalid:80") for target in exit.targets), (
                "Fresh DNS hostname reaches the pinned exit"
            )
            assert before == pages(ws)
            print(
                "HEALTH_ACTIVE_SERVICES: PASS (nonce-bound DNS and IPv6 evidence through the same real two-hop route)",
                flush=True,
            )
            config["stun_urls"] = [f"stun:127.0.0.1:{stun.server_address[1]}"]
            config = agent.call("profile.health.settings.save", config)
            start(agent, profile)
            report = await_report(agent, profile)
            assert item(report, "webrtc")["verdict"] == "unknown", report
            assert before == pages(ws)
            config["stun_urls"] = ["stun:stun-fixture.invalid:19302"]
            config = agent.call("profile.health.settings.save", config)
            start(agent, profile)
            report = await_report(agent, profile)
            assert item(report, "webrtc")["verdict"] == "pass", report
            assert before == pages(ws)
            print(
                "HEALTH_WEBRTC: PASS (loopback STUN stays unknown; explicit fixture hostname exposes browser candidates matching known exit, not a connectivity claim)",
                flush=True,
            )
            config["stun_urls"] = []
            config = agent.call("profile.health.settings.save", config)
            Origin.ip_status = 429
            start(agent, profile)
            report = await_report(agent, profile)
            assert item(report, "exit")["code"] == "checkerLimited", report
            Origin.ip_status = 200
            pending = start(agent, profile)
            agent.call(
                "profile.health.run", {"id": profile}, error=True, code="hc.busy"
            )
            agent.call(
                "profile.health.cancel", {"id": profile, "run_id": pending["id"]}
            )
            assert await_report(agent, profile)["state"] == "cancelled"
            assert await_report(agent, profile)["fingerprint"] == anchor, (
                "Cancellation preserves the fixed anchor"
            )
            assert before == pages(ws)
            assert "Original business tab preserved" in json.dumps(
                agent.call("page.read", {"id": profile})
            )
            print(
                "HEALTH_CANCEL: PASS (same-profile exclusion, cancellation, diagnostic cleanup, browser and business tab preserved; 429 stays unknown)",
                flush=True,
            )
            pending = start(agent, profile)
            agent.process.terminate()
            agent.process.wait(timeout=8)
            agent.log.close()
            agent.log = None
            close_browser(ws)
            agent.start()
            interrupted = agent.call("profile.health.summary", {"id": profile})
            assert interrupted["id"] == pending["id"]
            assert interrupted["state"] == "interrupted"
            assert interrupted["check"] is None
            history = agent.call("profile.health.history", {"id": profile})
            assert (
                next(r for r in history if r["id"] == pending["id"])["state"]
                == "interrupted"
            )
            assert history[0]["fingerprint"] == anchor, (
                "The fixed anchor survives Agent restart and interrupted work"
            )
            assert agent.call("profile.health.settings.get") == config
            with contextlib.closing(sqlite3.connect(home / "fury.db")) as db:
                stored = db.execute(
                    "SELECT value FROM agent_settings WHERE key LIKE 'profile_health:%'"
                ).fetchall()
                assert stored and all(row[0].startswith("fury:v1:") for row in stored)
                assert db.execute("PRAGMA integrity_check").fetchone()[0] == "ok"
            print(
                "HEALTH_RESTART: PASS (interrupted, not auto-retried; encrypted history/settings read back; integrity=ok)",
                flush=True,
            )
            if not args.desktop:
                baseline_lifecycle(agent, profile, anchor, headless=args.headless)
            if args.gecko_root:
                root = args.gecko_root.resolve()
                manifest = json.loads(
                    (root / "manifest.json").read_text(encoding="utf-8")
                )
                assert manifest["version"] == "camoufox-159.0-beta.43"
                executable = root / manifest["executable"]
                assert executable.resolve().is_relative_to(root)
                assert (
                    hashlib.sha256(executable.read_bytes()).hexdigest()
                    == manifest["executable_sha256"]
                )
                core_link = home / "core-versions" / manifest["version"]
                core_link.parent.mkdir()
                assert core_link.parent.resolve().is_relative_to(home.resolve())
                if os.name == "nt":
                    subprocess.run(
                        [
                            "cmd.exe",
                            "/d",
                            "/c",
                            "mklink",
                            "/J",
                            str(core_link),
                            str(root),
                        ],
                        check=True,
                        capture_output=True,
                        creationflags=subprocess.CREATE_NO_WINDOW,
                    )
                else:
                    os.symlink(root, core_link, target_is_directory=True)
                spec = agent.call("profiles.get", {"id": profile})
                gecko = agent.call(
                    "profiles.upsert",
                    {
                        **spec,
                        "id": "",
                        "name": "Gecko baseline",
                        "fp_seed": 17,
                        "overrides": {"core_version": manifest["version"]},
                    },
                )["id"]
                baseline_lifecycle(agent, gecko, headless=args.headless)
            if args.desktop:
                native_before = helpers["desktop_config_digest"]()
                port = free_port()
                env = {
                    **agent.env,
                    "FURY_AGENT": str(args.agent.resolve()),
                    "WEBVIEW2_USER_DATA_FOLDER": str(home / "webview"),
                    "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS": f"--remote-debugging-port={port}",
                }
                log = (home / "desktop.log").open("wb")
                app = subprocess.Popen(
                    [str(args.desktop.resolve())],
                    env=env,
                    stdout=log,
                    stderr=log,
                    creationflags=subprocess.CREATE_NO_WINDOW,
                )
                deadline = time.monotonic() + 25
                while True:
                    assert app.poll() is None, "Native desktop exited before readiness"
                    try:
                        with opener.open(
                            f"http://127.0.0.1:{port}/json/version", timeout=1
                        ):
                            break
                    except OSError:
                        assert time.monotonic() < deadline, "Native WebView readiness"
                        time.sleep(0.2)
                subprocess.run(
                    [
                        "node",
                        str(Path(__file__).with_suffix(".mjs")),
                        f"http://127.0.0.1:{port}",
                    ],
                    check=True,
                    timeout=240,
                    env={
                        **os.environ,
                        **(
                            {"FURY_WORKSPACE_INDEX": str(native_index)}
                            if native_index
                            else {}
                        ),
                    },
                )
                assert agent.call("profile.health.history", {"id": profile}) == [], (
                    "Native confirmed clear removes both history and anchor"
                )
                agent.call("profile.stop", {"id": profile})
                baseline_lifecycle(agent, profile, headless=args.headless)
                agent.call("profile.stop", {"id": profile})
        except BaseException:
            if agent.log:
                agent.log.flush()
            if (home / "runtime.log").exists():
                (
                    Path(__file__).resolve().parent.parent
                    / "dist-win/health-runtime-failed.log"
                ).write_bytes((home / "runtime.log").read_bytes()[-65536:])
            raise
        finally:
            Origin.ip_status = 200
            if app:
                helpers["close_windows_desktop"](app, home / "webview")
            if agent.process and agent.process.poll() is None and profile:
                with contextlib.suppress(Exception):
                    agent.call("profile.stop", {"id": profile})
            agent.stop()
            if core_link and core_link.exists():
                assert core_link.resolve() == args.gecko_root.resolve()
                if os.name == "nt":
                    os.rmdir(core_link)
                else:
                    core_link.unlink()
            if log:
                log.close()
            time.sleep(1)
            if native_before is not None:
                assert helpers["desktop_config_digest"]() == native_before, (
                    "Health fixture changed real desktop preferences"
                )
    assert not home.exists(), "Health fixture is reclaimed after all consumers exit"
    print("HEALTH_FIXTURE_CLEANUP: PASS", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--agent", type=Path, required=True)
    parser.add_argument("--core", type=Path, required=True)
    parser.add_argument("--desktop", type=Path)
    parser.add_argument(
        "--build-ui",
        action="store_true",
        help="Build the actual embedded UI and bind native verification to that exact entry",
    )
    parser.add_argument(
        "--gecko-root",
        type=Path,
        help="Reuse the pinned, verified installed Gecko tree through an owned link",
    )
    parser.add_argument(
        "--headless",
        action="store_true",
        help="Exercise the actual windowless browser path",
    )
    if os.name != "nt" and "--desktop" in os.sys.argv:
        parser.error(
            "The native desktop UI option uses WebView2; use verify-linux.py for GTK"
        )
    args = parser.parse_args()
    if args.build_ui and not args.desktop:
        parser.error("--build-ui requires --desktop")
    run(args)
