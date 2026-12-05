#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Real managed identity changes with disposable browser data and local routes."""

import argparse
import contextlib
import hashlib
import http.server
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import time
import uuid

HERE = Path(__file__).resolve().parent
sys.stdout.reconfigure(encoding="utf-8", errors="replace")
sys.stderr.reconfigure(encoding="utf-8", errors="replace")
HELPERS = runpy.run_path(str(HERE / "verify-front-proxy.py"))
WS = runpy.run_path(str(HERE.parent / "core/verify/cdp.py"))["WS"]
WAIT = runpy.run_path(str(HERE / "verify-backup.py"))["wait"]
EXPRESSION = """JSON.stringify((()=>{
 const c=document.createElement('canvas');c.width=240;c.height=120;const x=c.getContext('2d');
 x.fillStyle='#dec';x.fillRect(0,0,240,120);x.font='18px Arial';x.fillStyle='#123';x.fillText('Fury identity 12345',8,35);
 x.fillStyle='rgba(33,91,203,.7)';x.fillRect(40,50,131,42);
 return {canvas:c.toDataURL(),ua:navigator.userAgent,languages:navigator.languages,timezone:Intl.DateTimeFormat().resolvedOptions().timeZone,
 screen:[screen.width,screen.height],storage:localStorage.getItem('identity_fixture')};})())"""


