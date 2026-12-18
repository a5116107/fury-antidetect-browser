#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""EW04 real managed Cookie lifecycle, using only disposable local fixtures."""
import argparse
import base64
import concurrent.futures
import contextlib
import hashlib
import json
import os
import stat
import subprocess
from pathlib import Path
import runpy
import socket
import time
import uuid

HERE = Path(__file__).resolve().parent
helper = runpy.run_path(str(HERE / "verify-front-proxy.py"))
WS = runpy.run_path(str(HERE.parent / "core/verify/cdp.py"))["WS"]


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def verify_gecko_system_scope(launched, profile_dir):
    wire = WS(launched["ws_endpoint"], timeout=10)
    try:
        wire.call("session.new", {"capabilities": {}})
        pages = wire.call("browsingContext.getTree", {"moz:scope": "content"})["contexts"]
        assert pages and all(not row["url"].startswith("chrome:") and row.get("moz:scope") != "chrome" for row in pages)
        page = pages[0]["context"]
        read = wire.call("script.evaluate", dict(expression="[typeof document.title, typeof globalThis.Services].join(',')", target=dict(context=page), awaitPromise=False))
        assert read["type"] == "success" and read["result"]["value"] == "string,undefined"
        try:
            chrome = wire.call("browsingContext.getTree", {"moz:scope": "chrome"})["contexts"]
        except RuntimeError as error:
            assert str(error).startswith("browsingContext.getTree: unsupported operation"), "Chrome scope is denied by the native permission boundary"
        else:
            # With system access disabled, this native extension is absent and
            # the extra parameter is ignored. Only ordinary contexts may return.
            assert {row["context"] for row in chrome} == {row["context"] for row in pages}, "Inherited system-access opt-in exposed the browser's privileged contexts"
            assert all(not row["url"].startswith("chrome:") and row.get("moz:scope") != "chrome" for row in chrome)
    finally:
        with contextlib.suppress(Exception):
            wire.call("session.end")
        wire.close()
    print("GECKO_SYSTEM_ACCESS_ISOLATION: PASS (inherited opt-in stripped; no native privileged contexts or Services; ordinary content/script access retained)", flush=True)
    port = int((profile_dir / "MarionetteActivePort").read_text(encoding="ascii"))
    assert 0 < port <= 65535
    with socket.create_connection(("127.0.0.1", port), timeout=10) as connection, connection.makefile("rwb", buffering=0) as stream:
        def reply():
            size = bytearray()
            while True:
                byte = stream.read(1)
                assert byte, "Native control closes partial messages"
                if byte == b":":
                    break
                assert byte.isdigit() and len(size) < 6, "Native control length is bounded"
                size.extend(byte)
            count = int(size)
            assert 0 < count <= 65536
            body = bytearray()
            while len(body) < count:
                part = stream.read(count - len(body))
                assert part, "Native control closes partial bodies"
                body.extend(part)
            return json.loads(body)

        sequence = 0

        def command(method, params=None):
            nonlocal sequence
            sequence += 1
            body = json.dumps([0, sequence, method, params or {}]).encode()
            connection.sendall(str(len(body)).encode() + b":" + body)
            row = reply()
            assert isinstance(row, list) and len(row) == 4 and row[:2] == [1, sequence], "Exact native command response"
            return row[2], row[3]

        greeting = reply()
        assert greeting["applicationType"] == "gecko" and greeting["marionetteProtocol"] == 3
        error, session = command("WebDriver:NewSession", {"capabilities": {"alwaysMatch": {"acceptInsecureCerts": False}}})
        assert error is None, "Owned native content session is available"
        try:
            assert Path(session["capabilities"]["moz:profile"]).resolve() == profile_dir.resolve()
            error, title = command("WebDriver:GetTitle")
            assert error is None and isinstance(title["value"], str), "Ordinary native content remains readable"
            error, _ = command("Marionette:SetContext", {"value": "chrome"})
            if error is None:
                error, _ = command("WebDriver:ExecuteScript", {"script": "return typeof globalThis.Services", "args": []})
            assert error and error["error"] == "unsupported operation", "Native control must reject browser-system execution"
        finally:
            error, _ = command("WebDriver:DeleteSession")
            assert error is None, "Release only this native inspection session"
    print("GECKO_NATIVE_CONTROL_SCOPE: PASS (exact owned profile; ordinary content allowed; browser-system execution refused; inspection session released)", flush=True)


