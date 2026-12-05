#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Managed Cookie import previews and actual browser readback, isolated data."""

import argparse
import concurrent.futures
import contextlib
import http.server
import json
import os
from pathlib import Path
import runpy
import time
import uuid

HERE = Path(__file__).resolve().parent
IDENTITY = runpy.run_path(str(HERE / "verify-identity.py"))
HELPERS = IDENTITY["HELPERS"]


def verify(agent, profile):
    def exchange(operation, request=None, error=False, code=None):
        return agent.call(
            "profile.cookies.manage",
            dict(
                id=profile, request_id=request or str(uuid.uuid4()), operation=operation
            ),
            error=error,
            code=code,
        )

    def preview(input, token=None, offset=0):
        return exchange(
            dict(
                action="import_preview",
                input=input,
                token=token,
                offset=offset,
                limit=100,
            )
        )

    def confirm(input, plan, selected=None, request=None, error=False, code=None):
        return exchange(
            dict(
                action="import_apply",
                input=input,
                token=plan["token"],
                selected=selected if selected is not None else plan["ready"],
            ),
            request=request,
            error=error,
            code=code,
        )

    def cookies():
        return agent.call("profile.cookies.export", dict(id=profile))["cookies"]

    base = cookies()
    input = dict(
        text="Cookie: header_a=HEADER_SECRET; header_b=SECOND_SECRET", target=""
    )
    missing = preview(input)
    assert missing["counts"]["needs_target"] == 2 and not missing["ready"]
    assert cookies() == base
    input["target"] = "https://www.check.invalid/"
    p = preview(input)
    assert p["counts"]["ready"] == 2 and "HEADER_SECRET" not in json.dumps(p)
    assert all(
        r["cookie"]["domain"] == "www.check.invalid" and "expires" not in r["cookie"]
        for r in p["rows"]
    )
    request = str(uuid.uuid4())
    result = confirm(input, p, request=request)
    assert result["state"] == "applied" and result["applied"] == 2, result
    confirm(input, p, request=request, error=True, code="ck.alreadyHandled")
    actual = cookies()
    for name, value in [("header_a", "HEADER_SECRET"), ("header_b", "SECOND_SECRET")]:
        record = next(c for c in actual if c["name"] == name)
        assert (
            record["value"] == value
            and record["session"] is True
            and record["domain"] == "www.check.invalid"
        )
    mixed = dict(
        text="\n".join(
            [
                json.dumps(
                    [
                        dict(
                            name="overwrite",
                            value="EARLIER_SECRET",
                            domain="check.invalid",
                            path="/",
                        ),
                        dict(
                            name="overwrite",
                            value="LAST_SECRET",
                            domain="check.invalid",
                            path="/",
                        ),
                    ]
                ),
                "#HttpOnly_.check.invalid\tTRUE\t/scope\tTRUE\t0\tnetscape\tNETSCAPE_SECRET",
                json.dumps(
                    dict(
                        cookies=[
                            dict(
                                name="editor",
                                value="EDITOR_SECRET",
                                domain="check.invalid",
                                path="/",
                                sameSite="lax",
                                hostOnly=True,
                                storeId="0",
                                expirationDate=int(time.time()) + 1800,
                            )
                        ]
                    )
                ),
                json.dumps(
                    dict(
                        name="wrong-domain", value="BAD_SECRET", domain=".com", path="/"
                    )
                ),
            ]
        ),
        target="",
    )
    p = preview(mixed)
    assert p["counts"] == dict(ready=3, duplicate=1, invalid=1), p["counts"]
    assert not any(
        s in json.dumps(p) for s in ["LAST_SECRET", "NETSCAPE_SECRET", "EDITOR_SECRET"]
    )
    result = confirm(mixed, p)
    assert result["applied"] == 3 and result["failed"] == 0, result
    actual = cookies()
    assert next(c for c in actual if c["name"] == "overwrite")["value"] == "LAST_SECRET"
    assert (
        next(c for c in actual if c["name"] == "netscape")["domain"] == ".check.invalid"
    )
    assert next(c for c in actual if c["name"] == "netscape")["httpOnly"] is True
    assert next(c for c in actual if c["name"] == "editor")["session"] is False
    p = preview(mixed)
    assert any(r["effect"] == "update" and r["state"] == "ready" for r in p["rows"])
    changed = {
        **mixed,
        "text": mixed["text"] + "\nCookie: another=CHANGED_SECRET",
        "target": "http://check.invalid",
    }
    confirm(changed, p, error=True, code="ci.changed")
    agent.call(
        "profile.cookies.import",
        dict(
            id=profile,
            cookies=[
                dict(
                    name="peer-after-preview",
                    value="PEER_SECRET",
                    domain="other.invalid",
                    path="/",
                )
            ],
        ),
    )
    confirm(mixed, p, error=True, code="ci.changed")
    # A 10k preview is bounded metadata, not 10k DOM rows or 10k writes.
    large = dict(
        text=json.dumps(
            [
                dict(
                    name=f"p{i}", value="TEN_K_SECRET", domain=f"h{i}.invalid", path="/"
                )
                for i in range(10000)
            ]
        ),
        target="",
    )
    begin = time.monotonic()
    p = preview(large)
    elapsed = round((time.monotonic() - begin) * 1000)
    assert p["total"] == 10000 and len(p["rows"]) == 100 and len(p["ready"]) == 10000
    assert "TEN_K_SECRET" not in json.dumps(p)
    last = preview(large, p["token"], 9900)
    assert len(last["rows"]) == 100 and last["next_offset"] is None
    confirm(large, p, error=True, code="ci.capacity")
    # Cancellation is a real concurrent IPC request. Whichever completed batch
    # wins, its true applied rows remain; no later batch is sent after ack.
    staged = dict(
        text=json.dumps(
            [
                dict(
                    name=f"cancel{i}",
                    value="BATCH_SECRET",
                    domain=f"c{i}.invalid",
                    path="/",
                )
                for i in range(1000)
            ]
        ),
        target="",
    )
    p = preview(staged)
    request = str(uuid.uuid4())
    with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
        active = pool.submit(confirm, staged, p, None, request)
        deadline = time.monotonic() + 12
        cancel_ack = False
        while time.monotonic() < deadline and not active.done():
            state = agent.call(
                "profile.cookies.status", dict(id=profile, request_id=request)
            )
            if (
                state.get("operation", {}).get("stage") == "exchanging"
                and state["operation"]["can_cancel"]
            ):
                cancel = agent.call(
                    "profile.cookies.cancel", dict(id=profile, request_id=request)
                )
                cancel_ack = cancel.get("operation", {}).get("cancel_requested", False)
                if cancel_ack:
                    break
            time.sleep(0.01)
        result = active.result(timeout=90)
    assert cancel_ack and result["reason"] == "cancelled" and result["not_run"] > 0, (
        result
    )
    actual = cookies()
    observed = [c for c in actual if c["name"].startswith("cancel")]
    assert len(observed) == result["applied"]
    assert any(
        c["name"] == "peer-after-preview" and c["value"] == "PEER_SECRET"
        for c in actual
    )
    print(
        f"COOKIE_IMPORT_RUNTIME: PASS (real mixed formats/host-only/session/expiry; read-only masked previews; duplicate last-valid; exact updates; input/jar version and replay fences; 10k preview {elapsed}ms; real cancel with {result['applied']} applied/{result['not_run']} not sent; unrelated cookies retained)",
        flush=True,
    )