class Origin(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = (
            json.dumps(
                dict(ip="203.0.113.43", country="US", timezone="Etc/UTC")
            ).encode()
            if self.path.startswith("/json")
            else b"<!doctype html><title>Fury identity fixture</title><p>Local identity fixture</p>"
        )
        self.send_response(200)
        self.send_header(
            "Content-Type",
            "application/json" if self.path.startswith("/json") else "text/html",
        )
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass


def evaluate(opened, engine, expression):
    with contextlib.closing(WS(opened["ws_endpoint"])) as client:
        if engine == "GECKO":
            client.call("session.new", dict(capabilities={}))
            context = client.call("browsingContext.getTree", {})["contexts"][0][
                "context"
            ]
            client.call(
                "browsingContext.navigate",
                dict(context=context, url="http://check.invalid/", wait="complete"),
            )
            result = client.call(
                "script.evaluate",
                dict(
                    expression=expression,
                    target=dict(context=context),
                    awaitPromise=True,
                    resultOwnership="none",
                ),
            )
            value = result["result"]["value"]
            client.call("session.end", {})
        else:
            target = next(
                t["targetId"]
                for t in client.call("Target.getTargets", {})["targetInfos"]
                if t["type"] == "page"
            )
            session = client.call(
                "Target.attachToTarget", dict(targetId=target, flatten=True)
            )["sessionId"]
            if (
                client.call(
                    "Runtime.evaluate",
                    dict(expression="location.origin", returnByValue=True),
                    session=session,
                )["result"].get("value")
                != "http://check.invalid"
            ):
                client.call(
                    "Page.navigate", dict(url="http://check.invalid/"), session=session
                )
                WAIT(
                    lambda: client.call(
                        "Runtime.evaluate",
                        dict(
                            expression="location.origin==='http://check.invalid'&&document.readyState==='complete'",
                            returnByValue=True,
                        ),
                        session=session,
                    )["result"].get("value")
                    is True,
                    "Actual identity fixture document",
                    15,
                )
            value = client.call(
                "Runtime.evaluate",
                dict(expression=expression, returnByValue=True, awaitPromise=True),
                session=session,
            )["result"]["value"]
        return value


def observation(opened, engine):
    result = json.loads(evaluate(opened, engine, EXPRESSION))
    result["canvas"] = hashlib.sha256(result["canvas"].encode()).hexdigest()
    return result


def run(args):
    before = HELPERS["desktop_config_digest"]() if os.name == "nt" else None
    with (
        HELPERS["fixture_home"]("fury-identity-") as directory,
        contextlib.ExitStack() as stack,
    ):
        home = Path(directory)
        link = None
        origin = stack.enter_context(
            HELPERS["serve"](http.server.ThreadingHTTPServer(("127.0.0.1", 0), Origin))
        )
        front = stack.enter_context(
            HELPERS["serve"](
                HELPERS["proxy"](
                    "fixture",
                    "fixture-secret",
                    {"check.invalid:80": origin.server_address},
                )
            )
        )
        agent = HELPERS["Agent"](args.agent.resolve(), args.core.resolve(), home)
        try:
            agent.start()
            agent.call(
                "network.front_proxy.set",
                dict(
                    enabled=True,
                    kind="http",
                    host="127.0.0.1",
                    port=front.server_address[1],
                    username="fixture",
                    password="fixture-secret",
                ),
            )
            persona = next(
                p["id"]
                for p in agent.call("personas.list")
                if p["os"].startswith("Windows ")
            )
            engines = [("CHROMIUM", {})]
            if args.gecko_root:
                root = args.gecko_root.resolve()
                manifest = json.loads((root / "manifest.json").read_text())
                link = home / "core-versions" / manifest["version"]
                link.parent.mkdir()
                if os.name == "nt":
                    subprocess.run(
                        ["cmd", "/d", "/c", "mklink", "/J", str(link), str(root)],
                        capture_output=True,
                        check=True,
                        creationflags=subprocess.CREATE_NO_WINDOW,
                    )
                else:
                    link.symlink_to(root, target_is_directory=True)
                engines.append(("GECKO", dict(core_version=manifest["version"])))
            sources = []
            for engine, overrides in engines:
                spec = dict(
                    id="",
                    project_id=None,
                    name=engine + " identity source",
                    notes="Retained identity note",
                    tags=["retained"],
                    status="ready",
                    persona_id=persona,
                    fp_seed=0x1234567890ABCDE,
                    proxy_id=None,
                    allow_no_proxy=True,
                    timezone="Etc/UTC",
                    languages=["en-US", "en"],
                    start_urls=["http://check.invalid/"],
                    overrides=overrides,
                    last_opened_at=None,
                )
                id = agent.call("profiles.upsert", spec)["id"]
                sources.append(id)
                if getattr(args,'native_only',False):
                    continue

                def operation(action, request=None, error=False, code=None):
                    try:
                        return agent.call(
                            "profiles.identity",
                            dict(id=id, action=action, request=request),
                            error=error,
                            code=code,
                        )
                    except AssertionError:
                        if error:
                            print(
                                "IDENTITY_REJECTION_DETAIL",
                                agent.call(
                                    "profiles.identity",
                                    dict(id=id, action=action, request=request),
                                    error=True,
                                ),
                                flush=True,
                            )
                        raise

                def prepare(mode="replace"):
                    return operation(
                        "prepare",
                        dict(
                            request_id=str(uuid.uuid4()),
                            mode=mode,
                            copy=None
                            if mode == "replace"
                            else dict(
                                name=engine + " identity copy",
                                proxy=True,
                                locale=True,
                                start_urls=True,
                                annotations=True,
                            ),
                        ),
                    )

                def command(plan):
                    return dict(
                        operation_id=plan["plan"]["operation_id"],
                        expected_version=plan["plan"]["expected_version"],
                        ack=True,
                    )

                opened = agent.call(
                    "profile.launch", dict(id=id, cdp=True, headless=True)
                )
                WAIT(
                    lambda: evaluate(opened, engine, "document.readyState")
                    == "complete",
                    "Identity origin readiness",
                    15,
                )
                evaluate(
                    opened,
                    engine,
                    "localStorage.setItem('identity_fixture','retained-site-value');'ok'",
                )
                original = observation(opened, engine)
                agent.call(
                    "profile.cookies.import",
                    dict(
                        id=id,
                        cookies=[
                            dict(
                                name="identity_retained",
                                value="fixture-value",
                                domain="check.invalid",
                                path="/",
                                expires=int(time.time()) + 3600,
                            )
                        ],
                    ),
                )
                operation(
                    "prepare",
                    dict(request_id=str(uuid.uuid4()), mode="replace", copy=None),
                    error=True,
                    code="identity.running",
                )
                agent.call("profile.stop", dict(id=id))
                if engine == "GECKO":
                    operation(
                        "prepare",
                        dict(request_id=str(uuid.uuid4()), mode="replace", copy=None),
                        error=True,
                        code="identity.engineUnsupported",
                    )
                    copy_plan = prepare("copy")
                    copy = operation("commit", command(copy_plan))
                    assert (
                        operation("status")["seed"]
                        == copy_plan["plan"]["before"]["seed"]
                    )
                    opened = agent.call(
                        "profile.launch",
                        dict(id=copy["target_id"], cdp=True, headless=True),
                    )
                    copied = observation(opened, engine)
                    assert copied["storage"] is None
                    assert not any(
                        c["name"] == "identity_retained"
                        for c in agent.call(
                            "profile.cookies.export", dict(id=copy["target_id"])
                        )["cookies"]
                    )
                    agent.call("profile.stop", dict(id=copy["target_id"]))
                    print(
                        "IDENTITY_GECKO_COPY: PASS (real isolated clean copy; source data/config retained; non-restorable native randomization truthfully rejects replacement)",
                        flush=True,
                    )
                    continue
                plan = prepare()
                receipt = operation("commit", command(plan))
                assert receipt == operation("commit", command(plan))
                agent.stop()
                agent.start()
                assert operation("status")["seed"] == receipt["seed"], (
                    "Actual Agent restart reads the durable receipt"
                )
                opened = agent.call(
                    "profile.launch", dict(id=id, cdp=True, headless=True)
                )
                changed = observation(opened, engine)
                assert changed["storage"] == "retained-site-value"
                assert any(
                    c["name"] == "identity_retained" and c["value"] == "fixture-value"
                    for c in agent.call("profile.cookies.export", dict(id=id))[
                        "cookies"
                    ]
                )
                def stable(value):
                    return {k: v for k, v in value.items() if k != "canvas"}
                assert stable(original) == stable(changed), (
                    "Device, locale and data are not regenerated"
                )
                assert original["canvas"] != changed["canvas"], dict(
                    engine=engine,
                    problem="Real canvas did not change after the advertised fingerprint replacement",
                )
                agent.call("profile.stop", dict(id=id))
                restored = operation(
                    "restore",
                    dict(
                        operation_id=receipt["operation_id"],
                        expected_version=receipt["version"],
                        ack=True,
                    ),
                )
                opened = agent.call(
                    "profile.launch", dict(id=id, cdp=True, headless=True)
                )
                recovered = observation(opened, engine)
                assert recovered == original, dict(
                    engine=engine,
                    problem="Restored configuration does not restore the actual original fingerprint",
                    original=original,
                    recovered=recovered,
                )
                agent.call("profile.stop", dict(id=id))
                copy_plan = prepare("copy")
                copy = operation("commit", command(copy_plan))
                assert operation("status")["seed"] == restored["seed"]
                assert (
                    agent.call("credentials.list", dict(profile_id=copy["target_id"]))
                    == []
                )
                opened = agent.call(
                    "profile.launch",
                    dict(id=copy["target_id"], cdp=True, headless=True),
                )
                copied = observation(opened, engine)
                assert copied["storage"] is None
                assert not any(
                    c["name"] == "identity_retained"
                    for c in agent.call(
                        "profile.cookies.export", dict(id=copy["target_id"])
                    )["cookies"]
                )
                agent.call("profile.stop", dict(id=copy["target_id"]))
                print(
                    f"IDENTITY_{engine}_RUNTIME: PASS (real noise changes/restores; original site storage/Cookie/device/locale preserved; clean identity copy; actual Agent restart receipts)",
                    flush=True,
                )
            if args.desktop:
                if os.name == "nt":
                    native(args, agent, home, sources[0])
                else:
                    native_linux(args, agent, home, sources[0], stack)
        finally:
            if agent.process and agent.process.poll() is None:
                with contextlib.suppress(Exception):
                    for id in agent.call("status")["running"]:
                        agent.call("profile.stop", dict(id=id))
            agent.stop()
            for name in ["runtime.log", "desktop.log"]:
                if (home / name).exists():
                    (
                        HERE.parent
                        / "dist-win"
                        / f"environment-identity-{'agent.log' if name == 'runtime.log' else name}"
                    ).write_bytes((home / name).read_bytes())
            if link and link.exists():
                if os.name == "nt":
                    os.rmdir(link)
                else:
                    link.unlink()
    if os.name == "nt":
        assert HELPERS["desktop_config_digest"]() == before
    print(
        "IDENTITY_FIXTURE_CLEANUP: PASS (owned browsers/Agent and writable data exited/reclaimed; user configuration retained)",
        flush=True,
    )


def native(args, agent, home, profile, verifier="verify-profile-identity.mjs", sizes=None):
    import socket

    port = 9331
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", port))
    with (home / "desktop.log").open("wb") as log:
        app = subprocess.Popen(
            [str(args.desktop.resolve())],
            env={
                **agent.env,
                "FURY_AGENT": str(args.agent.resolve()),
                "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS": f"--remote-debugging-port={port}",
                "WEBVIEW2_USER_DATA_FOLDER": str(home / "webview"),
            },
            stdout=log,
            stderr=log,
            creationflags=subprocess.CREATE_NO_WINDOW,
        )
        try:
            import urllib.request

            def ready():
                assert app.poll() is None, (
                    "Isolated native identity manager remains open"
                )
                try:
                    with urllib.request.urlopen(
                        f"http://127.0.0.1:{port}/json/version", timeout=1
                    ):
                        return True
                except OSError:
                    return False

            WAIT(ready, "Actual native identity WebView", 25)
            resize = runpy.run_path(str(HERE / "verify-proxy-session.py"))[
                "window_size"
            ]
            for width, height in sizes or [(1280, 800), (900, 560)]:
                resize(app.pid, width, height)
                subprocess.run(
                    [
                        "node",
                        str(HERE / verifier),
                        f"http://127.0.0.1:{port}",
                        profile,
                        str(width),
                    ],
                    check=True,
                    timeout=180 if verifier=="verify-activity-panel.mjs" else 120,
                    env={**os.environ,"FURY_NATIVE_OWNER_PID":str(app.pid),"FURY_COOKIE_EXPORT_HOME":str(home)},
                )
        finally:
            if app.poll() is None:
                subprocess.run(
                    [
                        "powershell",
                        "-NoProfile",
                        "-Command",
                        f"(Get-Process -Id {app.pid}).CloseMainWindow() | Out-Null",
                    ],
                    creationflags=subprocess.CREATE_NO_WINDOW,
                    timeout=8,
                )
                try:
                    app.wait(timeout=12)
                except subprocess.TimeoutExpired:
                    app.terminate()
                    app.wait(timeout=5)
            HELPERS["wait_windows_webview_exit"](home / "webview", app.pid)


def native_linux(args, agent, home, id, stack):
    import gi

    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi

    fixture = runpy.run_path(str(HERE / "verify-focus.py"))
    nodes, button, desktop = fixture["native_linux_client"](args, agent, home, stack)

    def action(label, role=None):
        def locate():
            for node in nodes():
                if node.get_name() == label and (role is None or node.get_role() == role):
                    if not node.get_state_set().contains(Atspi.StateType.SHOWING):
                        node.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
                    return node

        control = WAIT(locate, "Linux identity control " + label, 20)
        assert control.get_action_iface().do_action(0)

    source = agent.call("profiles.get", dict(id=id))
    original = agent.call("profiles.identity", dict(id=id, action="status"))
    button("Edit", source["name"]).get_action_iface().do_action(0)
    action("Advanced", Atspi.Role.PAGE_TAB)
    button("Preview fingerprint changes").get_action_iface().do_action(0)
    action(
        "I confirm creating a separate identity without login data.",
        Atspi.Role.CHECK_BOX,
    )
    button("Create identity copy").get_action_iface().do_action(0)
    button("Done").get_action_iface().do_action(0)
    assert (
        len(
            [
                p
                for p in agent.call("profiles.list")
                if p["name"] == source["name"] + " · New identity"
            ]
        )
        == 1
    )
    action("Replace this environment's fingerprint", Atspi.Role.RADIO_BUTTON)
    button("Preview fingerprint changes").get_action_iface().do_action(0)
    action(
        "I understand the association risk and confirm replacing the current fingerprint.",
        Atspi.Role.CHECK_BOX,
    )
    button("Confirm fingerprint replacement").get_action_iface().do_action(0)
    WAIT(
        lambda: agent.call("profiles.identity", dict(id=id, action="status"))["seed"]
        != original["seed"],
        "Linux native actual fingerprint configuration write",
        20,
    )
    button("Done").get_action_iface().do_action(0)
    current = agent.call("profiles.identity", dict(id=id, action="status"))
    available = [
        r
        for r in current["records"]
        if r["plan"]["mode"] == "replace" and r["result"] and not r["restored"]
    ]
    action(f"Configuration recovery points ({len(available)})")
    button("Restore fingerprint").get_action_iface().do_action(0)
    action(
        "I confirm restoring this operation's original fingerprint.",
        Atspi.Role.CHECK_BOX,
    )
    button("Restore fingerprint").get_action_iface().do_action(0)
    WAIT(
        lambda: agent.call("profiles.identity", dict(id=id, action="status"))["seed"]
        == original["seed"],
        "Linux normal restore readback",
        20,
    )
    print(
        "IDENTITY_LINUX_NATIVE: PASS (actual GTK/WebKit AT-SPI normal editor/preview/copy/replace/restore; explicit confirmation; independent saved-state readback)",
        flush=True,
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--agent", type=Path, required=True)
    parser.add_argument("--core", type=Path, required=True)
    parser.add_argument("--gecko-root", type=Path)
    parser.add_argument("--desktop", type=Path)
    parser.add_argument("--native-only", action="store_true")
    args = parser.parse_args()
    run(args)