def verify_gecko_endpoint(args, agent, home, target, peer, opened):
    """A stale, non-removable marker must never bind a new run to its peer."""
    agent.call("page.navigate", dict(id=peer, url="http://check.invalid/endpoint-peer"))
    before = agent.call("page.read", dict(id=peer))
    cookies = agent.call("profile.cookies.export", dict(id=peer))["cookies"]
    root = home / "profiles" / target
    root.mkdir(parents=True, exist_ok=True)
    marker = root / "WebDriverBiDiServer.json"
    old = (home / "profiles" / peer / marker.name).read_bytes()

    def peer_unchanged():
        read = agent.call("page.read", dict(id=peer))
        assert (read["url"], read["title"]) == (before["url"], before["title"])
        assert agent.call("profile.cookies.export", dict(id=peer))["cookies"] == cookies
        assert peer in agent.call("status")["running"]

    def blocked():
        agent.call("profile.launch", dict(id=target, cdp=True, headless=True),
                   error=True, code="core.browserOperationFailed")
        assert target not in agent.call("status")["running"]
        if os.name == "nt":
            result = subprocess.run(["pwsh", "-NoProfile", "-Command",
                "@(Get-CimInstance Win32_Process | Where-Object {$_.Name -eq 'camoufox.exe' -and $_.CommandLine -and $_.CommandLine.Contains($env:FURY_ENDPOINT_PROFILE)}).Count"],
                env={**os.environ, "FURY_ENDPOINT_PROFILE": str(root)}, capture_output=True,
                text=True, timeout=12, creationflags=subprocess.CREATE_NO_WINDOW)
            assert result.returncode == 0 and result.stdout.strip() == "0", "Failed endpoint cleanup spawns no target browser"
        peer_unchanged()

    marker.mkdir()
    (marker / "keep").write_bytes(b"OWNED ENDPOINT PATH FIXTURE")
    blocked()
    assert (marker / "keep").read_bytes() == b"OWNED ENDPOINT PATH FIXTURE"
    (marker / "keep").unlink()
    marker.rmdir()
    if os.name == "nt":
        import ctypes
        from ctypes import wintypes
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel.CreateFileW.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD, ctypes.c_void_p,
                                      wintypes.DWORD, wintypes.DWORD, wintypes.HANDLE]
        kernel.CreateFileW.restype = wintypes.HANDLE
        kernel.CloseHandle.argtypes = [wintypes.HANDLE]
        kernel.CloseHandle.restype = wintypes.BOOL
        marker.write_bytes(old)
        held = kernel.CreateFileW(str(marker), 0x80000000, 1, None, 3, 0x80, None)
        assert held != wintypes.HANDLE(-1).value, "Own endpoint is readable but cannot be overwritten or deleted"
        try:
            blocked()
            assert marker.read_bytes() == old
            ordinary = agent.call("profile.launch", dict(id=target, cdp=False, headless=False))
            assert not ordinary.get("ws_endpoint") and not ordinary.get("bidi_endpoint")
            import psutil
            browser = psutil.Process(ordinary["pid"])
            wait = runpy.run_path(str(HERE / "verify-backup.py"))["wait"]
            wait(lambda: browser.children() and (root / "prefs.js").is_file(), "Ordinary native browser reaches profile startup", 20)
            assert not (root / "MarionetteActivePort").exists(), "An inherited opt-in cannot start the native listener"
            for process in [browser, *browser.children(recursive=True)]:
                with contextlib.suppress(psutil.NoSuchProcess):
                    assert not any(row.status == psutil.CONN_LISTEN for row in process.net_connections(kind="inet")), "Ordinary browser has no inherited control listener"
            agent.call("profile.stop", dict(id=target))
            peer_unchanged()
        finally:
            assert kernel.CloseHandle(held)
        print("GECKO_LOCKED_ENDPOINT: PASS (readable stale peer marker; coded rejection; zero target processes; ordinary non-debug run; peer page/Cookies retained)", flush=True)
    # The removable stale marker is replaced by this browser's real endpoint.
    marker.write_bytes(old)
    recovered = agent.call("profile.launch", dict(id=target, cdp=True, headless=True))
    assert recovered["bidi_endpoint"] != opened["bidi_endpoint"]
    agent.call("page.navigate", dict(id=target, url="http://check.invalid/endpoint-target"))
    assert agent.call("page.read", dict(id=target))["url"] == "http://check.invalid/endpoint-target"
    peer_unchanged()
    agent.call("profile.stop", dict(id=target))
    peer_unchanged()
    print("GECKO_ENDPOINT_RECOVERY: PASS (invalid path rejected intact; released/removable marker replaced; independent real navigation; peer remains running and unchanged)", flush=True)
    if args.desktop and os.name == "nt":
        agent.call("profile.cookies.import", dict(id=target, cookies=[dict(name="endpoint_native", value="OWNED_FIXTURE",
                   domain="check.invalid", path="/", expires=int(time.time()) + 3600)]))
        (home / "gecko-endpoint.json").write_text(json.dumps(dict(id=target)), encoding="utf-8")
        native = runpy.run_path(str(HERE / "verify-identity.py"))["native"]
        native(args, agent, home, "endpoint", verifier="verify-gecko.mjs")
        assert target not in agent.call("status")["running"], "Native Cookie read closes only its own temporary browser"
        peer_unchanged()
        print("GECKO_ENDPOINT_NATIVE_READBACK: PASS (ordinary desktop error/retry; target closed; peer page/Cookies/run preserved)", flush=True)


