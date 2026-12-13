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
import sqlite3
import time
import uuid

HERE = Path(__file__).resolve().parent
IDENTITY = runpy.run_path(str(HERE / "verify-identity.py"))
HELPERS = IDENTITY["HELPERS"]


class PendingOrigin(IDENTITY["Origin"]):
    """A fixture page can mutate its own peer Cookie during a managed batch."""
    def do_GET(self):
        if self.path != "/pending-mutation":
            return super().do_GET()
        body = b'''<!doctype html><title>Pending Cookie fixture</title><script>
        const check=setInterval(()=>{if(document.cookie.includes('pending_bulk_0=')){
          document.cookie='retained_peer=PAGE_CHANGED; Path=/; SameSite=Lax';clearInterval(check);
        }},1);</script>'''
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.end_headers()
        self.wfile.write(body)


def verify_pending(agent, profile, home):
    def command(operation, request=None, code=None):
        return agent.call("profile.cookies.pending", dict(id=profile,
            request_id=request or str(uuid.uuid4()), operation=operation), error=code is not None, code=code)

    def inspect():
        return command(dict(action="inspect"))["pending"]

    def prepare(rows):
        input = dict(text=json.dumps(rows),target="")
        plan = command(dict(action="preview",input=input))
        assert "PENDING_SECRET" not in json.dumps(plan)
        return input, plan

    def stage(rows):
        input, plan = prepare(rows)
        request = str(uuid.uuid4())
        op = dict(action="stage",input=input,token=plan["token"],selected=plan["ready"],ack=True)
        pending = command(op,request)["pending"]
        command(op,request,code="ck.alreadyHandled")
        assert "PENDING_SECRET" not in json.dumps(pending)
        assert not agent.call("status")["running"],"Staging must not open a browser"
        return pending

    def cancel(pending, code=None):
        return command(dict(action="cancel",version=pending["version"]),code=code)

    def actual():
        return agent.call("profile.cookies.export",dict(id=profile))["cookies"]

    def cookie(name,value,domain="check.invalid",expires=None):
        return dict(name=name,value=value,domain=domain,path="/",expires=expires or int(time.time())+3600)

    assert inspect() is None
    peer = cookie("retained_peer","PENDING_SECRET_PEER")
    agent.call("profile.cookies.import",dict(id=profile,cookies=[peer]))
    rows = [cookie("queued","PENDING_SECRET_OLD"),cookie("queued","PENDING_SECRET_NEW"),
            cookie("queued_other","PENDING_SECRET_OTHER","other.invalid")]
    input, plan = prepare(rows)
    assert plan["ready"] == [2,3] and plan["capacity_checked"] is False
    command(dict(action="stage",input=input,token=plan["token"],selected=[2,3],ack=False),code="cp.confirmRequired")
    changed = dict(input,text=input["text"].replace("PENDING_SECRET_NEW","PENDING_SECRET_TAMPERED"))
    command(dict(action="stage",input=changed,token=plan["token"],selected=[2,3],ack=True),code="ci.changed")
    saved = stage(rows)
    assert saved["state"] == "queued" and saved["total"] == 2
    assert [row["index"] for row in saved["rows"]] == [2,3]
    with contextlib.closing(sqlite3.connect(home/"fury.db")) as db:
        sealed = db.execute("SELECT value FROM agent_settings WHERE key=?",("cookie_pending:"+profile,)).fetchone()[0]
    assert sealed.startswith("fury:v1:") and "PENDING_SECRET" not in sealed
    assert not any(c["name"] == "queued" for c in actual())
    assert inspect()["version"] == saved["version"] and inspect()["state"] == "queued"
    assert not agent.call("status")["running"],"Temporary export closes normally and never consumes pending work"
    agent.stop();agent.start()
    assert inspect()["version"] == saved["version"]
    opened = agent.call("profile.launch",dict(id=profile,headless=True))
    assert "ws_endpoint" not in opened and "debug_port" not in opened,"Internal import does not expose a caller-unrequested endpoint"
    result = inspect()
    assert result["state"] == "applied" and result["outcome"]["applied"] == 2,result
    assert [row["index"] for row in result["outcome"]["results"]] == [2,3]
    cookies = {c["name"]:c["value"] for c in actual()}
    assert cookies["queued"] == "PENDING_SECRET_NEW" and cookies["retained_peer"] == "PENDING_SECRET_PEER"
    agent.call("profile.cookies.import",dict(id=profile,cookies=[cookie("queued","PENDING_SECRET_AFTER")]))
    agent.call("profile.stop",dict(id=profile))
    agent.call("profile.launch",dict(id=profile,headless=True,cdp=True))
    assert next(c["value"] for c in actual() if c["name"]=="queued") == "PENDING_SECRET_AFTER","Normal relaunch must not replay the completed version"
    agent.call("profile.stop",dict(id=profile))
    marker=home/"profiles"/profile/"pending-owned-marker"
    marker.write_text("OWNED_PROFILE_DATA",encoding="utf-8")
    agent.call("profiles.purge",dict(id=profile),error=True)
    assert marker.read_text(encoding="utf-8")=="OWNED_PROFILE_DATA"
    assert agent.call("profiles.get",dict(id=profile))["id"]==profile
    print("COOKIE_PENDING_PURGE_GUARD: PASS (actual IPC refuses live-profile purge; original directory marker and profile record retained)",flush=True)
    print("COOKIE_PENDING_START: PASS (encrypted selected rows; no staging launch; temporary export preserves queue; Agent restart; normal start applies once; source indices and original peer retained; internal endpoint not returned)",flush=True)

    saved = stage([cookie("cancelled","PENDING_SECRET_CANCEL")])
    cancel(dict(version=str(uuid.uuid4())),code="cp.changed")
    assert inspect()["state"] == "queued"
    cancel(saved);assert inspect()["state"] == "cancelled"
    fresh = stage([cookie("fresh","PENDING_SECRET_FRESH")])
    cancel(saved,code="cp.changed")
    assert inspect()["version"] == fresh["version"]
    spec = agent.call("profiles.get",dict(id=profile))
    spec["name"] = "Renamed pending fixture"
    agent.call("profiles.upsert",spec)
    assert inspect()["valid"] is True
    # Ordinary profile edits deliberately preserve fp_seed. Change an allowed
    # fingerprint field instead of claiming this legacy write reseeded it.
    seed=spec["fp_seed"];spec["fp_seed"]+=1
    agent.call("profiles.upsert",spec)
    spec=agent.call("profiles.get",dict(id=profile))
    assert spec["fp_seed"]==seed and inspect()["valid"] is True
    spec["languages"]=["fr-FR","fr"]
    agent.call("profiles.upsert",spec)
    assert inspect()["valid"] is False
    agent.call("profile.launch",dict(id=profile,headless=True),error=True,code="cp.invalidated")
    assert not agent.call("status")["running"]
    cancel(fresh)
    agent.call("profile.cookies.pending",dict(id=profile,server=dict(url="http://127.0.0.1:1",token="fixture"),
        operation=dict(action="inspect")),error=True,code="ck.accessUnavailable")
    print("COOKIE_PENDING_VERSION: PASS (stale cancel denied; new version retained; rename preserved; changed fingerprint blocks normal launch; team actor never falls back to local)",flush=True)

    expires = int(time.time())+3
    saved = stage([cookie("expired_before_start","PENDING_SECRET_EXPIRED",expires=expires)])
    time.sleep(max(0,expires-time.time()+0.1))
    agent.call("profile.launch",dict(id=profile,headless=True),error=True,code="cp.needsReview")
    result=inspect()
    assert result["state"] == "needs_review" and result["outcome"]["not_run"] == 1,result
    assert result["outcome"]["failed"] == 0
    assert not agent.call("status")["running"]
    agent.stop();agent.start()
    agent.call("profile.launch",dict(id=profile,headless=True),error=True,code="cp.needsReview")
    assert not any(c["name"]=="expired_before_start" for c in actual())
    cancel(saved)
    print("COOKIE_PENDING_RECOVERY: PASS (startup revalidates expiry; truthful unsent result; normal cleanup; restart never blindly repeats; temporary inspection remains usable)",flush=True)

    spec=agent.call("profiles.get",dict(id=profile));spec["start_urls"]=["http://check.invalid/pending-mutation"]
    agent.call("profiles.upsert",spec)
    bulk=[cookie("pending_bulk_"+str(i),"PENDING_SECRET_BULK",
        "check.invalid" if i<100 else "pending-"+str(i)+".invalid") for i in range(500)]
    saved=stage(bulk)
    agent.call("profile.launch",dict(id=profile,headless=True),error=True,code="cp.needsReview")
    result=inspect();outcome=result["outcome"]
    assert 0<outcome["applied"]<500 and outcome["not_run"]>0,result
    assert outcome["reason"] in ("changed","peers_changed"),result
    page=command(dict(action="inspect",offset=100))["pending"]
    assert len(page["rows"])==100 and page["rows"][0]["index"]==101 and page["total"]==500
    assert page["outcome"]["applied"]==outcome["applied"] and page["outcome"]["results"][0]["index"]==101
    current={c["name"]:c["value"] for c in actual()}
    assert current["retained_peer"]=="PAGE_CHANGED"
    assert current["queued"]=="PENDING_SECRET_AFTER"
    assert not agent.call("status")["running"]
    assert "PENDING_SECRET" not in json.dumps(result)
    cancel(saved)
    spec["start_urls"]=["http://check.invalid/"];agent.call("profiles.upsert",spec)
    print("COOKIE_PENDING_PARTIAL: PASS (actual page mutates peer during startup; verified and unsent counts retained; normal close; no peer clearing or automatic replay)",flush=True)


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