def verify_export(agent, profile):
    def manage(operation, error=False, code=None):
        return agent.call("profile.cookies.manage", dict(id=profile, request_id=str(uuid.uuid4()), operation=operation), error=error, code=code)
    def preview(scope, format="json"):
        return manage(dict(action="export_preview", scope=scope, format=format))
    def read(scope, plan, format="json", **flags):
        return manage(dict(action="export_read", scope=scope, format=format, token=plan["token"], ack=True), **flags)
    def cookies():
        return agent.call("profile.cookies.export", dict(id=profile))["cookies"]
    def canonical(rows):
        return sorted(json.dumps(row,sort_keys=True) for row in rows)
    partitioned=[dict(name="export_partition",value=value,domain="cdn.third.invalid",path="/",secure=True,partitionKey=dict(topLevelSite=site,hasCrossSiteAncestor=True)) for site,value in [("https://check.invalid","SITE_EXPORT_SECRET"),("https://other.invalid","OTHER_EXPORT_SECRET")]]
    agent.call("profile.cookies.import",dict(id=profile,cookies=partitioned))
    original=cookies();all_scope=dict(kind="all")
    plan=preview(all_scope)
    assert plan["count"]==len(original) and "SECRET" not in json.dumps(plan)
    result=read(all_scope,plan)
    assert canonical(json.loads(result["text"]))==canonical(original)
    scope=dict(kind="site",url="https://www.check.invalid/")
    plan=preview(scope)
    assert plan["shared"]>=1 and plan["third_party"]==1
    result=read(scope,plan)
    rows=json.loads(result["text"])
    assert any(c["value"]=="SITE_EXPORT_SECRET" for c in rows)
    assert not any(c["value"]=="OTHER_EXPORT_SECRET" for c in rows)
    assert all(c.get("partitionKey") or c["domain"] in ["www.check.invalid",".check.invalid"] for c in rows)
    metadata=manage(dict(action="list",limit=100))
    first=metadata["records"][0];selected=dict(kind="selected",targets=[dict(id=first["id"],revision=first["revision"])])
    plan=preview(selected);assert plan["count"]==1
    assert len(json.loads(read(selected,plan)["text"]))==1
    read(selected,plan,"netscape",error=True,code="ce.changed")
    expired=json.loads(json.dumps(plan));expired["token"]["expires_at"]=0
    read(selected,expired,error=True,code="ce.expired")
    plan=preview(all_scope,"netscape");assert not plan["formats"]["netscape"]["allowed"]
    read(all_scope,plan,"netscape",error=True,code="ce.lossy")
    assert canonical(cookies())==canonical(original), "Exports never mutate the browser jar"
    plan=preview(all_scope)
    agent.call("profile.cookies.import",dict(id=profile,cookies=[dict(name="export_concurrent",value="PEER_EXPORT_SECRET",domain="other.invalid",path="/")]))
    read(all_scope,plan,error=True,code="ce.changed")
    manage(dict(action="export_preview",scope=dict(kind="site",url="https://user:secret@check.invalid/"),format="json"),error=True,code="ce.invalidSite")
    print("COOKIE_EXPORT_RUNTIME: PASS (real all/selected/site scopes; shared parent and exact schemeful third-party partitions; JSON field/value fidelity; lossy formats blocked; masked metadata tokens; expiry/format/concurrent-jar fences; original cookies unchanged)",flush=True)