def verify_bridge(agent, profile, launched, home, front, exit_proxy):
    """Managed native identities, writes/readback and private relay integration."""
    wire = WS(launched["ws_endpoint"], timeout=10)
    wire.call("session.new", {"capabilities": {"alwaysMatch": {}}})
    try:
        user = wire.call("browser.createUserContext")["userContext"]
        for context in ["default", user]:
            for index, origin in enumerate([None, "https://top-a.invalid", "https://top-b.invalid"]):
                partition = dict(type="storageKey", userContext=context)
                if origin:
                    partition["sourceOrigin"] = origin
                wire.call("storage.setCookie", dict(cookie=dict(name="bridge_identity",
                    value=dict(type="string", value="BRIDGE_PRIVATE_" + context + str(index)),
                    domain="cookie.fixture.invalid", path="/", secure=True, expiry=int(time.time()) + 3600),
                    partition=partition))
        def page_state(connection, seed=False):
            def visit(page):
                if seed:
                    connection.call("script.evaluate", dict(
                        expression="window.__furyCookieFixture = " + json.dumps(str(uuid.uuid4())),
                        target=dict(context=page["context"]), awaitPromise=False))
                mark = connection.call("script.evaluate", dict(
                    expression="window.__furyCookieFixture", target=dict(context=page["context"]), awaitPromise=False))
                return dict(marker=mark["result"], url=page["url"], userContext=page["userContext"],
                            children=[visit(child) for child in page.get("children") or []])
            return [visit(page) for page in connection.call("browsingContext.getTree")["contexts"]]
        original = page_state(wire, seed=True)
        assert original and all(page["marker"]["type"] == "string" for page in original)
    finally:
        wire.call("session.end")
        wire.close()
    try:
        front_before, exit_before = list(front.targets), list(exit_proxy.targets)
        def manage(operation, error=False, code=None, request=None):
            return agent.call("profile.cookies.manage", dict(id=profile, request_id=request or str(uuid.uuid4()), operation=operation), error=error, code=code)
        for _ in range(2):
            metadata = manage(dict(action="list"))
            rows = [row for row in metadata["records"] if row["cookie"]["name"] == "bridge_identity"]
            assert len(rows) == 6 and all("value" not in row["cookie"] for row in rows)
            assert len({row["cookie"]["partition"]["storeId"] for row in rows}) == 2
            assert len([row for row in rows if row["cookie"].get("partitionKey")]) == 4
            assert metadata["complete"] is True and metadata["can_modify"] is True and metadata["engine"] == "gecko"
            assert all(row["editable"] for row in rows)
            revealed = manage(dict(action="get", id=rows[0]["id"], revision=rows[0]["revision"], reveal=True))
            assert revealed["record"]["cookie"]["value"].startswith("BRIDGE_PRIVATE_")
            assert not list((home / "support" / "gecko-cookies").iterdir()), "Each private addon/config is reclaimed after use"
        chosen = rows[0]
        original_cookie = revealed["record"]["cookie"]
        target = dict(id=chosen["id"], revision=chosen["revision"])
        edited = manage(dict(action="update", **target, cookie={**original_cookie, "value":"BRIDGE_PRIVATE_EDIT"}, reveal=True))
        assert edited["state"] == "applied" and edited["record"]["cookie"]["value"] == "BRIDGE_PRIVATE_EDIT"
        manage(dict(action="update", **target, cookie={**original_cookie, "value":"must-not-replay"}), error=True, code="ck.changed")
        current = {key: edited["record"][key] for key in ("id", "revision")}
        assert manage(dict(action="delete", targets=[current]))["state"] == "applied"
        peers = manage(dict(action="list"))["records"]
        assert len([row for row in peers if row["cookie"]["name"] == "bridge_identity"]) == 5
        receipt = str(uuid.uuid4())
        assert manage(dict(action="create", cookie=original_cookie), request=receipt)["state"] == "applied"
        manage(dict(action="create", cookie=original_cookie), request=receipt, error=True, code="ck.alreadyHandled")
        for row in rows:
            current = next(item for item in manage(dict(action="list"))["records"] if item["id"] == row["id"])
            actual = manage(dict(action="get", id=current["id"], revision=current["revision"], reveal=True))["record"]["cookie"]
            assert actual["partition"] == row["cookie"]["partition"] and actual.get("partitionKey") == row["cookie"].get("partitionKey")
            assert actual["value"].startswith("BRIDGE_PRIVATE_")
        original_import = [row["cookie"] for row in manage(dict(action="list",reveal=True))["records"]
                           if row["cookie"]["name"] == "bridge_identity"]
        assert len(original_import) == 6
        updates = [{**row,"value":f"BRIDGE_IMPORT_UPDATE_PRIVATE_{i}"} for i,row in enumerate(original_import)]
        input = dict(text=json.dumps(updates),target="")
        preview = manage(dict(action="import_preview",input=input))
        assert preview["counts"] == {"ready":6} and all(row["effect"]=="update" for row in preview["rows"])
        applied = manage(dict(action="import_apply",input=input,token=preview["token"],selected=[1,4]))
        assert applied["state"] == "applied" and applied["applied"] == 2 and applied["not_run"] == 0
        expected = original_import.copy()
        expected[0],expected[3] = updates[0],updates[3]
        actual_import = [row["cookie"] for row in manage(dict(action="list",reveal=True))["records"]
                         if row["cookie"]["name"] == "bridge_identity"]
        canonical = lambda records: sorted(json.dumps(row,sort_keys=True) for row in records)
        assert canonical(actual_import) == canonical(expected), "Selected same-name partitions update; all other fields and peers stay intact"
        print("GECKO_COOKIE_IMPORT_EXACT_KEYS: PASS (six same-name native identities; two selected updates independently read back; four unselected peers preserved)",flush=True)
        for first_party in ["first-a.invalid", "first-b.invalid"]:
            cookie = {**original_cookie, "name":"bridge_fpi", "value":first_party,
                      "partition":{**original_cookie["partition"], "firstPartyDomain":first_party}}
            cookie.pop("partitionKey", None)
            assert manage(dict(action="create", cookie=cookie))["state"] == "applied"
        fpi = [row for row in manage(dict(action="list"))["records"] if row["cookie"]["name"] == "bridge_fpi"]
        assert len(fpi) == 2
        assert manage(dict(action="delete", targets=[{key:fpi[0][key] for key in ("id","revision")}]))["state"] == "applied"
        assert len([row for row in manage(dict(action="list"))["records"] if row["cookie"]["name"] == "bridge_fpi"]) == 1
        input = dict(text=json.dumps([{**original_cookie,"name":"bridge_import","value":"BRIDGE_IMPORT_PRIVATE"}]),target="")
        preview = manage(dict(action="import_preview",input=input))
        assert preview["ready"] == [1] and preview["engine"] == "gecko" and "BRIDGE_IMPORT_PRIVATE" not in json.dumps(preview)
        assert manage(dict(action="import_apply",input=input,token=preview["token"],selected=[1]))["state"] == "applied"
        exported = manage(dict(action="export_preview",scope=dict(kind="all"),format="json"))
        assert exported["complete"] and exported["formats"]["json"]["allowed"] and not exported["formats"]["netscape"]["allowed"]
        body = manage(dict(action="export_read",scope=dict(kind="all"),format="json",token=exported["token"],ack=True))
        native = json.loads(body["text"])
        assert any(row["name"]=="bridge_import" and row["value"]=="BRIDGE_IMPORT_PRIVATE" for row in native)
        assert len([row for row in native if row["name"]=="bridge_identity"]) == 6
        assert all(row["partition"]["type"] == "gecko" for row in native)
        for bit in [False, True]:
            cookie = {**original_cookie,"name":"bridge_ancestor","value":f"ancestor-{bit}",
                      "partitionKey":dict(topLevelSite="https://fixture.invalid",hasCrossSiteAncestor=bit)}
            assert manage(dict(action="create",cookie=cookie))["state"] == "applied"
        ancestors = [row for row in manage(dict(action="list"))["records"] if row["cookie"]["name"]=="bridge_ancestor"]
        assert len(ancestors)==2
        chosen = next(row for row in ancestors if row["cookie"]["partitionKey"]["hasCrossSiteAncestor"] is False)
        assert manage(dict(action="delete",targets=[{key:chosen[key] for key in ("id","revision")}]))["state"] == "applied"
        remaining = [row for row in manage(dict(action="list"))["records"] if row["cookie"]["name"]=="bridge_ancestor"]
        assert len(remaining)==1 and remaining[0]["cookie"]["partitionKey"]["hasCrossSiteAncestor"] is True
        unknown = {**original_cookie,"name":"must-not-flatten","partition":dict(type="storageKey",userContext="default")}
        before = manage(dict(action="list"))["snapshot_revision"]
        manage(dict(action="create",cookie=unknown),error=True,code="ck.partitionUnknown")
        invalid = dict(text=json.dumps([unknown]),target="")
        rejected = manage(dict(action="import_preview",input=invalid))
        assert rejected["counts"]["unsupported"]==1 and not rejected["ready"]
        assert manage(dict(action="list"))["snapshot_revision"] == before
        print("GECKO_COOKIE_MANAGER: PASS (exact six-peer edit/delete/recreate; stale/replay blocked; FPI and ancestor peers retained; signed import and full JSON export; lossy/unknown provenance blocked)", flush=True)
        wire = WS(launched["ws_endpoint"], timeout=10)
        wire.call("session.new", {"capabilities": {"alwaysMatch": {}}})
        assert page_state(wire) == original, "Original page markers, URLs, containers and frame tree retained across native session ids"
    finally:
        with contextlib.suppress(Exception):
            wire.call("session.end")
        wire.close()
    # A long native matrix may overlap the existing asynchronous egress check.
    # Permit only that fixture target; inspect every CONNECT for internal data
    # independently instead of confusing a routine checker with a secret leak.
    assert all(target == "check.invalid:80" for target in exit_proxy.targets[len(exit_before):])
    assert all(target.startswith("exit.invalid:") for target in front.targets[len(front_before):])
    assert not front.cookie_bridge_seen and not exit_proxy.cookie_bridge_seen
    print("GECKO_COOKIE_BRIDGE_MANAGED: PASS (actual Agent and Camoufox; two-hop routing retained; six inactive-container/top-site identities; masked list/explicit reveal; repeated private addon/config cleanup; original pages retained)", flush=True)


