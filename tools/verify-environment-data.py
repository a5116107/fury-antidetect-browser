#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""EW01: qualify installed engines against disposable, loopback-only site data.

No Fury Agent, personal profile, OS proxy, download or provider is involved.
Run with --chromium PATH --gecko PATH, or --gecko PATH --cookie-extension.
Evidence defaults to dist-win; qualification never enables production features.
"""
import argparse
import contextlib
import hashlib
import http.server
import json
import os
from pathlib import Path
import queue
import runpy
import secrets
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


def qualify_cookie_extension(args):
    """Independent native API evidence; not a production helper or UI proof."""
    report = {"task": "EW01/EW05-08", "status": "running", "limits": [
        "Disposable headless profile only; not the production Agent adapter.",
        "Direct loopback callback; the managed proxy route is not qualified.",
        "Private-window grants, team authority and native UI are not qualified.",
    ]}
    nonce = secrets.token_urlsafe(32)
    replies = queue.Queue(maxsize=1)
    wire_cookies = queue.Queue(maxsize=1)

    class Callback(http.server.BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_GET(self):
            reading = self.path == "/" + nonce + "/read"
            if self.path != "/" + nonce and not reading:
                self.send_error(404)
                return
            if reading:
                pairs = {}
                for item in self.headers.get("Cookie", "").split(";"):
                    name, separator, value = item.strip().partition("=")
                    if separator and name in ("raw_octets", "roundtrip_octets"):
                        pairs[name] = value.encode("latin-1")
                wire_cookies.put_nowait(pairs)
            body = b"<!doctype html><title>Owned Cookie byte fixture</title>"
            self.send_response(200)
            self.send_header("Content-Type", "text/html")
            self.send_header("Content-Length", str(len(body)))
            if not reading:
                self.send_header("Set-Cookie", "raw_octets=" + bytes([128, 129, 254, 255]).decode("latin-1") + "; Max-Age=3600; Path=/; HttpOnly")
            self.end_headers()
            self.wfile.write(body)

        def do_POST(self):
            self.connection.settimeout(3)
            if self.path != "/" + nonce:
                self.send_error(404)
                return
            try:
                length = int(self.headers.get("Content-Length", "0"))
                if not 0 < length <= 2 * 1024 * 1024:
                    self.send_error(413)
                    return
                payload = json.loads(self.rfile.read(length))
                if not isinstance(payload, dict):
                    self.send_error(400)
                    return
                replies.put_nowait(payload)
            except (ValueError, queue.Full):
                self.send_error(400)
                return
            self.send_response(200)
            self.send_header("Content-Length", "2")
            self.end_headers()
            self.wfile.write(b"{}")

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Callback)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    root = None
    try:
        with helpers["fixture_home"]("fury-gecko-cookie-qualification-") as directory:
            root = Path(directory)
            extension = root / "extension"
            extension.mkdir()
            manifest = {"manifest_version": 2, "name": "Fury Cookie API qualification", "version": "1.0",
                        "browser_specific_settings": {"gecko": {"id": "fury-cookie-qualification@local.invalid"}},
                        "permissions": ["cookies", "*://*.fixture.invalid/*", "http://127.0.0.1/*"],
                        "background": {"scripts": ["background.js"], "persistent": True}}
            (extension / "manifest.json").write_text(json.dumps(manifest), encoding="utf-8")
            script = r"""(async()=>{
              const out={};let phase='enumerate stores';
              try {
                const stores=new Set([
                  'firefox-default',
                  ...(await browser.cookies.getAllCookieStores()).map(s=>s.id)
                ]);
                const all=async()=>(await Promise.all([...stores].map(storeId=>
                  browser.cookies.getAll({storeId,firstPartyDomain:null,partitionKey:{}})))).flat();
                phase='read inactive containers';out.before=await all();
                const base={url:'https://cookie.fixture.invalid/',path:'/',secure:true,
                  sameSite:'no_restriction',expirationDate:Math.floor(Date.now()/1000)+3600};
                const partition=bit=>({topLevelSite:'https://fixture.invalid',hasCrossSiteAncestor:bit});
                phase='same-site ancestor set';
                for(const bit of [false,true])await browser.cookies.set({...base,name:'ancestor',
                  value:bit?'ancestor-true':'ancestor-false',partitionKey:partition(bit)});
                out.ancestors=(await all()).filter(c=>c.name==='ancestor');
                phase='same-site ancestor delete';
                await browser.cookies.remove({url:base.url,name:'ancestor',partitionKey:partition(false)});
                out.ancestorRemaining=(await all()).filter(c=>c.name==='ancestor');
                phase='first-party domain set';
                for(const firstPartyDomain of ['first-a.invalid','first-b.invalid'])
                  await browser.cookies.set({...base,name:'fpi',value:firstPartyDomain,firstPartyDomain});
                out.fpi=(await all()).filter(c=>c.name==='fpi');
                phase='combined first-party and top-level partition rejection';
                const snapshot=async()=>(await all()).map(c=>JSON.stringify(c)).sort();
                const prior=await snapshot();
                out.combined=[];
                for(const bit of [false,true]){
                  let reason='accepted';
                  try {
                    await browser.cookies.set({...base,name:'fpi',value:'combined',
                      firstPartyDomain:'first-b.invalid',partitionKey:partition(bit)});
                  } catch(error) {
                    reason=error.message==="Partitioned cookies cannot have a 'firstPartyDomain' attribute."
                      ?'incompatible_attributes':'unexpected_rejection';
                  }
                  const after=await snapshot();
                  out.combined.push({bit,reason,unchanged:prior.length===after.length&&prior.every((c,i)=>c===after[i])});
                }
                phase='first-party domain delete';
                await browser.cookies.remove({url:base.url,name:'fpi',firstPartyDomain:'first-a.invalid'});
                out.fpiRemaining=(await all()).filter(c=>c.name==='fpi');
                phase='field fidelity';
                await browser.cookies.set({...base,name:'fields',value:'field-value',path:'/scope',
                  httpOnly:true,sameSite:'lax'});
                await browser.cookies.set({...base,name:'domain',value:'domain-value',domain:'.fixture.invalid'});
                out.fields=(await all()).filter(c=>c.name==='fields'||c.name==='domain');
                phase='opaque byte write';
                const opaque=out.before.find(c=>c.name==='raw_octets');
                if(!opaque)throw Error('Independent HTTP byte seed missing');
                await browser.cookies.set({url:CALLBACK,name:'roundtrip_octets',value:opaque.value,
                  path:'/',httpOnly:true,expirationDate:Math.floor(Date.now()/1000)+3600});
                out.after=await all();
              } catch(error) { out.error={phase,name:error.name,message:String(error.message).slice(0,200)}; }
              await fetch(CALLBACK,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(out)});
            })();"""
            address = f"http://127.0.0.1:{server.server_address[1]}/{nonce}"
            (extension / "background.js").write_text(script.replace("CALLBACK", json.dumps(address)), encoding="utf-8")
            with args.gecko.open("rb") as binary:
                report["executable_sha256"] = hashlib.file_digest(binary, "sha256").hexdigest()
            with Browser("gecko", args.gecko.resolve(), root) as browser:
                report["version"] = browser.version
                browser.page(address)
                browser.page(address + "/read")
                baseline_wire = wire_cookies.get(timeout=5)
                assert baseline_wire.get("raw_octets"), "Independent HTTP seed is absent on the baseline wire"
                report["seed_wire"] = {"bytes": len(baseline_wire["raw_octets"]), "sha256": hashlib.sha256(baseline_wire["raw_octets"]).hexdigest()}
                report["seed_normalized_by_engine"] = baseline_wire["raw_octets"] != bytes([128, 129, 254, 255])
                if report["seed_normalized_by_engine"]:
                    report["limits"].append("Engine normalizes the four HTTP input octets before observation; replay proves the observed native representation, not arbitrary raw-octet import.")
                user = browser.wire.call("browser.createUserContext")["userContext"]
                for context in ["default", user]:
                    for index, origin in enumerate([None, "https://top-a.invalid", "https://top-b.invalid"]):
                        partition = {"type": "storageKey", "userContext": context}
                        if origin:
                            partition["sourceOrigin"] = origin
                        browser.wire.call("storage.setCookie", {"cookie": {
                            "name": "identity", "value": {"type": "string", "value": context + str(index)},
                            "domain": "cookie.fixture.invalid", "path": "/", "secure": True,
                            "sameSite": "none", "expiry": int(time.time()) + 3600}, "partition": partition})
                browser.wire.call("storage.setCookie", {"cookie": {
                    "name": "seed_bytes", "value": {"type": "base64", "value": "gIH+/w=="},
                    "domain": "cookie.fixture.invalid", "path": "/", "secure": True,
                    "sameSite": "none", "expiry": int(time.time()) + 3600}})
                original_tree = browser.wire.call("browsingContext.getTree")
                # getAllCookieStores enumerates only containers with tabs.
                # The pinned native contextualIdentities.query also rejects
                # BiDi-created identities with missing icon metadata. Cover
                # every actual user context using owned background blanks;
                # neither guessing store IDs nor dropping inactive contexts.
                contexts = browser.wire.call("browser.getUserContexts")["userContexts"]
                owned_tabs = [browser.wire.call("browsingContext.create", {
                    "type": "tab", "background": True, "userContext": item["userContext"]})["context"] for item in contexts]
                addon = browser.wire.call("webExtension.install", {
                    "extensionData": {"type": "path", "path": str(extension)}})["extension"]
                try:
                    result = replies.get(timeout=25)
                    if result.get("error"):
                        report["native_rejection"] = result["error"]
                    assert not result.get("error"), "Native Cookie API rejected the legal qualification matrix"
                finally:
                    with contextlib.suppress(Exception):
                        browser.wire.call("webExtension.uninstall", {"extension": addon})
                    for tab in owned_tabs:
                        browser.wire.call("browsingContext.close", {"context": tab})
                assert browser.wire.call("browsingContext.getTree") == original_tree, "Owned container discovery changed an existing page"
                identities = [c for c in result["before"] if c["name"] == "identity"]
                report["inactive_container_rows"] = len(identities)
                assert len(identities) == 6, "Inactive-container provenance is incomplete"
                assert len({c["storeId"] for c in identities}) == 2, "Distinct containers were flattened"
                assert len(result["ancestors"]) == 2, "Same-site ancestor identities were flattened"
                remaining = result["ancestorRemaining"]
                assert len(remaining) == 1 and remaining[0]["partitionKey"]["hasCrossSiteAncestor"] is True, "Exact ancestor deletion changed its peer"
                assert len(result["fpi"]) == 2 and len(result["fpiRemaining"]) == 1, "First-party-domain identities were flattened"
                assert result["fpiRemaining"][0]["firstPartyDomain"] == "first-b.invalid", "First-party-domain peer was changed"
                report["combined_partition"] = result["combined"]
                assert result["combined"] == [
                    {"bit": bit, "reason": "incompatible_attributes", "unchanged": True} for bit in (False, True)
                ], "Combined partition behavior changed. Review the pinned native API and all affected peers."
                report["limits"].append("The native setter rejects firstPartyDomain plus partitionKey with either ancestor bit. Combined records remain read-only.")
                fields = {c["name"]: c for c in result["fields"]}
                assert fields["fields"]["hostOnly"] and fields["fields"]["httpOnly"] and fields["fields"]["secure"], "Native flags were lost"
                assert fields["fields"]["path"] == "/scope" and fields["fields"]["sameSite"] == "lax", "Native path/SameSite were lost"
                assert not fields["domain"]["hostOnly"] and fields["domain"]["domain"] == ".fixture.invalid", "Shared-domain identity was lost"
                current = [c for c in result["after"] if c["name"] == "identity"]
                assert current == identities, "An unrelated Cookie peer changed"
                browser.page(address + "/read")
                actual_wire = wire_cookies.get(timeout=5)
                report["value_wire"] = {name: {"bytes": len(value), "sha256": hashlib.sha256(value).hexdigest()} for name, value in actual_wire.items()}
                assert actual_wire.get("raw_octets") == baseline_wire["raw_octets"], "The unrelated HTTP Cookie seed changed during replay"
                lossless = actual_wire.get("roundtrip_octets") == actual_wire["raw_octets"]
                profile = browser.profile
            with contextlib.closing(sqlite3.connect(f"file:{(profile / 'cookies.sqlite').as_posix()}?mode=ro", uri=True)) as db:
                db.text_factory = bytes
                persisted = db.execute("SELECT name,value,originAttributes FROM moz_cookies WHERE name IN ('seed_bytes','raw_octets','roundtrip_octets','ancestor','identity','fpi')").fetchall()
            values = {name: value for name, value, _ in persisted if name in (b"seed_bytes", b"raw_octets", b"roundtrip_octets")}
            report["persisted_values"] = {name.decode("ascii"): {"bytes": len(value), "sha256": hashlib.sha256(value).hexdigest()} for name, value in values.items()}
            assert values.get(b"roundtrip_octets") == values.get(b"raw_octets"), "Native roundtrip differs from the independent seed's persisted representation"
            report["persisted_values"]["native_roundtrip_matches"] = lossless
            assert len([row for row in persisted if row[0] == b"identity"]) == 6, "Container/partition persistence differs"
            assert [value for name, value, _ in persisted if name == b"fpi"] == [b"first-b.invalid"], "Combined write changed the persisted first-party peer"
            print("GECKO_COMBINED_PARTITION_GUARD: PASS (both ancestor bits rejected, native snapshot unchanged, persisted peer intact)", flush=True)
            report["checks"] = ["inactive containers", "top-level sites", "same-site ancestor bits", "first-party domains",
                                "combined partition rejection and unchanged peers",
                                "precise deletion and peer retention", "field fidelity", "independent HTTP byte seed and normal-close SQLite readback"]
            report["status"] = "qualified_candidate_only" if lossless else "identity_qualified_bytes_not_lossless"
            if not lossless:
                report["limits"].append("Native string Cookie API changes opaque high bytes on replay; full lossless import/export remains blocked.")
            print("GECKO_COOKIE_EXTENSION_IDENTITY: PASS (inactive containers, native partition/ancestor/FPI identities, exact deletes, fields, peers retained)", flush=True)
            print("GECKO_COOKIE_EXTENSION_VALUE_ROUNDTRIP: " + ("PASS (observed native representation; independent HTTP/SQLite baseline retained)" if lossless else "NOT_LOSSLESS (native replay differs; production guard retained)"), flush=True)
    except BaseException as error:
        report["status"] = "not_qualified"
        report["failure"] = {"type": type(error).__name__, "assertion": str(error)[:200]}
        raise
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=3)
        report["scratch_reclaimed"] = root is not None and not root.exists() and not thread.is_alive()
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
        assert report["scratch_reclaimed"], "Qualification-owned browser/profile/socket/thread remained"
        print("GECKO_COOKIE_EXTENSION_CLEANUP: PASS (temporary extension/browser/socket/profile reclaimed)", flush=True)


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
    parser.add_argument("--chromium", type=Path)
    parser.add_argument("--gecko", type=Path, required=True)
    parser.add_argument("--cookie-extension", action="store_true", help="Qualify full native Cookie identity in a disposable profile; no production feature is enabled")
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    if not args.cookie_extension and args.chromium is None:
        parser.error("--chromium is required for the original full EW01 matrix")
    args.output = args.output or HERE.parent / (f"dist-win/gecko-cookie-extension-{os.name}.json" if args.cookie_extension else "dist-win/environment-capabilities.json")
    (qualify_cookie_extension if args.cookie_extension else run)(args)