def verify_short_writes():
    class Writer:
        def __init__(self, width):
            self.width = width
            self.data = bytearray()

        def write(self, data):
            count = min(len(data), self.width)
            self.data.extend(data[:count])
            return count

    data = b"request" * 150000 + b"\n"
    stream = Writer(127)
    HELPERS["write_all"](stream, data)
    assert stream.data == data
    try:
        HELPERS["write_all"](Writer(0), data)
    except OSError:
        pass
    else:
        raise AssertionError("A closed request writer must not spin")
    print(
        "IPC_SHORT_WRITE: PASS (actual shared writer, >1MiB fragmented frames and closed-stream failure)",
        flush=True,
    )


def native_linux_export(args,agent,home,profile,stack):
    import gi
    gi.require_version("Atspi","2.0")
    from gi.repository import Atspi,GLib
    helpers=runpy.run_path(str(HERE/"verify-focus.py"))
    fixture=[dict(name="linux_export",value="LINUX_EXPORT_SECRET",domain="check.invalid",path="/",expires=int(time.time())+3600)]
    agent.call("profile.cookies.import",dict(id=profile,cookies=fixture))
    original=agent.call("profile.cookies.export",dict(id=profile))["cookies"]
    nodes,button,desktop=helpers["native_linux_client"](args,agent,home,stack)
    def action(label,role=None):
        def locate():
            assert desktop.poll() is None,"Linux export desktop remains open"
            try:return next((node for node in nodes() if node.get_name()==label and (role is None or node.get_role()==role)),None)
            except GLib.GError as error:
                if error.domain!="atspi_error":raise
                return None
        node=IDENTITY["WAIT"](locate,"Linux export control "+label,20)
        if not node.get_state_set().contains(Atspi.StateType.SHOWING):node.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
        assert node.get_action_iface().do_action(0)
        return node
    source=agent.call("profiles.get",dict(id=profile))
    action(source["name"],Atspi.Role.CHECK_BOX)
    button("Websites & data").get_action_iface().do_action(0)
    action("Import / export",Atspi.Role.PAGE_TAB)
    action("Export cookies")
    button("Review export").get_action_iface().do_action(0)
    consent=f"I confirm exporting these {len(original)} records containing login data."
    action(consent,Atspi.Role.CHECK_BOX)
    button("Save file…").get_action_iface().do_action(0)
    button("Cancel").get_action_iface().do_action(0)
    def cancelled():
        try:
            for n in nodes():
                if n.get_name()=="Save cancelled; no file was written.":return True
                try:
                    text=n.get_text_iface()
                    if text and Atspi.Text.get_text(text,0,-1)=="Save cancelled; no file was written.":return True
                except GLib.GError as error:
                    if error.domain!="atspi_error":raise
        except GLib.GError as error:
            if error.domain!="atspi_error":raise
        return False
    IDENTITY["WAIT"](cancelled,"GTK cancel returns without file",15)
    action(consent,Atspi.Role.CHECK_BOX)
    button("Save file…").get_action_iface().do_action(0)
    def name_entry():
        try:
            for n in nodes():
                if n.get_editable_text_iface() and n.get_text_iface() and n.get_state_set().contains(Atspi.StateType.EDITABLE):
                    if Atspi.Text.get_text(n,0,-1)=="fury-cookies.json":return n
        except GLib.GError as error:
            if error.domain!="atspi_error":raise
        return None
    edit=IDENTITY["WAIT"](name_entry,"GTK native file name",15)
    path=home/"linux-export.json"
    assert Atspi.EditableText.set_text_contents(edit,str(path))
    button("Save").get_action_iface().do_action(0)
    IDENTITY["WAIT"](path.exists,"Actual GTK export file",20)
    data=json.loads(path.read_text(encoding="utf-8"));assert data==original
    assert agent.call("profile.cookies.export",dict(id=profile))["cookies"]==original
    print("COOKIE_EXPORT_LINUX_NATIVE: PASS (actual GTK/WebKit controls; explicit range preview and sensitive consent; GTK save dialog cancel and filename/save; actual file and independent browser unchanged readback)",flush=True)