def verify_management(agent, profile, engine):
    def manage(operation, error=False, code=None, request=None):
        return agent.call("profile.cookies.manage", dict(id=profile, request_id=request or str(uuid.uuid4()), operation=operation), error=error, code=code)

    metadata = manage(dict(action="list"))
    assert not any("value" in row["cookie"] for row in metadata["records"]), "Metadata projection does not include Cookie values"
    row = next(row for row in metadata["records"] if row["cookie"]["name"] == "ew_identity")
    revealed = manage(dict(action="get", id=row["id"], revision=row["revision"], reveal=True))
    assert revealed["record"]["cookie"]["value"] == "fixture-not-a-login"
    if engine == "GECKO":
        assert metadata["can_modify"] is True and metadata["complete"] is True and metadata["engine"] == "gecko"
        assert all(row["editable"] for row in metadata["records"])
        updated = manage(dict(action="update", id=row["id"],revision=row["revision"],cookie={**revealed["record"]["cookie"],"value":"fixture-edited-gecko"}))
        assert updated["state"] == "applied"
        input=dict(text=json.dumps([dict(name="new_gecko",value="GECKO_IMPORT_SECRET",domain="check.invalid",path="/")]),target="")
        preview=manage(dict(action="import_preview",input=input))
        assert preview["engine"]=="gecko" and preview["ready"] == [1]
        assert "GECKO_IMPORT_SECRET" not in json.dumps(preview)
        assert manage(dict(action="import_apply",input=input,token=preview["token"],selected=[1]))["state"] == "applied"
        imported = next(row for row in manage(dict(action="list"))["records"] if row["cookie"]["name"] == "new_gecko")
        assert manage(dict(action="delete",targets=[{key:imported[key] for key in ("id","revision")}]))["state"] == "applied"
        print("EW05_REAL_GECKO_MANAGER: PASS (native masked list, exact edit/import/delete; default provenance explicit; legacy raw BiDi import guards retained)", flush=True)
        return

    cookie = dict(name="ew_manage",domain="check.invalid",path="/",value="fixture-root",secure=False,httpOnly=True,
                  sameSite="Lax",expires=int(time.time())+1800)
    siblings = [{**cookie,"path":"/keep","value":"fixture-other-path"},
                {**cookie,"domain":"other.invalid","value":"fixture-other-domain"},
                {**cookie,"secure":True,"sameSite":"None","partitionKey":{"topLevelSite":"https://top.invalid","hasCrossSiteAncestor":False},"value":"fixture-partition"}]
    for sibling in siblings:
        assert manage(dict(action="create",cookie=sibling))["state"] == "applied"
    request = str(uuid.uuid4())
    created = manage(dict(action="create",cookie=cookie),request=request)
    assert created["state"] == "applied" and "value" not in created["record"]["cookie"]
    manage(dict(action="create",cookie=cookie),request=request,error=True,code="ck.alreadyHandled")
    target = {k:created["record"][k] for k in ("id","revision")}
    updated = manage(dict(action="update",**target,cookie={**cookie,"value":"fixture-edited"},reveal=True))
    assert updated["state"] == "applied" and updated["record"]["cookie"]["value"] == "fixture-edited"
    manage(dict(action="update",**target,cookie={**cookie,"value":"must-not-write"}),error=True,code="ck.changed")
    current = {k:updated["record"][k] for k in ("id","revision")}
    manage(dict(action="create",cookie={**cookie,"value":"must-not-overwrite"}),error=True,code="ck.changed")
    manage(dict(action="delete",targets=[current,target]),error=True,code="ck.invalid")
    renamed = manage(dict(action="update",**current,cookie={**cookie,"path":"/renamed","value":"fixture-renamed"},reveal=True))
    assert renamed["state"] == "applied"
    current = {k:renamed["record"][k] for k in ("id","revision")}
    assert manage(dict(action="delete",targets=[current]))["state"] == "applied"
    rows = agent.call("profile.cookies.export",dict(id=profile))["cookies"]
    for sibling in siblings:
        assert any(row["name"]==sibling["name"] and row["domain"]==sibling["domain"] and row["path"]==sibling["path"]
                   and row.get("partitionKey")==sibling.get("partitionKey") and row["value"]==sibling["value"] for row in rows)
    assert not any(row["name"]==cookie["name"] and row["domain"]==cookie["domain"] and row["path"] in {"/","/renamed"} and not row.get("partitionKey") for row in rows)
    first = manage(dict(action="list",limit=2))
    assert first["next_cursor"] and len(first["records"])==2
    second = manage(dict(action="list",limit=2,cursor=first["next_cursor"]))
    assert not {row["id"] for row in first["records"]} & {row["id"] for row in second["records"]}
    chosen = next(row for row in manage(dict(action="list"))["records"] if row["cookie"]["name"]=="ew_manage" and row["cookie"]["path"]=="/keep")
    actual = manage(dict(action="get",id=chosen["id"],revision=chosen["revision"],reveal=True))["record"]["cookie"]
    assert manage(dict(action="update",id=chosen["id"],revision=chosen["revision"],cookie={**actual,"value":"changed-again"}))["state"] == "applied"
    manage(dict(action="list",limit=2,cursor=first["next_cursor"]),error=True,code="ck.changed")
    print("EW05_REAL_CHROMIUM_MANAGER: PASS (actual create/edit/identity-change/delete/readback; duplicate/replay/stale/batch/cursor guards; host/path/CHIPS peers retained)", flush=True)


