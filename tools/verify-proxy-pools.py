#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Verify local proxy pools through SQLite, real Chromium, and native WebView.

python tools/verify-proxy-pools.py --agent target/release/fury-agent.exe \
  --core-archive dist-win/fury-core-0.7.2-windows-x64.tar.xz \
  --desktop desktop/src-tauri/target/release/fury-desktop.exe

All proxies/checkers are local fixtures. Settings, browser data, and IPC are
isolated under one temporary FURY_HOME / APPDATA root.
"""
import argparse
import contextlib
import os
from pathlib import Path
import runpy
import shutil
import socket
import subprocess
import sys
import time
import urllib.parse
import urllib.request

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
sys.stderr.reconfigure(encoding="utf-8", errors="replace")

helpers = runpy.run_path(str(Path(__file__).with_name("verify-front-proxy.py")))
Agent, serve = helpers["Agent"], helpers["serve"]
origin, fixture_home = helpers["origin"], helpers["fixture_home"]
ui_helpers = runpy.run_path(str(Path(__file__).with_name("verify-proxy-session.py")))


def local_proxy(user, password, target):
    """A bounded HTTP proxy fixture for the one local exit-check endpoint."""
    import base64
    import http.server

    class Handler(http.server.BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def do_GET(self):
            expected = "Basic " + base64.b64encode(f"{user}:{password}".encode()).decode()
            if self.headers.get("Proxy-Authorization") != expected:
                self.send_error(407)
                return
            parsed = urllib.parse.urlsplit(self.path)
            if parsed.hostname != "check.invalid" or parsed.port != 80:
                self.send_error(502)
                return
            request = urllib.request.Request(f"http://{target.server_address[0]}:{target.server_address[1]}{parsed.path}?{parsed.query}")
            try:
                with urllib.request.urlopen(request, timeout=3) as response:
                    body = response.read(4096)
                    self.send_response(response.status)
                    self.send_header("Content-Type", response.headers.get("Content-Type", "application/json"))
                    self.send_header("Content-Length", str(len(body)))
                    self.send_header("Connection", "close")
                    self.end_headers()
                    self.wfile.write(body)
            except Exception:
                self.send_error(502)

        def log_message(self, *_args):
            pass

    return helpers["Server"](("127.0.0.1", 0), Handler)


def coded_error(agent, method, params, code):
    result = agent.call(method, params, error=True, code=code)
    assert "PRIVATE" not in result and "fixture-password" not in result
    return result


def run(args):
    assert os.name == "nt", "This acceptance exercises the Windows named-pipe/WebView boundary"
    assert args.desktop or args.logic_only, "Pass --desktop for the native UI acceptance"
    with fixture_home(prefix="fury-proxy-pools-") as temp:
        home = Path(temp).resolve()
        appdata = home / "roaming"
        local_appdata = home / "local"
        appdata.mkdir()
        local_appdata.mkdir()
        agent = Agent(args.agent.resolve(), home / "missing-core.exe", home)
        agent.env.update(APPDATA=str(appdata), LOCALAPPDATA=str(local_appdata))
        target = origin("203.0.113.42")
        target_handle = contextlib.ExitStack()
        target_handle.enter_context(serve(target))
        proxy_server = local_proxy("fixture-user", "fixture-password", target)
        target_handle.enter_context(serve(proxy_server))
        app = None
        log = None
        recovery_pid = None
        try:
            install = subprocess.run(
                [str(args.agent.resolve()), "install-core", str(args.core_archive.resolve())],
                env=agent.env, capture_output=True, text=True, timeout=240,
            )
            assert install.returncode == 0, f"Isolated browser core installation failed: {install.stderr[-1200:]}"
            installed_core = next((path for path in home.rglob("*")
                                   if path.is_file() and path.name.lower() == "chrome.exe"), None)
            assert installed_core, "The isolated core archive did not install chrome.exe"
            agent.env["FURY_CORE"] = str(installed_core)
            agent.start()
            proxy_ids = []
            for name in ["Pool North", "Pool South", "Pool Spare", "Pool Recovery", "Pool Candidate"]:
                proxy_ids.append(agent.call("proxies.upsert", {
                    "id": "", "name": name, "kind": "http", "host": "127.0.0.1",
                    "port": proxy_server.server_address[1], "username": "fixture-user",
                    "password": "fixture-password", "checker_url": "http://check.invalid/json",
                    "rotate_url": None, "last_country": None, "last_ip": None,
                    "last_timezone": None, "last_location": None,
                })["id"])

            pool_a = agent.call("proxyPools.save", {
                "name": "Residential North",
                "members": [
                    {"proxy_id": proxy_ids[0], "resource_kind": "fixed"},
                    {"proxy_id": proxy_ids[1], "resource_kind": "session_template"},
                ],
            })["id"]
            pool_spare = agent.call("proxyPools.save", {
                "name": "Residential Spare",
                "members": [{"proxy_id": proxy_ids[2], "resource_kind": "dynamic_extracted"}],
            })["id"]
            pool_recovery = agent.call("proxyPools.save", {
                "name": "Recovery Fixture",
                "members": [{"proxy_id": proxy_ids[3], "resource_kind": "fixed"}],
            })["id"]

            persona = next(p for p in agent.call("personas.list") if p["os"].startswith("Windows "))
            profiles = []
            for name in ["Pool runtime one", "Pool runtime two"]:
                profiles.append(agent.call("profiles.upsert", {
                    "id": "", "project_id": None, "name": name, "notes": "",
                    "tags": [], "status": "", "persona_id": persona["id"], "fp_seed": 0,
                    "proxy": None, "proxy_id": None, "proxy_pool_id": pool_a,
                    "timezone": "Etc/UTC", "languages": ["en-US", "en"],
                    "overrides": {}, "blocklists": [], "start_urls": [],
                    "allow_no_proxy": False, "last_opened_at": None,
                })["id"])
            exhausted_profile = agent.call("profiles.upsert", {
                "id": "", "project_id": None, "name": "Pool exhaustion fixture", "notes": "",
                "tags": [], "status": "", "persona_id": persona["id"], "fp_seed": 0,
                "proxy": None, "proxy_id": None, "proxy_pool_id": pool_a,
                "timezone": "Etc/UTC", "languages": ["en-US", "en"],
                "overrides": {}, "blocklists": [], "start_urls": [],
                "allow_no_proxy": False, "last_opened_at": None,
            })["id"]
            editor_profile = agent.call("profiles.upsert", {
                "id": "", "project_id": None, "name": "Pool editor profile", "notes": "",
                "tags": [], "status": "", "persona_id": persona["id"], "fp_seed": 0,
                "proxy": None, "proxy_id": None, "proxy_pool_id": None,
                "timezone": "Etc/UTC", "languages": ["en-US", "en"],
                "overrides": {}, "blocklists": [], "start_urls": [],
                "allow_no_proxy": False, "last_opened_at": None,
            })["id"]
            recovery_profile = agent.call("profiles.upsert", {
                "id": "", "project_id": None, "name": "Pool recovery profile", "notes": "",
                "tags": [], "status": "", "persona_id": persona["id"], "fp_seed": 0,
                "proxy": None, "proxy_id": None, "proxy_pool_id": pool_recovery,
                "timezone": "Etc/UTC", "languages": ["en-US", "en"],
                "overrides": {}, "blocklists": [], "start_urls": [],
                "allow_no_proxy": False, "last_opened_at": None,
            })["id"]
            batch_profiles = []
            for name in ["Pool batch one", "Pool batch two"]:
                batch_profiles.append(agent.call("profiles.upsert", {
                    "id": "", "project_id": None, "name": name, "notes": "",
                    "tags": [], "status": "", "persona_id": persona["id"], "fp_seed": 0,
                    "proxy": None, "proxy_id": None, "proxy_pool_id": None,
                    "timezone": "Etc/UTC", "languages": ["en-US", "en"],
                    "overrides": {}, "blocklists": [], "start_urls": [],
                    "allow_no_proxy": False, "last_opened_at": None,
                })["id"])
            manual = []
            for name in ["Manual shared one", "Manual shared two"]:
                manual.append(agent.call("profiles.upsert", {
                    "id": "", "project_id": None, "name": name, "notes": "",
                    "tags": [], "status": "", "persona_id": persona["id"], "fp_seed": 0,
                    "proxy": None, "proxy_id": proxy_ids[2], "proxy_pool_id": None,
                    "timezone": None, "languages": None, "overrides": {},
                    "blocklists": [], "start_urls": [], "allow_no_proxy": False,
                    "last_opened_at": None,
                })["id"])

            assert len([p for p in agent.call("profiles.list") if p.get("proxy_id") == proxy_ids[2]]) == 2
            assert any(pool["id"] == pool_spare and pool["members"][0]["proxy_id"] == proxy_ids[2]
                       for pool in agent.call("proxyPools.list"))

            # Two real browsers reserve separate members in the same named pool.
            for profile_id in profiles:
                started = agent.call("profile.launch", {"id": profile_id, "cdp": False})
                assert started.get("pid"), "Pool-assigned Chromium did not start"
            pool = next(p for p in agent.call("proxyPools.list") if p["id"] == pool_a)
            active = [member for member in pool["members"] if member["lease_state"] == "active"]
            assert {member["proxy_id"] for member in active} == set(proxy_ids[:2])
            assert {member["lease_profile_id"] for member in active} == set(profiles)
            coded_error(agent, "profile.launch", {"id": exhausted_profile, "cdp": False}, "pool.exhausted")
            agent.call("profile.stop", {"id": profiles[0]})
            pool = next(p for p in agent.call("proxyPools.list") if p["id"] == pool_a)
            first = next(m for m in pool["members"] if m["proxy_id"] == proxy_ids[0])
            assert first["lease_state"] is None, "normal profile stop did not release its endpoint"
            agent.call("profile.stop", {"id": profiles[1]})
            print("PROXY_POOL_RUNTIME: PASS (real Chromium start, atomic disjoint leases, exhaustion, stop release)")

            # Crash the manager while a fixture browser remains live. Startup
            # must preserve its lease until the operator confirms closure.
            recovery_started = agent.call("profile.launch", {"id": recovery_profile, "cdp": False})
            recovery_pid = recovery_started["pid"]
            agent.stop()
            agent.start()
            pool = next(p for p in agent.call("proxyPools.list") if p["id"] == pool_recovery)
            assert pool["members"][0]["lease_state"] == "recovery_required"
            coded_error(agent, "proxyPools.recoverLease", {
                "id": pool["members"][0]["lease_id"], "confirm_closed": False,
            }, "pool.confirmCloseRequired")
            close_tree = subprocess.run(["taskkill", "/PID", str(recovery_pid), "/T", "/F"],
                                        capture_output=True, text=True, timeout=10)
            assert close_tree.returncode == 0, f"Could not close the isolated recovery browser: {close_tree.stderr}"
            recovery_pid = None
            print("PROXY_POOL_RECOVERY: PASS (real manager restart keeps lease; fixture browser explicitly closed)")

            if not args.desktop:
                print("PROXY_POOL_NATIVE_UI: SKIP (no packaged desktop path supplied)")
                return
            endpoint = "127.0.0.1:9332"
            with socket.socket() as probe:
                probe.bind(("127.0.0.1", 9332))
            env = {
                **agent.env,
                "FURY_AGENT": str(args.agent.resolve()),
                "APPDATA": str(home / "roaming"),
                "LOCALAPPDATA": str(home / "local"),
                "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS": "--remote-debugging-port=9332",
                "WEBVIEW2_USER_DATA_FOLDER": str(home / "webview"),
            }
            log = (home / "desktop.log").open("ab")
            app = subprocess.Popen([str(args.desktop.resolve())], env=env, stdout=log, stderr=log,
                                   creationflags=subprocess.CREATE_NO_WINDOW)
            deadline = time.monotonic() + 25
            while time.monotonic() < deadline:
                assert app.poll() is None, "Fixture Fury manager exited before WebView readiness"
                try:
                    with urllib.request.urlopen(f"http://{endpoint}/json/version", timeout=1):
                        break
                except OSError:
                    time.sleep(.2)
            else:
                raise AssertionError("Native proxy pool WebView did not become ready")
            ui_helpers["window_size"](app.pid, 1280, 800)
            result = subprocess.run(
                ["node", str(Path(__file__).with_name("verify-proxy-pools-ui.mjs")), f"http://{endpoint}",
                 pool_a, batch_profiles[0], batch_profiles[1], editor_profile,
                 "Pool recovery profile"],
                timeout=140,
            )
            assert result.returncode == 0, "Native proxy pool UI journey must pass"
            print("PROXY_POOL_NATIVE_UI: PASS (pool order, create/import, profile edit, batch review, recovery confirmation, keyboard, dark/light, 900x560)")
        finally:
            if app and app.poll() is None:
                with contextlib.suppress(Exception):
                    subprocess.run([shutil.which("pwsh") or "powershell", "-NoProfile", "-Command",
                                    f"(Get-Process -Id {app.pid}).CloseMainWindow() | Out-Null"],
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                   creationflags=subprocess.CREATE_NO_WINDOW, timeout=5)
                try:
                    app.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    app.terminate()
                    app.wait(timeout=5)
            if recovery_pid is not None:
                with contextlib.suppress(Exception):
                    subprocess.run(["taskkill", "/PID", str(recovery_pid), "/T", "/F"],
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                   creationflags=subprocess.CREATE_NO_WINDOW, timeout=10)
            if log:
                log.close()
            agent.stop()
            target_handle.close()
            logs = (home / "runtime.log").read_text(errors="replace")
            assert "fixture-password" not in logs


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--agent", type=Path, required=True)
    parser.add_argument("--core-archive", type=Path, required=True)
    parser.add_argument("--desktop", type=Path, required=True)
    run(parser.parse_args())