def run(args):
    verify_short_writes()
    before = HELPERS["desktop_config_digest"]() if os.name == "nt" else None
    with (
        HELPERS["fixture_home"]("fury-cookie-import-") as directory,
        contextlib.ExitStack() as stack,
    ):
        home = Path(directory)
        origin = stack.enter_context(
            HELPERS["serve"](
                http.server.ThreadingHTTPServer(("127.0.0.1", 0), IDENTITY["Origin"])
            )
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
            profile = agent.call(
                "profiles.upsert",
                dict(
                    id="",
                    project_id=None,
                    name="Cookie import fixture",
                    notes="",
                    tags=[],
                    status="",
                    persona_id=persona,
                    fp_seed=123456789,
                    proxy_id=None,
                    allow_no_proxy=True,
                    timezone="Etc/UTC",
                    languages=["en-US", "en"],
                    start_urls=["http://check.invalid/"],
                    overrides={},
                    last_opened_at=None,
                ),
            )["id"]
            if not args.native_only:
                agent.call("profile.launch", dict(id=profile, cdp=True, headless=True))
                verify(agent, profile)
                verify_export(agent, profile)
                agent.call("profile.stop", dict(id=profile))
            if args.desktop:
                if os.name!="nt":native_linux_export(args,agent,home,profile,stack)
                else:
                    IDENTITY["native"](
                        args, agent, home, profile, "verify-cookie-export-panel.mjs" if getattr(args,"export_panel",False) else "verify-cookie-import-panel.mjs",
                        [(900,560)] if getattr(args,"compact_only",False) else None
                    )
        finally:
            if agent.process and agent.process.poll() is None:
                with contextlib.suppress(Exception):
                    for id in agent.call("status")["running"]:
                        agent.call("profile.stop", dict(id=id))
            agent.stop()
            if (home / "runtime.log").exists():
                evidence=f"cookie-{'export' if getattr(args,'export_panel',False) or (os.name!='nt' and args.desktop) else 'import'}-{os.name}-agent.log"
                (HERE.parent / "dist-win" / evidence).write_bytes(
                    (home / "runtime.log").read_bytes()
                )
    if before is not None:
        assert HELPERS["desktop_config_digest"]() == before
    print(
        "COOKIE_IMPORT_CLEANUP: PASS (owned browser/Agent/profile scratch reclaimed; user data/settings retained)",
        flush=True,
    )


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--agent", type=Path, required=True)
    p.add_argument("--core", type=Path, required=True)
    p.add_argument("--desktop", type=Path)
    p.add_argument("--native-only", action="store_true")
    p.add_argument("--export-panel", action="store_true")
    p.add_argument("--compact-only", action="store_true")
    run(p.parse_args())