def run(args):
    agent_digest, core_digest = digest(args.agent), digest(args.core)
    before = helper["desktop_config_digest"]() if os.name == "nt" else None
    with helper["fixture_home"]("fury-ew-cookie-") as name, contextlib.ExitStack() as stack:
        home = Path(name)
        if args.build_ui:
            build = runpy.run_path(str(HERE / "verify-group-tree.py"))["build_embedded_ui"]
            index = build(args.desktop, False)
            (home / "embedded-index.html").write_text(index, encoding="utf-8")
            (HERE.parent / "dist-win/gecko-endpoint-index.html").write_text(index, encoding="utf-8")
        origin = stack.enter_context(helper["serve"](helper["origin"]("203.0.113.42")))
        exit_proxy = stack.enter_context(helper["serve"](helper["proxy"]("exit-user", "exit-secret",
                                                                       {"check.invalid:80": origin.server_address})))
        exit_name = f"exit.invalid:{exit_proxy.server_address[1]}"
        front = stack.enter_context(helper["serve"](helper["proxy"]("fixture-user", "fixture-secret",
                                                                  {"check.invalid:80": origin.server_address,
                                                                   exit_name: exit_proxy.server_address})))
        agent = helper["Agent"](args.agent.resolve(), args.core.resolve(), home)
        # A host-side test/development opt-in must never expand a product run.
        agent.env.pop("MOZ_REMOTE_ALLOW_SYSTEM_ACCESS", None)
        agent.env["mOz_ReMoTe_AlLoW_sYsTeM_aCcEsS" if os.name == "nt" else "MOZ_REMOTE_ALLOW_SYSTEM_ACCESS"] = "1"
        agent.env.update(MOZ_MARIONETTE="1", MOZ_MARIONETTE_PREF_STATE_ACROSS_RESTARTS=json.dumps({
            "marionette.port": front.server_address[1], "marionette.prefs.recommended": True}))
        # Assign to the subprocess dictionary: Windows os.environ uppercases
        # names and would hide the mixed-case inherited-chunk regression.
        for key in ("camou_config_2", "cAmOu_PrEfS_2"):
            agent.env[key if os.name == "nt" else key.upper()] = "INHERITED_CONFIG_CHUNK"
        for proxy in (front, exit_proxy):
            proxy.watch_cookie_bridge = True
            proxy.cookie_bridge_seen = False
        ids = []
        core_link = None
        try:
            agent.start()
            agent.call("network.front_proxy.set", dict(enabled=True, kind="http", host="127.0.0.1",
                       port=front.server_address[1], username="fixture-user", password="fixture-secret"))
            proxy_id = agent.call("proxies.upsert", dict(id="", name="Cookie pool exit", kind="http",
                                  host="exit.invalid", port=exit_proxy.server_address[1], username="exit-user",
                                  password="exit-secret", checker_url="http://check.invalid/json"))["id"]
            pool_id = agent.call("proxyPools.save", dict(name="Cookie lifecycle pool",
                                members=[dict(proxy_id=proxy_id, resource_kind="fixed")]))["id"]

            def pool_member():
                return next(pool for pool in agent.call("proxyPools.list") if pool["id"] == pool_id)["members"][0]

            persona = next(p["id"] for p in agent.call("personas.list") if p["os"].startswith("Windows "))
            engines = [("CHROMIUM", {})]
            if args.gecko_root:
                root = args.gecko_root.resolve()
                manifest = json.loads((root / "manifest.json").read_text(encoding="utf-8"))
                assert manifest["version"] == "camoufox-159.0-beta.43"
                executable = root / manifest["executable"]
                assert executable.resolve().is_relative_to(root)
                assert digest(executable) == manifest["executable_sha256"]
                candidate = home / "core-versions" / manifest["version"]
                candidate.parent.mkdir()
                assert candidate.parent.resolve().is_relative_to(home.resolve())
                if os.name == "nt":
                    # Directory junctions reuse the verified installed tree
                    # without requesting the optional symlink privilege.
                    result = subprocess.run(["cmd.exe", "/d", "/c", "mklink", "/J", str(candidate), str(root)],
                                            capture_output=True, creationflags=subprocess.CREATE_NO_WINDOW)
                    assert result.returncode == 0, "Owned managed-core directory junction creation"
                else:
                    os.symlink(root, candidate, target_is_directory=True)
                core_link = candidate
                engines.append(("GECKO", {"core_version": manifest["version"]}))
            if args.gecko_bridge:
                engines = [row for row in engines if row[0] == "GECKO"]
                assert engines, "Bridge qualification needs the pinned existing Gecko package"
            for engine, overrides in engines:
                ids.clear()
                for index in range(2):
                    row = dict(id="", project_id=None, name=f"{engine} Cookie fixture {index}", notes="", tags=[], status="",
                               persona_id=persona, fp_seed=701 + index, proxy_id=None, timezone="Etc/UTC",
                               languages=["en-US"], overrides=overrides, start_urls=[], allow_no_proxy=True, last_opened_at=None)
                    ids.append(agent.call("profiles.upsert", row)["id"])
                cookies = [dict(name="ew_identity", value="fixture-not-a-login", domain="check.invalid", path="/",
                                expires=int(time.time()) + 3600, httpOnly=True, secure=False, sameSite="Lax")]
                imported = agent.call("profile.cookies.import", dict(id=ids[0], cookies=cookies))
                assert imported["imported"] == 1
                assert ids[0] not in agent.call("status")["running"], "Only self-started browser closes after import"
                exported = agent.call("profile.cookies.export", dict(id=ids[0]))
                assert any(c["name"] == "ew_identity" and c["value"] == "fixture-not-a-login" for c in exported["cookies"])
                assert ids[0] not in agent.call("status")["running"]
                print(f"EW04_REAL_{engine}_CLOSED: PASS (ordinary managed launch/import/close/reopen/readback; persistent Cookie retained)", flush=True)

                if args.gecko_bridge:
                    saved = agent.call("profiles.get", dict(id=ids[0]))
                    saved.update(proxy_pool_id=pool_id, allow_no_proxy=False)
                    agent.call("profiles.upsert", saved)
                launched = agent.call("profile.launch", dict(id=ids[0], cdp=True, headless=True))
                if engine == "GECKO":
                    verify_gecko_system_scope(launched, home / "profiles" / ids[0])
                    print("GECKO_INHERITED_CONFIG_ISOLATION: PASS (stale config/pref chunks stripped; current profile endpoint and ordinary content access retained)", flush=True)
                    lease_before = pool_member()
                    verify_gecko_endpoint(args, agent, home, ids[1], ids[0], launched)
                    assert {key: pool_member()[key] for key in ("lease_id", "lease_state")} == {key: lease_before[key] for key in ("lease_id", "lease_state")}
                    # The endpoint journey deliberately holds a managed page
                    # lease. End that fixture run normally before the legacy
                    # direct-BiDi checks create their own independent session.
                    agent.call("profile.stop", dict(id=ids[0]))
                    launched = agent.call("profile.launch", dict(id=ids[0], cdp=True, headless=True))
                if args.gecko_bridge:
                    lease = pool_member()["lease_id"]
                    assert pool_member()["lease_state"] == "active"
                    verify_bridge(agent, ids[0], launched, home, front, exit_proxy)
                    assert pool_member()["lease_id"] == lease
                    isolated = agent.call("profile.cookies.manage", dict(id=ids[1], operation=dict(action="list")))
                    assert not any(row["cookie"]["name"] == "bridge_identity" for row in isolated["records"])
                    assert ids[1] not in agent.call("status")["running"] and ids[0] in agent.call("status")["running"]
                    contexts = []
                    wire = WS(launched["ws_endpoint"], timeout=10)
                    try:
                        wire.call("session.new", {"capabilities": {"alwaysMatch": {}}})
                        for _ in range(101):
                            contexts.append(wire.call("browser.createUserContext")["userContext"])
                    finally:
                        with contextlib.suppress(Exception):
                            wire.call("session.end")
                        wire.close()
                    agent.call("profile.cookies.manage", dict(id=ids[0], operation=dict(action="list")), error=True, code="ck.outcomeUnknown")
                    assert not list((home / "support" / "gecko-cookies").iterdir()), "Failed helper setup reclaims its secret source"
                    assert ids[0] in agent.call("status")["running"] and pool_member()["lease_id"] == lease
                    wire = WS(launched["ws_endpoint"], timeout=10)
                    try:
                        wire.call("session.new", {"capabilities": {"alwaysMatch": {}}})
                        for context in contexts:
                            wire.call("browser.removeUserContext", dict(userContext=context))
                    finally:
                        with contextlib.suppress(Exception):
                            wire.call("session.end")
                        wire.close()
                    recovered = agent.call("profile.cookies.manage", dict(id=ids[0], operation=dict(action="list")))
                    assert len([row for row in recovered["records"] if row["cookie"]["name"] == "bridge_identity"]) == 6
                    print("GECKO_COOKIE_BRIDGE_RECOVERY: PASS (other profile isolated; oversized-container setup fails without closing caller or changing lease; secret files reclaimed; same run recovers without retrying a write)", flush=True)
                    agent.call("profile.stop", dict(id=ids[0]))
                    assert pool_member()["lease_state"] is None
                    origin.check_delay = 2
                    request = str(uuid.uuid4())
                    arguments = dict(id=ids[0], request_id=request, operation=dict(action="list"))
                    with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
                        future = pool.submit(agent.call, "profile.cookies.manage", arguments, True, "ck.cancelled")
                        deadline = time.monotonic() + 20
                        while time.monotonic() < deadline:
                            progress = agent.call("profile.cookies.status", dict(id=ids[0], request_id=request))
                            if progress.get("operation", {}).get("stage") == "starting":
                                break
                            assert not future.done(), "Managed native read is cancellable before dispatch"
                            time.sleep(.05)
                        else:
                            raise AssertionError("Native Cookie startup phase was not observed")
                        assert not agent.call("profile.cookies.cancel", dict(id=ids[0], request_id=str(uuid.uuid4())))["active"]
                        assert agent.call("profile.cookies.cancel", dict(id=ids[0], request_id=request))["operation"]["cancel_requested"]
                        future.result(timeout=30)
                    origin.check_delay = 0
                    assert ids[0] not in agent.call("status")["running"]
                    assert pool_member()["lease_state"] is None
                    metadata = agent.call("profile.cookies.manage", dict(id=ids[0], operation=dict(action="list")))
                    assert len([row for row in metadata["records"] if row["cookie"]["name"] == "bridge_identity"]) == 6
                    assert ids[0] not in agent.call("status")["running"]
                    assert pool_member()["lease_state"] is None
                    assert not list((home / "support" / "gecko-cookies").iterdir())
                    print("GECKO_COOKIE_BRIDGE_LIFECYCLE: PASS (two-hop lease retained until Stop; startup cancellation releases own run/lease; closed native read reopens and reclaims its helper/browser)", flush=True)
                    continue
                verify_management(agent, ids[0], engine)
                agent.call("profile.cookies.export", dict(id=ids[0]))
                assert ids[0] in agent.call("status")["running"], "Pre-existing browser is never closed by exchange"
                agent.call("profile.cookies.import", dict(id=ids[0], cookies=[]), error=True)
                assert ids[0] in agent.call("status")["running"], "Failed import also preserves the existing browser"
                print(f"EW04_REAL_{engine}_RUNNING: PASS (reuse and successful/failed exchanges preserve the existing browser)", flush=True)

                invalid = {**cookies[0], "name":"invalid-partition", "partitionKey":{"topLevelSite":"https://top.invalid","hasCrossSiteAncestor":False}} if engine == "GECKO" else {
                    **cookies[0], "name":"invalid-partition", "partition":{"type":"storageKey","userContext":"default"}}
                agent.call("profile.cookies.import", dict(id=ids[0],cookies=[{**cookies[0],"name":"preflight-must-not-write"},invalid]),
                           error=True,code="core.protocolUnsupported")
                observed = agent.call("profile.cookies.export",dict(id=ids[0]))
                assert not any(c["name"] in {"preflight-must-not-write","invalid-partition"} for c in observed["cookies"])
                if engine == "GECKO":
                    assert observed["scope"] == "default_partition" and observed["complete"] is False
                    assert all(c["partition"]["type"] == "storageKey" for c in observed["cookies"])
                    binary = bytes([128,129,254,255])
                    cookie = {**cookies[0],"name":"native-bytes","value":{"type":"base64","value":base64.b64encode(binary).decode()},
                              "partition":{"type":"storageKey","userContext":"default"}}
                    assert agent.call("profile.cookies.import",dict(id=ids[0],cookies=[cookie]))["imported"] == 1
                    row = next(c for c in agent.call("profile.cookies.export",dict(id=ids[0]))["cookies"] if c["name"]==cookie["name"])
                    if isinstance(row["value"],str):
                        # Camoufox159 returns these native bytes as a string,
                        # not the optional base64 response assumed by the
                        # initial fixture. Compare actual codepoints and roundtrip.
                        assert [ord(char) for char in row["value"]] == list(binary)
                    else:
                        assert row["value"]["type"]=="base64" and base64.b64decode(row["value"]["value"])==binary
                    assert row["expires"] == cookie["expires"] and row["httpOnly"] and row["sameSite"]=="Lax"
                    assert row["partitionKeyOpaque"] is True
                    agent.call("profile.cookies.import",dict(id=ids[0],cookies=[row]),error=True,code="core.protocolUnsupported")
                    # Explicit fixture target supplied by this test, not an
                    # inference made by the product or an automatic downgrade.
                    explicit={**row,"partition":cookie["partition"]}
                    explicit.pop("partitionKeyOpaque")
                    agent.call("profile.cookies.import",dict(id=ids[0],cookies=[explicit]))
                    repeated=next(c for c in agent.call("profile.cookies.export",dict(id=ids[0]))["cookies"] if c["name"]==cookie["name"])
                    assert repeated["value"]==row["value"] and repeated["partition"]==row["partition"]
                    def wire_call(method,params=None):
                        wire=WS(launched["ws_endpoint"], timeout=10)
                        try:
                            wire.call("session.new",{"capabilities":{"alwaysMatch":{}}})
                            return wire.call(method,params)
                        finally:
                            with contextlib.suppress(Exception):wire.call("session.end")
                            wire.close()
                    user=wire_call("browser.createUserContext")["userContext"]
                    partition={"type":"storageKey","userContext":user}
                    wrong={**cookies[0],"name":"wrong-context","partition":{"type":"storageKey","userContext":"gone-context"}}
                    agent.call("profile.cookies.import",dict(id=ids[0],cookies=[{**cookies[0],"name":"preflight-must-not-write"},wrong]),
                               error=True,code="core.protocolUnsupported")
                    assert not any(c["name"]=="preflight-must-not-write" for c in agent.call("profile.cookies.export",dict(id=ids[0]))["cookies"])
                    scoped={**cookies[0],"name":"user-context","value":"keep-in-user-context","partition":partition}
                    agent.call("profile.cookies.import",dict(id=ids[0],cookies=[scoped]))
                    default=agent.call("profile.cookies.export",dict(id=ids[0]))["cookies"]
                    assert not any(c["name"]==scoped["name"] for c in default)
                    native_rows=wire_call("storage.getCookies",{"partition":partition})["cookies"]
                    assert any(c["name"]==scoped["name"] and c["value"]["value"]==scoped["value"] for c in native_rows)
                    partitions=[{**partition,"sourceOrigin":f"https://top-{key}.test"} for key in "ab"]
                    for index,partitioned in enumerate(partitions):
                        cookie={**cookies[0],"name":"origin-context","value":f"fixture-origin-{index}","secure":True,"partition":partitioned}
                        agent.call("profile.cookies.import",dict(id=ids[0],cookies=[cookie]))
                    for index,partitioned in enumerate(partitions):
                        native_rows=wire_call("storage.getCookies",{"partition":partitioned})["cookies"]
                        assert [c["value"]["value"] for c in native_rows if c["name"]=="origin-context"]==[f"fixture-origin-{index}"]
                print(f"EW05_REAL_{engine}_FIELDS: PASS (incompatible tail rejected before any write; supported identity/value/expiry retained; explicit export scope)",flush=True)

                agent.call("profile.launch", dict(id=ids[1], cdp=False, headless=False))
                agent.call("profile.cookies.export", dict(id=ids[1]), error=True, code="ck.debugRequired")
                assert set(ids) <= set(agent.call("status")["running"]), "Missing endpoint closes neither browser"
                agent.call("profile.stop", dict(id=ids[1]))
                headless_cookie = {**cookies[0], "value": "fixture-new-headless-write"}
                agent.call("profile.cookies.import", dict(id=ids[0], cookies=[headless_cookie]))
                agent.call("profile.stop", dict(id=ids[0]))
                persisted = agent.call("profile.cookies.export", dict(id=ids[0]))["cookies"]
                assert any(c["name"] == "ew_identity" and c["value"] == "fixture-new-headless-write" for c in persisted), "Normal headless close must retain a newly written persistent Cookie across restart"

                agent.call("profile.cookies.import", dict(id=ids[0], cookies=[]), error=True)
                assert ids[0] not in agent.call("status")["running"], "Failed self-started exchange releases its own browser"
                print(f"EW04_REAL_{engine}_FAILURE: PASS (missing endpoint is coded; other browser retained; failing temporary exchange closes normally)", flush=True)
                saved = agent.call("profiles.get", dict(id=ids[0]))
                saved.update(proxy_pool_id=pool_id, allow_no_proxy=False)
                agent.call("profiles.upsert", saved)
                origin.check_delay=2
                request=str(uuid.uuid4())
                with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
                    future=pool.submit(agent.call,"profile.cookies.import",dict(id=ids[0],request_id=request,cookies=[{**cookies[0],"value":"cancel-must-not-apply"}]),True,"ck.cancelled")
                    deadline=time.monotonic()+20
                    while time.monotonic()<deadline:
                        progress=agent.call("profile.cookies.status",dict(id=ids[0],request_id=request))
                        if progress.get("operation",{}).get("stage")=="starting":
                            break
                        assert not future.done(),"Cancellation reached the active startup phase"
                        time.sleep(.05)
                    else:
                        raise AssertionError("Managed Cookie startup phase was not observed")
                    agent.call("agent.shutdown", error=True, code="profile.operationBusy")
                    assert not agent.call("profile.cookies.cancel",dict(id=ids[0],request_id=str(uuid.uuid4())))["active"],"Stale request cannot cancel this operation"
                    cancelled=agent.call("profile.cookies.cancel",dict(id=ids[0],request_id=request))
                    assert cancelled["operation"]["cancel_requested"]
                    future.result(timeout=30)
                origin.check_delay=0
                assert ids[0] not in agent.call("status")["running"]
                assert not agent.call("profile.cookies.status",dict(id=ids[0],request_id=request))["active"]
                assert pool_member()["lease_state"] is None, "Cancelled startup returns its exclusive endpoint"
                agent.call("profile.cookies.import",dict(id=ids[0],request_id=request,cookies=[{**cookies[0],"value":"replay-must-not-apply"}]),error=True,code="ck.alreadyHandled")
                rows=agent.call("profile.cookies.export",dict(id=ids[0]))["cookies"]
                assert any(c["name"]=="ew_identity" and c["value"]=="fixture-new-headless-write" for c in rows),"Cancelled write did not apply"
                print(f"EW04_REAL_{engine}_CANCEL: PASS (observed startup/status; stale cancel denied; current cancel closes temporary browser; no Cookie write; request released)",flush=True)
                assert pool_member()["lease_state"] is None, "Temporary export also returns its endpoint"
                agent.call("profile.launch", dict(id=ids[0], cdp=True, headless=True))
                lease = pool_member()["lease_id"]
                assert pool_member()["lease_state"] == "active"
                agent.call("profile.cookies.export", dict(id=ids[0]))
                assert pool_member()["lease_id"] == lease, "Reading an existing browser never releases or rotates its pool exit"
                agent.call("profile.stop", dict(id=ids[0]))
                assert pool_member()["lease_state"] is None
                print(f"EW04_REAL_{engine}_POOL: PASS (same two-hop exclusive exit; cancellation/temporary export release; running exchange retains exact lease until ordinary Stop)", flush=True)
            assert set(front.targets) == {"check.invalid:80", exit_name}
            assert set(exit_proxy.targets) == {"check.invalid:80"}
        except Exception:
            log=home/"runtime.log"
            if log.exists():
                lines=[line for line in log.read_text(encoding="utf-8",errors="replace").splitlines()
                       if "browser closed" in line or "was terminated" in line or "push failed" in line]
                (HERE.parent/"dist-win/environment-cookie-close-failure.log").write_text("\n".join(lines)+"\n",encoding="utf-8")
            raise
        finally:
            for profile in ids:
                with contextlib.suppress(Exception):
                    agent.call("profile.stop", dict(id=profile))
            agent.stop()
            if core_link is not None:
                assert core_link.resolve() == args.gecko_root.resolve()
                assert core_link.lstat().st_file_attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT if os.name == "nt" else core_link.is_symlink()
                if os.name == "nt":
                    os.rmdir(core_link) # Remove only the owned junction, never its target.
                else:
                    core_link.unlink()
    assert not home.exists(), "Task-owned browser files were reclaimed"
    assert digest(args.agent) == agent_digest and digest(args.core) == core_digest
    if os.name == "nt":
        assert helper["desktop_config_digest"]() == before, "Original desktop preferences unchanged"
    print("EW04_REAL_CLEANUP: PASS (owned Agent/browsers/proxy/server/profile scratch reclaimed; original desktop settings unchanged)", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--agent", type=Path, required=True)
    parser.add_argument("--core", type=Path, required=True)
    parser.add_argument("--gecko-root", type=Path, help="Reuse a verified installed Camoufox tree through an owned directory link")
    parser.add_argument("--gecko-bridge", action="store_true", help="Verify managed native Cookie CRUD/import/export and private relay lifecycle")
    parser.add_argument("--desktop", type=Path, help="Also verify the Windows native Gecko endpoint failure and retry")
    parser.add_argument("--build-ui", action="store_true", help="Embed the current UI in the specified debug/release desktop")
    args = parser.parse_args()
    if args.build_ui and not args.desktop:
        parser.error("--build-ui requires --desktop")
    run(args)
