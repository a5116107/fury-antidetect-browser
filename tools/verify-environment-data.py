#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""EW01: qualify installed engines against disposable, loopback-only site data.

No Fury Agent, personal profile, OS proxy, download or provider is involved.
Run with --chromium PATH --gecko PATH. Evidence defaults to dist-win.
"""
import argparse
import contextlib
import hashlib
import http.server
import json
import os
from pathlib import Path
import runpy
import socket
import sqlite3
import subprocess
import threading
import time
import urllib.request

import psutil
import websocket

HERE = Path(__file__).resolve().parent
helpers = runpy.run_path(str(HERE / "verify-front-proxy.py"))
opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))


class ProtocolError(RuntimeError):
    pass


class Wire:
    def __init__(self, endpoint):
        self.socket = websocket.create_connection(endpoint, timeout=10, suppress_origin=True)
        self.next = 0

    def call(self, method, params=None, session=None):
        self.next += 1
        request = dict(id=self.next, method=method, params=params or {})
        if session:
            request["sessionId"] = session
        self.socket.send(json.dumps(request))
        deadline = time.monotonic() + 12
        while time.monotonic() < deadline:
            response = json.loads(self.socket.recv())
            if response.get("id") != self.next:
                continue
            if "error" in response:
                # Only synthetic data is used, and no cookie values enter evidence.
                error = response["error"]
                code = error.get("code") if isinstance(error, dict) else error
                detail = error.get("message", "") if isinstance(error, dict) else response.get("message", "")
                raise ProtocolError(f"{method}: {code} {detail}")
            return response.get("result", {})
        raise TimeoutError(method)

    def close(self):
        self.socket.close()


def wait(check, description, timeout=20):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        result = check()
        if result:
            return result
        time.sleep(.1)
    raise AssertionError(description)


@contextlib.contextmanager
def site():
    counts = {}
    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_GET(self):
            key = (self.headers["Host"], self.path)
            counts[key] = counts.get(key, 0) + 1
            if self.path == "/asset":
                body, kind = b"cache-fixture", "text/plain"
            elif self.path == "/sw.js":
                body, kind = b"self.addEventListener('install',e=>self.skipWaiting());", "text/javascript"
            else:
                body, kind = b'<!doctype html><meta charset="utf-8"><title>EW isolated site</title><h1>EW site</h1>', "text/html"
            self.send_response(200)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Cache-Control", "max-age=3600" if self.path == "/asset" else "no-store")
            self.end_headers()
            with contextlib.suppress(ConnectionError):
                self.wfile.write(body)
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield server.server_address[1], counts
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=3)


class Browser:
    def __init__(self, kind, exe, home):
        self.kind, self.exe, self.home = kind, exe, home
        self.profile = home / "profile"
        self.profile.mkdir()
        self.process = self.wire = self.log = None
        self.version = None

    def __enter__(self):
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            port = s.getsockname()[1]
        env = {k: v for k, v in os.environ.items() if not k.startswith(("CAMOU_CONFIG", "CAMOU_PREFS"))}
        self.log = (self.home / "browser.log").open("wb")
        if self.kind == "chromium":
            args = ["--headless=new", f"--user-data-dir={self.profile}", f"--remote-debugging-port={port}",
                    "--no-first-run", "--no-default-browser-check", "--no-proxy-server",
                    "--disable-background-networking", "--disable-component-update", "about:blank"]
        else:
            env["CAMOU_PREFS_1"] = json.dumps({"network.proxy.type": 0, "browser.shell.checkDefaultBrowser": False,
                                               "browser.startup.page": 0})
            args = ["-no-remote", "-new-instance", "-profile", str(self.profile), "-headless",
                    "--remote-debugging-port", str(port), "about:blank"]
            if os.name == "nt":
                args.insert(0, "-wait-for-browser")
        try:
            self.process = subprocess.Popen([str(self.exe), *args], env=env, stdout=self.log, stderr=self.log,
                                            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
            def ready():
                assert self.process.poll() is None, f"{self.kind} exits before endpoint readiness"
                try:
                    if self.kind == "chromium":
                        with opener.open(f"http://127.0.0.1:{port}/json/version", timeout=.5) as r:
                            return json.load(r)["webSocketDebuggerUrl"]
                    # Firefox's endpoint upgrades /session; no fake /json CDP endpoint.
                    with socket.create_connection(("127.0.0.1", port), timeout=.3):
                        return f"ws://127.0.0.1:{port}/session"
                except OSError:
                    return None
            self.wire = Wire(wait(ready, f"{self.kind} endpoint ready"))
            if self.kind == "chromium":
                self.version = self.wire.call("Browser.getVersion")["product"]
            else:
                self.version = self.wire.call("session.new", {"capabilities": {"alwaysMatch": {}}})["capabilities"]["browserVersion"]
            return self
        except BaseException:
            self.__exit__(None, None, None)
            raise

    def __exit__(self, *_):
        if self.process:
            # Capture real descendants while the owned parent still exists.
            try:
                owned = psutil.Process(self.process.pid).children(recursive=True)
            except psutil.NoSuchProcess:
                owned = []
            if self.wire:
                with contextlib.suppress(Exception):
                    self.wire.call("Browser.close" if self.kind == "chromium" else "browser.close")
                self.wire.close()
            try:
                self.process.wait(timeout=8)
            except subprocess.TimeoutExpired:
                self.process.terminate()
                self.process.wait(timeout=5)
            _, alive = psutil.wait_procs(owned, timeout=5)
            for child in alive:
                # psutil's Process guards PID reuse using creation identity.
                if child.is_running():
                    child.terminate()
            _, alive = psutil.wait_procs(alive, timeout=5)
            assert not alive, f"{self.kind} owned browser descendants remain"
        if self.log:
            self.log.close()

    def page(self, url):
        if self.kind == "chromium":
            target = self.wire.call("Target.createTarget", {"url": url})["targetId"]
            session = self.wire.call("Target.attachToTarget", {"targetId": target, "flatten": True})["sessionId"]
            self.wire.call("Runtime.enable", session=session)
            wait(lambda: self.evaluate(session, f"document.readyState==='complete' && location.href==={json.dumps(url)}"), "Chromium fixture ready")
            return session, target
        context = self.wire.call("browsingContext.create", {"type": "tab"})["context"]
        self.wire.call("browsingContext.navigate", {"context": context, "url": url, "wait": "complete"})
        return context, context

    def evaluate(self, page, expression):
        if self.kind == "chromium":
            result = self.wire.call("Runtime.evaluate", {"expression": expression, "awaitPromise": True,
                                                         "returnByValue": True}, session=page)
            assert "exceptionDetails" not in result, "Fixture script raised"
            return result.get("result", {}).get("value")
        result = self.wire.call("script.evaluate", {"expression": expression, "target": {"context": page},
                                                   "awaitPromise": True})
        assert result["type"] == "success", "Fixture script raised"
        value = result["result"]
        return value.get("value")

    def cookies(self):
        if self.kind == "chromium":
            return self.wire.call("Storage.getCookies")["cookies"]
        return self.wire.call("storage.getCookies")["cookies"]


def cookie_probe(browser):
    wire = browser.wire
    a = dict(name="identity", value="fixture-A", domain="localhost", path="/")
    nested = {**a, "path": "/scope", "value": "fixture-nested"}
    b = {**a, "domain": "127.0.0.1", "value": "fixture-B"}
    if browser.kind == "chromium":
        wire.call("Storage.setCookies", {"cookies": [a, nested, b]})
        session = browser.page("about:blank")[0]
        wire.call("Network.deleteCookies", {k: a[k] for k in ("name", "domain", "path")}, session=session)
    else:
        for c in (a, nested, b):
            wire.call("storage.setCookie", {"cookie": {**c, "value": {"type": "string", "value": c["value"]}}})
        wire.call("storage.deleteCookies", {"filter": {k: a[k] for k in ("name", "domain", "path")}})
    keys = {(c["name"], c["domain"], c["path"]) for c in browser.cookies()}
    assert ("identity", "localhost", "/") not in keys
    assert ("identity", "localhost", "/scope") in keys
    assert ("identity", "127.0.0.1", "/") in keys
    result = {"exact_delete": "verified", "same_name_other_path": "preserved", "other_host": "preserved"}
    if browser.kind == "chromium":
        partitions = [{"topLevelSite": f"https://top-{key}.invalid", "hasCrossSiteAncestor": False} for key in "ab"]
        cookies = [dict(name="partitioned", value=f"fixture-{index}", domain="cookie.fixture.invalid", path="/",
                        secure=True, sameSite="None", partitionKey=p) for index, p in enumerate(partitions)]
        wire.call("Storage.setCookies", {"cookies": cookies})
        wire.call("Network.deleteCookies", {"name": "partitioned", "domain": "cookie.fixture.invalid",
                                            "path": "/", "partitionKey": partitions[0]}, session=session)
        remaining = [c for c in browser.cookies() if c["name"] == "partitioned"]
        assert len(remaining) == 1 and remaining[0]["partitionKey"] == partitions[1]
        result["partition_delete"] = "verified_CHIPS_topLevelSite"
    else:
        contexts = [wire.call("browser.createUserContext")["userContext"] for _ in range(2)]
        for index, user in enumerate(contexts):
            wire.call("storage.setCookie", {"cookie": {**a, "value": {"type": "string", "value": f"fixture-{index}"}},
                                            "partition": {"type": "storageKey", "userContext": user}})
        wire.call("storage.deleteCookies", {"filter": {k: a[k] for k in ("name", "domain", "path")},
                                            "partition": {"type": "storageKey", "userContext": contexts[0]}})
        for index, user in enumerate(contexts):
            observed = wire.call("storage.getCookies", {"partition": {"type": "storageKey", "userContext": user}})["cookies"]
            assert bool(observed) == bool(index)
        result["partition_delete"] = "verified_userContext_only"
        result["CHIPS_topLevelSite"] = "not_yet_qualified"
    return result


SEED = """(async()=>{
 localStorage.setItem('ew','keep'); document.cookie='from_page=keep; Max-Age=3600; Path=/';
 const c=await caches.open('ew'); await c.put('/cached',new Response('keep'));
 await new Promise((resolve,reject)=>{const r=indexedDB.open('ew',1);
 r.onupgradeneeded=()=>r.result.createObjectStore('items');
 r.onsuccess=()=>{r.result.close();resolve()};r.onerror=()=>reject(r.error)});
 await fetch('/asset',{cache:'force-cache'}).then(r=>r.text());
 return true;
})()"""
READ = """(async()=>JSON.stringify({local:localStorage.getItem('ew'),
 cache:await caches.has('ew'), db:(await indexedDB.databases()).some(d=>d.name==='ew'),
 cookie:document.cookie.includes('from_page=keep')}))()"""


def storage_probe(browser, port, counts):
    origins = [f"http://127.0.0.1:{port}", f"http://localhost:{port}"]
    pages = [browser.page(o + "/visit")[0] for o in origins]
    for page in pages:
        assert browser.evaluate(page, SEED)
    before = [json.loads(browser.evaluate(p, READ)) for p in pages]
    assert all(x == {"local": "keep", "cache": True, "db": True, "cookie": True} for x in before)
    hits = dict(counts)
    for page in pages:
        assert browser.evaluate(page, "(async()=>{await fetch('/asset',{cache:'force-cache'});return true})()")
    assert counts == hits, "Both origins really use HTTP cache before testing deletion"
    if browser.kind == "chromium":
        browser.wire.call("Storage.clearDataForOrigin", {"origin": origins[0], "storageTypes": "cache_storage,local_storage,indexeddb"}, session=pages[0])
        after = [json.loads(browser.evaluate(p, READ)) for p in pages]
        assert after[0] == {"local": None, "cache": False, "db": False, "cookie": True}
        assert after[1] == before[1]
        # This deliberately proves the boundary, not a product site-cache implementation.
        for page in pages:
            browser.evaluate(page, "(async()=>{await fetch('/asset',{cache:'force-cache'});return true})()")
        assert counts == hits, "Storage origin cleanup does not clear HTTP cache"
        browser.wire.call("Network.clearBrowserCache", session=pages[0])
        for page in pages:
            browser.evaluate(page, "(async()=>{await fetch('/asset',{cache:'force-cache'});return true})()")
        assert all(counts[(o.split("//")[1], "/asset")] > hits[(o.split("//")[1], "/asset")] for o in origins)
        scope = "verified_global_only_no_site_filter"
        storage = "verified_origin_localStorage_IndexedDB_CacheStorage"
    else:
        try:
            browser.wire.call("Storage.clearDataForOrigin", {"origin": origins[0], "storageTypes": "cache_storage"})
        except ProtocolError:
            storage = "CDP_unsupported_use_separate_adapter"
        else:
            raise AssertionError("Unexpected CDP acceptance on real BiDi")
        browser.wire.call("network.setCacheBehavior", {"cacheBehavior": "bypass", "contexts": [pages[0]]})
        browser.evaluate(pages[0], "(async()=>{await fetch('/asset');return true})()")
        browser.wire.call("network.setCacheBehavior", {"cacheBehavior": "default", "contexts": [pages[0]]})
        scope = "bypass_is_not_deletion_site_cache_unqualified"
    try:
        if browser.kind == "chromium":
            window = browser.wire.call("Browser.getWindowForTarget", {"targetId": browser.page(origins[0] + "/window")[1]})
            assert isinstance(window["windowId"], int)
        else:
            assert browser.wire.call("browser.getClientWindows")["clientWindows"]
        windows = "protocol_window_discovery_only_OS_focus_unqualified_headless"
    except ProtocolError:
        windows = "protocol_window_discovery_unsupported_OS_focus_unqualified"
    return {"storage": storage, "http_cache": scope, "window": windows}


def history_probe(kind, profile):
    path = profile / ("Default/History" if kind == "chromium" else "places.sqlite")
    assert path.exists(), f"{kind} real history database exists"
    with contextlib.closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True, timeout=1)) as db:
        table, column = ("urls", "url") if kind == "chromium" else ("moz_places", "url")
        count = db.execute(f"SELECT count(*) FROM {table} WHERE {column} LIKE 'http://%/visit'").fetchone()[0]
    assert count >= 2, "Actual visited origins persist in engine history"
    return {"retained_native_history": "verified_after_normal_close", "observed_origin_rows": count,
            "active_WAL_complete_pagination": "not_yet_qualified"}


def run(args):
    report = {"task": "EW01", "engines": {}, "limits": [
        "Engine qualification, not production UI/API/Agent integration.",
        "No site-scoped HTTP-cache implementation proven.",
        "Headless discovery does not prove OS focus; graphical Windows/Linux remains EW19.",
        "Full third-party partition, SW, active-WAL history and persistence matrix remains downstream."
    ]}
    try:
        with helpers["fixture_home"]("fury-ew-capabilities-") as name, site() as (port, counts):
            root = Path(name)
            for kind, exe in (("chromium", args.chromium), ("gecko", args.gecko)):
                home = root / kind
                home.mkdir()
                with exe.open("rb") as binary:
                    digest = hashlib.file_digest(binary, "sha256").hexdigest()
                with Browser(kind, exe.resolve(), home) as browser:
                    result = {"version": browser.version,
                              "executable_sha256": digest,
                              "cookie": cookie_probe(browser),
                              **storage_probe(browser, port, counts)}
                    profile = browser.profile
                result["history"] = history_probe(kind, profile)
                report["engines"][kind] = result
                print(f"EW01_{kind.upper()}: PASS " + json.dumps(result, ensure_ascii=False), flush=True)
        assert not root.exists(), "Owned fixture reclaimed after browser exit"
        report["scratch_reclaimed"] = True
        report["status"] = "qualified_with_explicit_limits"
        print("EW01_CLEANUP: PASS (owned browsers, sockets, loopback server and profile scratch reclaimed)", flush=True)
    except BaseException as error:
        report["status"] = "failed"
        report["error_type"] = type(error).__name__
        raise
    finally:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--chromium", type=Path, required=True)
    parser.add_argument("--gecko", type=Path, required=True)
    parser.add_argument("--output", type=Path, default=HERE.parent / "dist-win/environment-capabilities.json")
    run(parser.parse_args())
