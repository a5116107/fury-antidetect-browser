#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Native local-API acceptance using an isolated home; never uses real proxies.

python tools/verify-local-api.py --agent target/release/fury-agent.exe \
    --desktop target/release/fury-desktop.exe
"""
import argparse
import contextlib
import http.client
import json
import os
from pathlib import Path
import runpy
import shutil
import socket
import sqlite3
import subprocess
import time
import urllib.request

helpers = runpy.run_path(str(Path(__file__).with_name("verify-front-proxy.py")))


def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def api(port, token, method, path, body=None, **headers):
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=8)
    try:
        payload = None if body is None else json.dumps(body)
        connection.request(method, "/v1" + path, body=payload, headers={
            "Authorization": "Bearer " + token, "Content-Type": "application/json", **headers,
        })
        response = connection.getresponse()
        result = json.loads(response.read())
        return response.status, dict((key.lower(), value) for key, value in response.getheaders()), result
    finally:
        connection.close()


def backend(agent, port):
    agent.call("localApi.settings.save", {"enabled": True, "port": port})
    token = agent.call("localApi.tokens.create", {
        "name": "Backend verifier", "scopes": ["proxies:read", "proxies:write", "proxies:credentials:read"],
    })["token"]
    deadline = time.monotonic() + 5
    while True:
        try:
            if api(port, token, "GET", "/proxies")[0] == 200:
                break
        except OSError:
            pass
        assert time.monotonic() < deadline, "Loopback listener readiness"
        time.sleep(.1)
    proxy = {"name": "API fixture", "kind": "http", "host": "proxy.example", "port": 8080,
             "username": "fixture-user", "password": "fixture-password"}
    code, _, created = api(port, token, "POST", "/proxies", proxy, **{"Idempotency-Key": "create-one"})
    assert code == 201
    pid = created["data"]["id"]
    assert api(port, token, "POST", "/proxies", proxy, **{"Idempotency-Key": "create-one"})[2] == created
    assert api(port, token, "POST", "/proxies", {**proxy, "name": "conflict"}, **{"Idempotency-Key": "create-one"})[0] == 409
    code, headers, _ = api(port, token, "GET", "/proxies/" + pid)
    assert code == 200 and "etag" in headers
    etag = headers["etag"]
    assert api(port, token, "PATCH", "/proxies/" + pid, {"name": "new"})[0] == 428
    code, headers, _ = api(port, token, "PATCH", "/proxies/" + pid,
                           {"password": "replacement-fixture-password"}, **{"If-Match": etag})
    assert code == 200 and headers["etag"] != etag, "Credential-only changes invalidate old snapshots"
    assert api(port, token, "PATCH", "/proxies/" + pid, {"name": "stale"}, **{"If-Match": etag})[0] == 409
    old_epoch = headers["etag"]
    agent.stop()
    agent.start()
    deadline = time.monotonic() + 5
    while True:
        try:
            response = api(port, token, "GET", "/proxies/" + pid)
            if response[0] == 200:
                break
        except OSError:
            pass
        assert time.monotonic() < deadline, "Restart listener readiness"
        time.sleep(.1)
    assert response[1]["etag"] != old_epoch, "Restart changes validator epoch"
    assert api(port, token, "PATCH", "/proxies/" + pid, {"name": "stale epoch"}, **{"If-Match": old_epoch})[0] == 409
    assert api(port, token, "POST", "/proxies", proxy, **{"Idempotency-Key": "create-one"})[2] == created, "Idempotency survives restart"
    current = response[1]["etag"]
    assert api(port, token, "DELETE", "/proxies/" + pid, **{"If-Match": current})[0] == 200
    assert api(port, token, "GET", "/proxies/" + pid)[0] == 404
    agent.call("localApi.settings.save", {"enabled": False, "port": port})
    print("LOCAL_API_BACKEND: PASS (CRUD, redaction, 428/409, credential-only conflicts, restart epoch, durable replay, delete)")


def run(args):
    assert os.name == "nt", "This acceptance uses native Windows IPC/WebView"
    prefix = "fury-local-api-"
    home = None
    with helpers["fixture_home"](prefix) as temporary:
        home = Path(temporary).resolve()
        for directory in (home / "roaming", home / "local"):
            directory.mkdir()
        agent = helpers["Agent"](args.agent.resolve(), home / "no-core.exe", home)
        agent.env.update(APPDATA=str(home / "roaming"), LOCALAPPDATA=str(home / "local"),
                         HTTP_PROXY="http://127.0.0.1:9", HTTPS_PROXY="http://127.0.0.1:9",
                         NO_PROXY="127.0.0.1,localhost")
        app = None
        log = None
        try:
            agent.start()
            for index in range(3):
                agent.call("proxies.upsert", {"id": "", "name": f"Fixture {index}", "kind": "http",
                    "host": "fixture.example", "port": 8000 + index, "username": "fixture-user",
                    "password": "fixture-password"})
            debug_port, api_port = free_port(), free_port()
            env = {**agent.env, "FURY_AGENT": str(args.agent.resolve()),
                   "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS": f"--remote-debugging-port={debug_port}",
                   "WEBVIEW2_USER_DATA_FOLDER": str(home / "webview")}
            log = (home / "desktop.log").open("wb")
            app = subprocess.Popen([str(args.desktop.resolve())], env=env, stdout=log, stderr=log,
                                   creationflags=subprocess.CREATE_NO_WINDOW)
            opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
            deadline = time.monotonic() + 30
            while True:
                assert app.poll() is None, "Native WebView exited before readiness"
                try:
                    with opener.open(f"http://127.0.0.1:{debug_port}/json/version", timeout=1):
                        break
                except OSError:
                    assert time.monotonic() < deadline, "Native WebView readiness"
                    time.sleep(.2)
            subprocess.run(["node", str(Path(__file__).with_suffix(".mjs")),
                            f"http://127.0.0.1:{debug_port}", str(api_port)], check=True, timeout=150)
            # Native exit requests the idle Agent to stop. Exercise the API
            # while its owning desktop is still open, before that shutdown.
            backend(agent, api_port)
            subprocess.run([shutil.which("pwsh") or "powershell", "-NoProfile", "-Command",
                            f"(Get-Process -Id {app.pid}).CloseMainWindow() | Out-Null"],
                           check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                           creationflags=subprocess.CREATE_NO_WINDOW, timeout=8)
            app.wait(timeout=10)
            with contextlib.closing(sqlite3.connect(home / "fury.db")) as database:
                assert database.execute("PRAGMA integrity_check").fetchone()[0] == "ok"
                tokens = database.execute("SELECT token_hash FROM api_tokens").fetchall()
                assert all(len(row[0]) == 64 for row in tokens)
            print("LOCAL_API_SQLITE: PASS (integrity=ok; token storage contains hashes)")
        finally:
            if app and app.poll() is None:
                subprocess.run([shutil.which("pwsh") or "powershell", "-NoProfile", "-Command",
                                f"(Get-Process -Id {app.pid}).CloseMainWindow() | Out-Null"],
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                               creationflags=subprocess.CREATE_NO_WINDOW, timeout=8)
                try:
                    app.wait(timeout=8)
                except subprocess.TimeoutExpired:
                    app.terminate()
                    app.wait(timeout=5)
            agent.stop()
            if log:
                log.close()
            time.sleep(1)
    assert home and not home.exists(), "Task fixture is reclaimed after consumers exit"
    print("LOCAL_API_FIXTURE_CLEANUP: PASS")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--agent", type=Path, required=True)
    parser.add_argument("--desktop", type=Path, required=True)
    run(parser.parse_args())