def native_linux_transfer(args,agent,home,profile,stack):
    import gi
    gi.require_version("Atspi","2.0")
    from gi.repository import Atspi,GLib
    helpers=runpy.run_path(str(HERE/"verify-focus.py"))
    gecko=getattr(args,"gecko_root",None) is not None
    def actual():
        if gecko:
            return [row["cookie"] for row in agent.call("profile.cookies.manage",dict(id=profile,
                request_id=str(uuid.uuid4()),operation=dict(action="list",reveal=True)))["records"]]
        return agent.call("profile.cookies.export",dict(id=profile))["cookies"]
    def readback(check):
        def attempt():
            try:return check(actual())
            except AssertionError as error:
                if str(error)!="profile.operationBusy":raise
                return False
        return IDENTITY["WAIT"](attempt,"Actual native Cookie operation completes before independent readback",25)
    original=[]
    if not args.pending:
        fixture=[dict(name="linux_export",value="LINUX_EXPORT_SECRET",domain="check.invalid",path="/",expires=int(time.time())+3600)]
        agent.call("profile.cookies.import",dict(id=profile,cookies=fixture))
        original=actual()
    nodes,button,desktop=helpers["native_linux_client"](args,agent,home,stack)
    def action(label,role=None):
        def locate():
            assert desktop.poll() is None,"Linux Cookie desktop remains open"
            try:
                matches=[node for node in nodes() if node.get_name()==label and (role is None or node.get_role()==role)
                         and node.get_state_set().contains(Atspi.StateType.ENABLED)
                         and node.get_state_set().contains(Atspi.StateType.SENSITIVE)]
                return matches[-1] if matches else None
            except GLib.GError as error:
                if error.domain!="atspi_error":raise
                return None
        node=IDENTITY["WAIT"](locate,"Linux Cookie control "+label,20)
        if not node.get_state_set().contains(Atspi.StateType.SHOWING):node.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
        assert node.get_action_iface().do_action(0)
        return node
    source=agent.call("profiles.get",dict(id=profile))
    action(source["name"],Atspi.Role.CHECK_BOX)
    if args.pending:
        linux=runpy.run_path(str(HERE/"verify-linux.py"))
        def visible(text):
            try:
                current=nodes()
            except GLib.GError as error:
                if error.domain!="atspi_error":raise
                assert desktop.poll() is None,"Actual native Cookie desktop remains open"
                return False
            for node in current:
                if not node.get_state_set().contains(Atspi.StateType.SHOWING):continue
                if node.get_name()==text:return True
                try:
                    content=node.get_text_iface()
                    if content and text in Atspi.Text.get_text(content,0,-1):return True
                except GLib.GError as error:
                    if error.domain!="atspi_error":raise
            return False
        def fill(label,value):
            control=IDENTITY["WAIT"](lambda:next((node for node in nodes() if node.get_name()==label and node.get_role() in (Atspi.Role.ENTRY,Atspi.Role.TEXT)),None),"Native Cookie input "+label,15)
            linux["type_input"](desktop.pid,control,value)
            IDENTITY["WAIT"](lambda:Atspi.Text.get_text(control,0,-1)==value,"Cookie input readback",5)
        for width,height,theme in [(1280,800,"Dark"),(900,560,"Light")]:
            action("Settings");action(theme);action("Done")
            linux["capture_window"](desktop.pid,width,height,HERE.parent/"dist-win"/f"cookie-pending-linux-{width}-{theme.lower()}.png")
            action("Websites & data");action("Import / export",Atspi.Role.PAGE_TAB)
            action("Apply on next start")
            value=json.dumps([dict(name="linux_pending_"+str(width),value="LINUX_PENDING_SECRET",domain="check.invalid",path="/",expires=int(time.time())+3600)])
            fill("Paste Cookie data",value);action("Preview import")
            action("Save 1 selected records for the next normal start, updating matching keys then.",Atspi.Role.CHECK_BOX)
            action("Save 1 for next start")
            IDENTITY["WAIT"](lambda:visible("Waiting for normal start"),"Visible saved pending state",15)
            saved=agent.call("profile.cookies.pending",dict(id=profile,operation=dict(action="inspect")))["pending"]
            assert saved["state"]=="queued" and saved["total"]==1 and "LINUX_PENDING_SECRET" not in json.dumps(saved)
            assert not agent.call("status")["running"]
            action("Review selected scope and row results (1)")
            action("Clear saved import");action("Cancel")
            IDENTITY["WAIT"](lambda:not visible("Clear this saved Cookie import?"),"Native clear dialog actually closed",10)
            assert agent.call("profile.cookies.pending",dict(id=profile,operation=dict(action="inspect")))["pending"]["version"]==saved["version"]
            linux["capture_window"](desktop.pid,width,height,HERE.parent/"dist-win"/f"cookie-pending-linux-{width}-{theme.lower()}.png")
            action("Close");button("Start and switch",source["name"]).get_action_iface().do_action(0)
            button("Switch",source["name"])
            result=agent.call("profile.cookies.pending",dict(id=profile,operation=dict(action="inspect")))["pending"]
            assert result["version"]==saved["version"] and result["state"]=="applied",result
            cookies=agent.call("profile.cookies.export",dict(id=profile))["cookies"]
            assert any(c["name"]=="linux_pending_"+str(width) and c["value"]=="LINUX_PENDING_SECRET" for c in cookies)
            action("Websites & data");action("Import / export",Atspi.Role.PAGE_TAB)
            IDENTITY["WAIT"](lambda:visible("Applied and verified — will not repeat"),"Visible applied pending state",15)
            action("Close");agent.call("profile.stop",dict(id=profile))
            button("Start and switch",source["name"])
        print("COOKIE_PENDING_LINUX_NATIVE: PASS (actual GTK/WebKit; X11 keyboard input/readback; offline saved version/scope; cancel keeps selection; ordinary start applies; independent engine readback; two themes/1280 and 900; actual UI final status)",flush=True)
        return
    button("Websites & data").get_action_iface().do_action(0)
    if gecko:
        linux=runpy.run_path(str(HERE/"verify-linux.py"))
        action("Refresh")
        def fill(label,value):
            control=IDENTITY["WAIT"](lambda:next((node for node in nodes()
                if node.get_name()==label and node.get_role() in (Atspi.Role.ENTRY,Atspi.Role.TEXT)),None),"Native Cookie field "+label,15)
            linux["type_input"](desktop.pid,control,value)
            IDENTITY["WAIT"](lambda:Atspi.Text.get_text(control,0,-1)==value,"Native Cookie keyboard readback",5)
        for width,height,theme in [(1280,800,"Dark"),(900,560,"Light")]:
            if width==900:
                action("Close");action("Settings");action(theme);action("Done")
                action("Websites & data");action("Refresh")
            linux["capture_window"](desktop.pid,width,height,HERE.parent/"dist-win"/f"gecko-cookie-linux-crud-{width}.png")
            def edit_ready():
                try:
                    node=button("Edit","linux_export")
                    return node if node.get_state_set().contains(Atspi.StateType.ENABLED) else None
                except GLib.GError as error:
                    if error.domain!="atspi_error":raise
                    return None
            edit=IDENTITY["WAIT"](edit_ready,"Actual native Cookie row finished loading",20)
            assert edit.get_action_iface().do_action(0)
            fill("Value","LINUX_GECKO_EDIT_"+str(width));action("Save")
            readback(lambda rows:rows and rows[0]["value"]=="LINUX_GECKO_EDIT_"+str(width))
        action("Delete")
        action("Delete")
        readback(lambda rows:not rows)
        cookie={**fixture[0],"value":"LINUX_EXPORT_SECRET"}
        assert agent.call("profile.cookies.manage",dict(id=profile,request_id=str(uuid.uuid4()),operation=dict(action="create",cookie=cookie)))["state"]=="applied"
        action("Refresh");original=readback(lambda rows:rows or False)
        print("GECKO_COOKIE_CRUD_LINUX_NATIVE: PASS (actual GTK controls, X11 keyboard edit, two sizes/themes and exact delete independently read back)",flush=True)
        # Restore the wide window before the native file-dialog journey.
        # Offscreen accessibility entries are not clickable GTK controls.
        linux["capture_window"](desktop.pid,1280,800,HERE.parent/"dist-win"/"gecko-cookie-linux-before-export.png")
    action("Import / export",Atspi.Role.PAGE_TAB)
    if gecko:
        action("Import cookies")
        value=json.dumps([dict(name="linux_native_import",value="LINUX_EARLIER",domain="check.invalid",path="/"),
            dict(name="linux_native_import",value="LINUX_SELECTED",domain="check.invalid",path="/"),
            dict(name="invalid_tail",value="LINUX_INVALID",domain=".com",path="/")])
        fill("Paste Cookie data",value);action("Preview import")
        action("Confirm importing 1 selected records and updating matching existing keys.",Atspi.Role.CHECK_BOX)
        action("Import 1 records")
        readback(lambda rows:any(row["name"]=="linux_native_import" and row["value"]=="LINUX_SELECTED"
            and row["partition"]["type"]=="gecko" and row["session"] is True for row in rows))
        original=actual()
        assert len(original)==2 and not any(row["name"]=="invalid_tail" for row in original)
        print("GECKO_COOKIE_IMPORT_LINUX_NATIVE: PASS (actual X11 typed JSON, duplicate/invalid preview, explicit confirmation, selected write and independent native session/provenance readback)",flush=True)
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
    assert actual()==original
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
                http.server.ThreadingHTTPServer(("127.0.0.1", 0), PendingOrigin if args.pending else IDENTITY["Origin"])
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
            if getattr(args,"gecko_root",None):
                stack.enter_context(HELPERS["fixture_core"](home,args.gecko_root))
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
                    overrides={"core_version":"camoufox-159.0-beta.43"} if getattr(args,"gecko_root",None) else {},
                    last_opened_at=None,
                ),
            )["id"]
            if not args.native_only:
                if args.pending:
                    verify_pending(agent,profile,home)
                else:
                    agent.call("profile.launch", dict(id=profile, cdp=True, headless=True))
                    verify(agent, profile)
                    verify_export(agent, profile)
                    agent.call("profile.stop", dict(id=profile))
            if args.desktop:
                if getattr(args,"gecko_root",None):
                    # Native session Cookies have no promised restart lifetime.
                    # Keep this owned run alive while verifying UI readback.
                    agent.call("profile.launch",dict(id=profile,cdp=True,headless=True))
                if os.name!="nt":native_linux_transfer(args,agent,home,profile,stack)
                else:
                    previous=os.environ.get("FURY_VERIFY_COOKIE_PENDING")
                    try:
                        if args.pending:os.environ["FURY_VERIFY_COOKIE_PENDING"]="1"
                        IDENTITY["native"](
                            args, agent, home, profile, "verify-cookie-export-panel.mjs" if getattr(args,"export_panel",False) else "verify-cookie-import-panel.mjs",
                            [(900,560)] if getattr(args,"compact_only",False) else None
                        )
                    finally:
                        if previous is None:os.environ.pop("FURY_VERIFY_COOKIE_PENDING",None)
                        else:os.environ["FURY_VERIFY_COOKIE_PENDING"]=previous
        finally:
            if agent.process and agent.process.poll() is None:
                with contextlib.suppress(Exception):
                    for id in agent.call("status")["running"]:
                        agent.call("profile.stop", dict(id=id))
            agent.stop()
            if (home / "runtime.log").exists():
                evidence=f"cookie-{'pending' if args.pending else 'export' if getattr(args,'export_panel',False) or (os.name!='nt' and args.desktop) else 'import'}-{os.name}-agent.log"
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
    p.add_argument("--gecko-root", type=Path, help="Reuse the verified existing Camoufox tree in native transfer qualification")
    p.add_argument("--native-only", action="store_true")
    p.add_argument("--export-panel", action="store_true")
    p.add_argument("--compact-only", action="store_true")
    p.add_argument("--pending", action="store_true")
    args=p.parse_args()
    if args.gecko_root and (not args.native_only or args.pending):
        p.error("--gecko-root requires --native-only; native next-start qualification remains separate")
    run(args)
