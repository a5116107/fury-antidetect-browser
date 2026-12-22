#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Managed Cookie import previews and actual browser readback, isolated data."""

import argparse
import concurrent.futures
import contextlib
import http.server
import json
import math
import os
from pathlib import Path
import runpy
import sqlite3
import statistics
import time
import uuid

HERE = Path(__file__).resolve().parent
IDENTITY = runpy.run_path(str(HERE / "verify-identity.py"))
HELPERS = IDENTITY["HELPERS"]


def preview_timing_fixture():
    """Exercise both public limits without overlong individual Cookies."""
    records = [
        dict(name=f"linux_bulk_{i}", value="BULK_SECRET" + "x" * 950,
             domain=f"host{i}.invalid", path="/")
        for i in range(9998)
    ]
    records.extend([dict(records[1], value=records[1]["value"] + "last"),
                    dict(records[2], domain=".com")])
    body = json.dumps(records, separators=(",", ":"), ensure_ascii=True)
    maximum = 10 * 1024 * 1024
    assert len(body) <= maximum
    return body.ljust(maximum)


def report_preview_timing(engine, name, samples):
    assert len(samples) == 20
    ordered = sorted(samples)
    p95 = ordered[math.ceil(0.95 * len(ordered)) - 1]
    print(f"COOKIE_PREVIEW_TIMING {engine} {name}: n={len(samples)} "
          f"p50={statistics.median(ordered):.0f}ms p95={p95}ms max={ordered[-1]}ms "
          f"samples={samples}", flush=True)
    return p95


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


def verify_pending(agent, profile, home, gecko=False):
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

    def stage(rows, selected=None):
        input, plan = prepare(rows)
        request = str(uuid.uuid4())
        op = dict(action="stage",input=input,token=plan["token"],selected=plan["ready"] if selected is None else selected,ack=True)
        pending = command(op,request)["pending"]
        command(op,request,code="ck.alreadyHandled")
        assert "PENDING_SECRET" not in json.dumps(pending)
        assert not agent.call("status")["running"],"Staging must not open a browser"
        return pending

    def cancel(pending, code=None):
        return command(dict(action="cancel",version=pending["version"]),code=code)

    def actual():
        if not gecko:
            return agent.call("profile.cookies.export",dict(id=profile))["cookies"]
        rows, cursor = [], None
        while True:
            page = agent.call("profile.cookies.manage",dict(id=profile,
                request_id=str(uuid.uuid4()),operation=dict(action="list",reveal=True,cursor=cursor,limit=100)))
            assert page["complete"] is True
            rows.extend(row["cookie"] for row in page["records"])
            cursor = page["next_cursor"]
            if cursor is None:
                return rows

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

    if gecko:
        opened = agent.call("profile.launch",dict(id=profile,cdp=True,headless=True))
        wire = runpy.run_path(str(HERE/"verify-environment-data.py"))["Wire"](opened["ws_endpoint"])
        wire.call("session.new",dict(capabilities=dict(alwaysMatch={})))
        try:
            user = wire.call("browser.createUserContext")["userContext"]
            for context in ["default",user]:
                for top in [None,"https://top-a.invalid","https://top-b.invalid"]:
                    partition = dict(type="storageKey",userContext=context)
                    if top:
                        partition["sourceOrigin"] = top
                    wire.call("storage.setCookie",dict(cookie=dict(name="pending_identity",
                        value=dict(type="string",value="PENDING_SECRET_NATIVE"),domain="cookie.fixture.invalid",
                        path="/",secure=True,expiry=int(time.time())+3600),partition=partition))
        finally:
            wire.call("session.end")
            wire.close()
        originals = [row for row in actual() if row["name"] == "pending_identity"]
        assert len(originals) == 6
        updates = [dict(row,value=f"PENDING_SECRET_UPDATE_{i}") for i,row in enumerate(originals)]
        agent.call("profile.stop",dict(id=profile))
        saved = stage(updates,[1,4])
        assert [row["index"] for row in saved["rows"]] == [1,4]
        assert all("partition" in row["cookie"] and "hostOnly" in row["cookie"] for row in saved["rows"])
        opened = agent.call("profile.launch",dict(id=profile,headless=True))
        assert "ws_endpoint" not in opened and "debug_port" not in opened
        assert inspect()["state"] == "applied" and inspect()["outcome"]["applied"] == 2
        expected = list(originals)
        expected[0],expected[3] = updates[0],updates[3]
        native = [row for row in actual() if row["name"] == "pending_identity"]
        canonical = lambda rows: sorted(json.dumps(row,sort_keys=True) for row in rows)
        assert canonical(native) == canonical(expected), "Exact selected identities and all unselected native fields survive normal restart"
        print("GECKO_COOKIE_PENDING_IDENTITIES: PASS (six native keys across default/container and CHIPS; sparse selection applies after restart; four peers retained; masked scope preserves provenance)",flush=True)
        agent.call("profile.stop",dict(id=profile))

        fpi = dict(cookie("pending_fpi","PENDING_SECRET_FPI"),secure=True,
            partition=dict(type="gecko",storeId="firefox-default",firstPartyDomain="first.invalid"))
        session = dict(name="pending_session",value="PENDING_SECRET_SESSION",domain="check.invalid",path="/")
        persistent = cookie("pending_persistent","PENDING_SECRET_PERSISTENT")
        stage([fpi,session,persistent])
        agent.call("profile.launch",dict(id=profile,headless=True))
        native = {row["name"]:row for row in actual()}
        assert native["pending_fpi"]["partition"]["firstPartyDomain"] == "first.invalid"
        assert native["pending_session"]["session"] is True
        assert native["pending_persistent"]["session"] is False
        agent.call("profile.stop",dict(id=profile))
        assert next(row for row in actual() if row["name"] == "pending_persistent")["value"] == "PENDING_SECRET_PERSISTENT"
        missing = dict(fpi,name="missing_store",partition=dict(type="gecko",storeId="firefox-container-4294967294",firstPartyDomain=""))
        saved = stage([missing])
        agent.call("profile.launch",dict(id=profile,headless=True),error=True,code="cp.needsReview")
        result = inspect()
        assert result["state"] == "needs_review" and result["outcome"]["applied"] == 0
        assert not agent.call("status")["running"]
        assert not any(row["name"] == "missing_store" for row in actual())
        agent.stop();agent.start()
        agent.call("profile.launch",dict(id=profile,headless=True),error=True,code="cp.needsReview")
        cancel(saved)
        print("GECKO_COOKIE_PENDING_SOURCE: PASS (FPI identity, session flag and persistent restart retained; absent container stops and never flattens; partial receipt/restart requires review)",flush=True)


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
        cancel_latency = None
        while time.monotonic() < deadline and not active.done():
            state = agent.call(
                "profile.cookies.status", dict(id=profile, request_id=request)
            )
            if (
                state.get("operation", {}).get("stage") == "exchanging"
                and state["operation"]["can_cancel"]
            ):
                cancel_start = time.perf_counter()
                cancel = agent.call(
                    "profile.cookies.cancel", dict(id=profile, request_id=request)
                )
                cancel_ack = cancel.get("operation", {}).get("cancel_requested", False)
                if cancel_ack:
                    cancel_latency = (time.perf_counter()-cancel_start)*1000
                    break
            time.sleep(0.01)
        result = active.result(timeout=90)
    assert cancel_ack and result["reason"] == "cancelled" and result["not_run"] > 0, (
        result
    )
    assert cancel_latency <= 150, f"Cookie cancellation acknowledgement took {cancel_latency}ms"
    actual = cookies()
    observed = [c for c in actual if c["name"].startswith("cancel")]
    assert len(observed) == result["applied"]
    assert any(
        c["name"] == "peer-after-preview" and c["value"] == "PEER_SECRET"
        for c in actual
    )
    print(
        f"COOKIE_IMPORT_RUNTIME: PASS (real mixed formats/host-only/session/expiry; read-only masked previews; duplicate last-valid; exact updates; input/jar version and replay fences; 10k preview {elapsed}ms; real cancel acknowledged in {cancel_latency:.3f}ms with {result['applied']} applied/{result['not_run']} not sent; unrelated cookies retained)",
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
    linux=runpy.run_path(str(HERE/"verify-linux.py"))
    gecko=getattr(args,"gecko_root",None) is not None
    timing=getattr(args, "cookie_preview_timing", False)
    evidence = home if getattr(args, "isolated", False) else HERE.parent / "dist-win"
    if getattr(args, "isolated", False):
        args.native_log_name = None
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
    if not args.pending:
        fixture=[dict(name="linux_export",value="LINUX_EXPORT_SECRET",domain="check.invalid",path="/",expires=int(time.time())+3600)]
        agent.call("profile.cookies.import",dict(id=profile,cookies=fixture))
    nodes,button,desktop=helpers["native_linux_client"](args,agent,home,stack)
    if timing:
        def find_document():
            return next((node for node in nodes() if node.get_role()==Atspi.Role.DOCUMENT_WEB), None)
        document = IDENTITY["WAIT"](find_document, "Native Cookie timing document", 15)
        def sample_title():
            document.clear_cache()
            return document.get_name()
        IDENTITY["WAIT"](lambda: sample_title()=="Fury Cookie timing ready",
            "Cookie timing observer is embedded (use --build-ui on the first run)", 5)
        last_sample = 0
        ui_ready, ui_frame, ui_reply = [], [], []
        def next_sample():
            nonlocal last_sample
            prefix = "Fury Cookie sample "
            def read_sample():
                title = sample_title()
                if not title.startswith(prefix):
                    return None
                result = json.loads(title.removeprefix(prefix))
                return result if result["seq"] > last_sample else None
            sample = IDENTITY["WAIT"](read_sample, "Actual GTK Cookie preview frame", 25)
            assert sample["seq"] == last_sample + 1 and 0 < sample["ready"] <= sample["frame"], sample
            assert 0 < sample["reply"] <= sample["ready"], sample
            last_sample = sample["seq"]
            return sample
    def control(label,role=None,enabled=None):
        def locate():
            assert desktop.poll() is None,"Linux Cookie desktop remains open"
            try:
                matches=[node for node in nodes() if node.get_name()==label and (role is None or node.get_role() in (role if isinstance(role,tuple) else (role,)))
                         and (enabled is None or (node.get_state_set().contains(Atspi.StateType.ENABLED)
                         and node.get_state_set().contains(Atspi.StateType.SENSITIVE))==enabled)]
                return matches[-1] if matches else None
            except GLib.GError as error:
                if error.domain!="atspi_error":raise
                return None
        return IDENTITY["WAIT"](locate,"Linux Cookie control "+label,20)
    def action(label,role=None):
        node=control(label,role,True)
        if not node.get_state_set().contains(Atspi.StateType.SHOWING):node.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
        assert node.get_action_iface().do_action(0)
        return node
    def present(text):
        try:
            for node in nodes():
                # A status search must not pull the raw import textarea across
                # the accessibility bus on every poll of a large preview.
                if node.get_state_set().contains(Atspi.StateType.EDITABLE):
                    continue
                if node.get_name()==text:return True
                try:
                    content=node.get_text_iface()
                    if content:
                        end = min(Atspi.Text.get_character_count(content), 512)
                        if end and text in Atspi.Text.get_text(content, 0, end):
                            return True
                except GLib.GError as error:
                    if error.domain!="atspi_error":raise
        except GLib.GError as error:
            if error.domain!="atspi_error":raise
            assert desktop.poll() is None,"Actual native Cookie desktop remains open"
        return False
    def field(label):
        def locate():
            try:
                for node in nodes():
                    if node.get_role() in (Atspi.Role.ENTRY,Atspi.Role.TEXT) and (
                        node.get_name()==label or node.get_name().startswith(label+" ")):
                        return node
            except GLib.GError as error:
                if error.domain!="atspi_error":raise
            return None
        return IDENTITY["WAIT"](locate,"Native Cookie editable field "+label,15)
    def fill(label,value):
        node=field(label)
        linux["type_input"](desktop.pid,node,value)
        IDENTITY["WAIT"](lambda:Atspi.Text.get_text(node,0,-1)==value,"Native Cookie keyboard readback",5)
    def editor_saved():
        try:
            return present("Applied and verified by reading back.") and not any(
                node.get_name()=="Save" and node.get_role()==Atspi.Role.PUSH_BUTTON for node in nodes())
        except GLib.GError as error:
            if error.domain!="atspi_error":raise
            assert desktop.poll() is None,"Native Cookie desktop remains open while replaced accessibility nodes expire"
            return False
    def capture_failure(error_type,error,traceback):
        if error_type is not None and desktop.poll() is None:
            with contextlib.suppress(Exception):
                linux["capture_window"](desktop.pid,1280,800,evidence / "cookie-transfer-linux-failed.png")
    stack.push(capture_failure)
    source=agent.call("profiles.get",dict(id=profile))
    def open_cookies():
        # Start from the exact unselected row, not an already-visible bulk bar.
        entry=button("Cookies",source["name"])
        assert not control(source["name"],Atspi.Role.CHECK_BOX).get_state_set().contains(Atspi.StateType.CHECKED)
        assert entry.get_component_iface().grab_focus()
        linux["owned_window"](desktop.pid,key=0xff0d)
        control("Cookie manager",Atspi.Role.PAGE_TAB)
        assert not control(source["name"],Atspi.Role.CHECK_BOX).get_state_set().contains(Atspi.StateType.CHECKED)
    if args.pending:
        action(source["name"],Atspi.Role.CHECK_BOX)
        for width,height,theme in [(1280,800,"Dark"),(900,560,"Light")]:
            action("Settings");action(theme);action("Done")
            linux["capture_window"](desktop.pid,width,height,evidence / f"cookie-pending-linux-{width}-{theme.lower()}.png")
            action("Websites & data");action("Import / export",Atspi.Role.PAGE_TAB)
            action("Apply on next start")
            row=dict(name="linux_pending_"+str(width),value="LINUX_PENDING_SECRET",domain="check.invalid",path="/",expires=int(time.time())+3600)
            if gecko:
                row["partition"]=dict(type="gecko",storeId="firefox-default",firstPartyDomain="first.invalid")
            value=json.dumps([row],indent=2)+" "*(300*1024)
            fill("Paste Cookie data",value);action("Preview import")
            if gecko:
                IDENTITY["WAIT"](lambda:present("firefox-default / first.invalid"),"Native preview shows the exact first-party identity",15)
            action("Save 1 selected records for the next normal start, updating matching keys then.",Atspi.Role.CHECK_BOX)
            action("Save 1 for next start")
            IDENTITY["WAIT"](lambda:present("Waiting for normal start"),"Rendered saved pending state",15)
            saved=agent.call("profile.cookies.pending",dict(id=profile,operation=dict(action="inspect")))["pending"]
            assert saved["state"]=="queued" and saved["total"]==1 and "LINUX_PENDING_SECRET" not in json.dumps(saved)
            assert not agent.call("status")["running"]
            action("Review selected scope and row results (1)")
            if gecko:
                IDENTITY["WAIT"](lambda:present("firefox-default / first.invalid"),"Saved native scope preserves the exact first-party identity",15)
            action("Clear saved import");action("Cancel")
            IDENTITY["WAIT"](lambda:not present("Clear this saved Cookie import?"),"Native clear dialog actually closed",10)
            assert agent.call("profile.cookies.pending",dict(id=profile,operation=dict(action="inspect")))["pending"]["version"]==saved["version"]
            linux["capture_window"](desktop.pid,width,height,evidence / f"cookie-pending-linux-{width}-{theme.lower()}.png")
            action("Close");button("Start and switch",source["name"]).get_action_iface().do_action(0)
            button("Switch",source["name"])
            result=agent.call("profile.cookies.pending",dict(id=profile,operation=dict(action="inspect")))["pending"]
            assert result["version"]==saved["version"] and result["state"]=="applied",result
            cookies=actual()
            assert any(c["name"]=="linux_pending_"+str(width) and c["value"]=="LINUX_PENDING_SECRET" for c in cookies)
            if gecko:
                assert next(c for c in cookies if c["name"]==row["name"])["partition"]["firstPartyDomain"] == "first.invalid"
            action("Websites & data");action("Import / export",Atspi.Role.PAGE_TAB)
            IDENTITY["WAIT"](lambda:present("Applied and verified — will not repeat"),"Rendered applied pending state",15)
            action("Close");agent.call("profile.stop",dict(id=profile))
            button("Start and switch",source["name"])
        print("COOKIE_PENDING_LINUX_NATIVE: PASS (actual GTK/WebKit; 300 KiB draft keyboard input/readback; offline saved version/scope; cancel keeps selection; ordinary start applies; independent engine readback; two themes/1280 and 900; actual UI final status)",flush=True)
        return
    open_cookies()
    if gecko:
        action("Refresh")
        for width,height,theme in [(1280,800,"Dark"),(900,560,"Light")]:
            if width==900:
                action("Close");action("Settings");action(theme);action("Done")
                open_cookies();action("Refresh")
            linux["capture_window"](desktop.pid,width,height,evidence / f"gecko-cookie-linux-crud-{width}.png")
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
            IDENTITY["WAIT"](editor_saved,"Native Cookie editor finished saving before independent readback",25)
            original=readback(lambda rows:next((row for row in rows if row["name"]=="linux_export" and row["value"]=="LINUX_GECKO_EDIT_"+str(width)),None))
            peer={**original,"value":"LINUX_FPI_PEER_SECRET","partition":{**original["partition"],"firstPartyDomain":"first.invalid"}}
            assert agent.call("profile.cookies.manage",dict(id=profile,request_id=str(uuid.uuid4()),operation=dict(action="create",cookie=peer)))["state"]=="applied"
            action("Refresh")
            IDENTITY["WAIT"](lambda:present("firefox-default / first.invalid"),"Native same-key list distinguishes FPI peer",15)
            control("Select linux_export check.invalid / · firefox-default / first.invalid",Atspi.Role.CHECK_BOX,True)
            assert button("Edit","first.invalid").get_action_iface().do_action(0)
            IDENTITY["WAIT"](lambda:present("Partition: firefox-default / first.invalid"),"Native editor preserves exact source identity",15)
            fill("Value","LINUX_FPI_EDIT_SECRET");action("Save")
            IDENTITY["WAIT"](editor_saved,"Native scoped editor finished saving",25)
            readback(lambda rows:any(row["value"]=="LINUX_FPI_EDIT_SECRET" and row["partition"]["firstPartyDomain"]=="first.invalid" for row in rows)
                and any(row==original for row in rows))
            for confirm in [False,True]:
                assert button("Delete","first.invalid").get_action_iface().do_action(0)
                IDENTITY["WAIT"](lambda:present("linux_export · check.invalid · / · firefox-default / first.invalid"),"Native delete confirmation names exact FPI identity",15)
                assert not present("LINUX_FPI_EDIT_SECRET"),"Delete confirmation and table remain masked"
                action("Delete" if confirm else "Cancel")
                control("Add Cookie",Atspi.Role.PUSH_BUTTON,True)
                readback(lambda rows:sum(row["name"]=="linux_export" for row in rows)==(1 if confirm else 2)
                    and any(row==original for row in rows))
            print(f"GECKO_COOKIE_SCOPE_LINUX_{width}: PASS (same-name/domain/path FPI peers; list/editor/delete show exact identity; cancel writes nothing; scoped edit/delete preserve default peer)",flush=True)
        action("Delete")
        IDENTITY["WAIT"](lambda:present("Delete these 1 Cookies?"),"Actual native exact-delete confirmation",10)
        action("Delete")
        control("Add Cookie",Atspi.Role.PUSH_BUTTON,True)
        readback(lambda rows:not rows)
        cookie={**fixture[0],"value":"LINUX_EXPORT_SECRET"}
        assert agent.call("profile.cookies.manage",dict(id=profile,request_id=str(uuid.uuid4()),operation=dict(action="create",cookie=cookie)))["state"]=="applied"
        action("Refresh");readback(lambda rows:rows or False)
        print("GECKO_COOKIE_CRUD_LINUX_NATIVE: PASS (actual GTK controls, X11 keyboard edit, two sizes/themes and exact delete independently read back)",flush=True)
        # Restore the wide window before the native file-dialog journey.
        # Offscreen accessibility entries are not clickable GTK controls.
        linux["capture_window"](desktop.pid,1280,800,evidence / "gecko-cookie-linux-before-export.png")
    action("Import / export",Atspi.Role.PAGE_TAB)
    def input_value():
        return Atspi.Text.get_text(field("Paste Cookie data"),0,-1)
    def choose_file(path=None):
        action("Choose file")
        chooser=control("Open",Atspi.Role.PUSH_BUTTON)
        while chooser and chooser.get_role() not in (Atspi.Role.FILE_CHOOSER,Atspi.Role.DIALOG):
            chooser=chooser.get_parent()
        assert chooser is not None,"The actual GTK file chooser owns its Open control"
        title=chooser.get_name()
        if path is None:
            action("Cancel")
            return
        linux["owned_window"](desktop.pid,key=ord("l"),modifiers=(0xffe3,),title=title)
        def location():
            for node in nodes():
                if node.get_role() not in (Atspi.Role.ENTRY,Atspi.Role.TEXT) or not node.get_state_set().contains(Atspi.StateType.FOCUSED):continue
                parent=node.get_parent()
                while parent:
                    if parent.get_role() in (Atspi.Role.FILE_CHOOSER,Atspi.Role.DIALOG) and parent.get_name()==title:return node
                    parent=parent.get_parent()
            return None
        entry=IDENTITY["WAIT"](location,"GTK chooser keyboard location",10)
        linux["type_input"](desktop.pid,entry,str(path),window_title=title)
        action("Open")
        expected=path.read_text(encoding="utf-8")
        def loaded():
            entry=field("Paste Cookie data")
            if timing and len(expected)>1024*1024:
                # The full max-size draft is not copied through AT-SPI. The
                # actual preview and IPC regression below also check its rows.
                length=Atspi.Text.get_character_count(entry)
                return length==len(expected) and Atspi.Text.get_text(entry,0,96)==expected[:96]
            return Atspi.Text.get_text(entry,0,-1)==expected
        IDENTITY["WAIT"](loaded,"Actual chosen Cookie file readback",15)
    def preview_rows():
        return [node for node in nodes() if node.get_role()==Atspi.Role.CHECK_BOX
            and node.get_name().startswith("Select record ")]
    def masked_preview(secret):
        row=preview_rows()[0]
        while row and row.get_role()!=Atspi.Role.TABLE:row=row.get_parent()
        assert row is not None,"Actual native Cookie preview table exists"
        queue=[row]
        while queue:
            node=queue.pop()
            assert secret not in node.get_name(),"Cookie preview keeps values masked"
            text=node.get_text_iface()
            if text:assert secret not in Atspi.Text.get_text(text,0,-1),"Cookie preview exposes metadata only"
            queue.extend(node.get_child_at_index(i) for i in range(node.get_child_count()))
    def verified():
        IDENTITY["WAIT"](lambda:present("Import verified"),"Actual native Cookie import result",25)
        assert input_value()=="","Successful import releases the secret input"
    def focused_dialog():
        for node in nodes():
            if not node.get_state_set().contains(Atspi.StateType.FOCUSED):continue
            while node:
                if node.get_role()==Atspi.Role.DIALOG:return True
                node=node.get_parent()
        return False
    suffix="gecko" if gecko else "chromium"
    file=home/"cookies.txt"
    file.write_text(json.dumps([dict(name="linux_native_file",value="FILE_EARLIER",domain="check.invalid",path="/"),
        dict(name="linux_native_file",value="FILE_SELECTED",domain="check.invalid",path="/"),
        dict(name="invalid_tail",value="FILE_INVALID",domain=".com",path="/")]),encoding="utf-8")
    large=home/"bulk-cookies.txt"
    large.write_text(preview_timing_fixture() if timing else json.dumps(
        [dict(name="linux_bulk_"+str(i),value="BULK_SECRET",domain="host"+str(i)+".invalid",path="/")
         for i in range(10000)]),encoding="utf-8")
    for width,height,theme in [(1280,800,"Dark"),(900,560,"Light")]:
        action("Close");action("Settings");action(theme);action("Done")
        linux["capture_window"](desktop.pid,width,height,evidence / f"cookie-import-linux-{suffix}-{width}-shell.png")
        open_cookies();action("Import / export",Atspi.Role.PAGE_TAB)
        fill("Paste Cookie data","Cookie: discarded=DRAFT_SECRET")
        action("Cookie manager",Atspi.Role.PAGE_TAB);action("Cancel")
        assert input_value()=="Cookie: discarded=DRAFT_SECRET","Cancel tab change retains the draft"
        action("Cookie manager",Atspi.Role.PAGE_TAB);action("Discard draft")
        action("Import / export",Atspi.Role.PAGE_TAB)
        assert input_value()=="","Confirmed tab change releases the draft"
        value=f"Cookie: linux_header_{width}=HEADER_SECRET"
        fill("Paste Cookie data",value);choose_file()
        assert input_value()==value,"Cancelling the real file chooser retains input"
        before=actual()
        action("Preview import")
        control("Select record 1",Atspi.Role.CHECK_BOX,False)
        assert actual()==before,"Missing header target never writes Cookies"
        fill("Target website (required for request headers)","https://www.check.invalid/")
        action("Preview import");control("Import 1 records",Atspi.Role.PUSH_BUTTON,False)
        masked_preview("HEADER_SECRET")
        consent=control("Confirm importing 1 selected records and updating matching existing keys.",Atspi.Role.CHECK_BOX,True)
        assert consent.get_component_iface().grab_focus()
        linux["owned_window"](desktop.pid,key=ord(" "))
        IDENTITY["WAIT"](lambda:consent.get_state_set().contains(Atspi.StateType.CHECKED),"Native keyboard import consent",5)
        action("Import 1 records");verified()
        rows=readback(lambda rows:rows if any(row["name"]==f"linux_header_{width}" for row in rows) else False)
        header=next(row for row in rows if row["name"]==f"linux_header_{width}")
        assert header["value"]=="HEADER_SECRET" and header["domain"]=="www.check.invalid"
        assert header.get("session",header.get("expires") is None) is True
        if gecko:assert header["partition"]["type"]=="gecko"
        choose_file(file);action("Preview import")
        control("Select record 1",Atspi.Role.CHECK_BOX,False)
        assert control("Select record 2",Atspi.Role.CHECK_BOX,True).get_state_set().contains(Atspi.StateType.CHECKED)
        control("Select record 3",Atspi.Role.CHECK_BOX,False)
        masked_preview("FILE_")
        action("Close");action("Cancel");action("Input and target website")
        assert input_value()==file.read_text(encoding="utf-8"),"Cancelled close preserves the chosen file draft"
        action("Input and target website")
        action("Confirm importing 1 selected records and updating matching existing keys.",Atspi.Role.CHECK_BOX)
        action("Import 1 records");verified()
        rows=readback(lambda rows:rows if any(row["name"]=="linux_native_file" and row["value"]=="FILE_SELECTED" for row in rows) else False)
        assert not any(row["name"]=="invalid_tail" for row in rows)
        assert any(row["name"]==f"linux_header_{width}" and row["value"]=="HEADER_SECRET" for row in rows)
        choose_file(large)
        start_preview = control("Preview import", Atspi.Role.PUSH_BUTTON, True)
        if not start_preview.get_state_set().contains(Atspi.StateType.SHOWING):
            start_preview.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
        started=time.monotonic()
        assert start_preview.get_action_iface().do_action(0)
        IDENTITY["WAIT"](lambda:present("10000 records recognized"),"Actual native 10k preview",25)
        elapsed=round((time.monotonic()-started)*1000)
        assert {node.get_name() for node in preview_rows()}=={"Select record "+str(i) for i in range(1,101)}
        if timing:
            sample=next_sample()
            ui_ready.append(sample["ready"])
            ui_frame.append(sample["frame"])
            ui_reply.append(sample["reply"])
            print(f"COOKIE_PREVIEW_TIMING {suffix} {width} initial: "
                  f"DOM={sample['ready']}ms nextFrame={sample['frame']}ms "
                  f"reply={sample['reply']}ms AT-SPI={elapsed}ms",
                  flush=True)
            first = control("Select record 1", Atspi.Role.CHECK_BOX, True)
            def checked_first(expected):
                first.clear_cache()
                return first.get_state_set().contains(Atspi.StateType.CHECKED)==expected
            for _ in range(9):
                assert checked_first(True) and first.get_action_iface().do_action(0)
                IDENTITY["WAIT"](lambda:checked_first(False), "Refresh sample starts with an excluded row", 5)
                action("Refresh preview")
                sample=next_sample()
                assert checked_first(True),"A fresh preview rebuilt the selection"
                ui_ready.append(sample["ready"])
                ui_frame.append(sample["frame"])
                ui_reply.append(sample["reply"])
            control("Select record 2",Atspi.Role.CHECK_BOX,False)
        action("Select record 1",Atspi.Role.CHECK_BOX)
        action("Next page");control("Select record 101",Atspi.Role.CHECK_BOX,True)
        action("Previous page");first=control("Select record 1",Atspi.Role.CHECK_BOX,True)
        assert not first.get_state_set().contains(Atspi.StateType.CHECKED),"Native pagination retains exclusions"
        control(f"Import {9997 if timing else 9999} records",Atspi.Role.PUSH_BUTTON,False)
        masked_preview("BULK_SECRET")
        preview=control("Refresh preview",Atspi.Role.PUSH_BUTTON,True)
        assert preview.get_component_iface().grab_focus()
        linux["owned_window"](desktop.pid,key=0xff09)
        IDENTITY["WAIT"](focused_dialog,"Native Tab focus stays in the Cookie dialog",5)
        linux["capture_window"](desktop.pid,width,height,evidence / f"cookie-import-linux-{suffix}-{width}-large.png")
        action("Close");action("Discard draft")
        assert actual()==rows,"Discarded 10k preview does not write or clear any Cookies"
        open_cookies();action("Import / export",Atspi.Role.PAGE_TAB)
        assert input_value()=="","Reopened native import keeps no discarded secret draft"
        print(f"COOKIE_IMPORT_LINUX_NATIVE_{suffix.upper()}_{width}: PASS (actual Header target/session; GTK file and cancel; JSON content over .txt suffix; duplicate/invalid selection; keyboard consent; independent browser readback; draft cancel/discard; 10k {elapsed}ms / 100 rows; retained exclusions; masked values; Tab focus)",flush=True)
    original=readback(lambda rows:rows or False)
    linux["capture_window"](desktop.pid,1280,800,evidence / f"cookie-import-linux-{suffix}-before-export.png")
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
    data=json.loads(path.read_text(encoding="utf-8"))
    canonical=lambda rows:sorted(json.dumps(row,sort_keys=True) for row in rows)
    assert canonical(data)==canonical(original),"Saved export retains every actual Cookie field and value"
    assert canonical(actual())==canonical(original),"Export never changes the browser jar"
    print("COOKIE_EXPORT_LINUX_NATIVE: PASS (actual GTK/WebKit controls; explicit range preview and sensitive consent; GTK save dialog cancel and filename/save; actual file and independent browser unchanged readback)",flush=True)
    if timing:
        request = dict(action="import_preview", input=dict(
            text=large.read_text(encoding="utf-8"), target="https://www.check.invalid/"))
        ipc = []
        for _ in range(20):
            begin=time.monotonic()
            result=agent.call("profile.cookies.manage",dict(id=profile,
                request_id=str(uuid.uuid4()),operation=request))
            ipc.append(round((time.monotonic()-begin)*1000))
            assert result["total"]==10000 and result["counts"]==dict(ready=9998,duplicate=1,invalid=1)
            assert len(result["rows"])==100 and "BULK_SECRET" not in json.dumps(result)
        report_preview_timing(suffix, "agent_ipc", ipc)
        report_preview_timing(suffix, "gtk_ready", ui_ready)
        report_preview_timing(suffix, "gtk_reply", ui_reply)
        p95 = report_preview_timing(suffix, "gtk_next_frame", ui_frame)
        print(f"COOKIE_PREVIEW_2S {suffix}: {'MET' if p95<=2000 else 'OVER'} (running environment)", flush=True)
        assert p95 <= 2000, f"Actual {suffix} Cookie preview p95 {p95}ms exceeds 2000ms"


def run(args, *, embedded_index=None):
    verify_short_writes()
    before = HELPERS["desktop_config_digest"]() if os.name == "nt" else None
    with (
        HELPERS["fixture_home"]("fury-cookie-import-") as directory,
        contextlib.ExitStack() as stack,
    ):
        home = Path(directory)
        index = home / "index.html"
        if embedded_index is not None:
            index.write_text(embedded_index, encoding="utf-8")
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
                    verify_pending(agent,profile,home,bool(getattr(args,"gecko_root",None)))
                else:
                    agent.call("profile.launch", dict(id=profile, cdp=True, headless=True))
                    verify(agent, profile)
                    verify_export(agent, profile)
                    agent.call("profile.stop", dict(id=profile))
            if args.desktop:
                if not args.pending:
                    # Native session Cookies have no promised restart lifetime.
                    # Keep both platforms' owned run alive for readback and
                    # running-environment timings; startup is a separate cost.
                    agent.call("profile.launch",dict(id=profile,cdp=True,headless=True))
                if os.name!="nt":
                    # Close the desktop before stopping its Agent. An open
                    # client can otherwise recover/relaunch that owned service.
                    with contextlib.ExitStack() as native_stack:
                        native_linux_transfer(args,agent,home,profile,native_stack)
                else:
                    previous={key:os.environ.get(key) for key in (
                        "FURY_VERIFY_COOKIE_PENDING","FURY_COOKIE_PREVIEW_FILE","FURY_COOKIE_ISOLATED","FURY_WORKSPACE_INDEX")}
                    try:
                        if embedded_index is not None:
                            os.environ["FURY_WORKSPACE_INDEX"] = str(index)
                        if args.pending:os.environ["FURY_VERIFY_COOKIE_PENDING"]="1"
                        if getattr(args,"isolated",False):os.environ["FURY_COOKIE_ISOLATED"]="1"
                        if getattr(args,"cookie_preview_timing",False):
                            path=home/"cookie-preview-max.json"
                            path.write_text(preview_timing_fixture(),encoding="utf-8")
                            os.environ["FURY_COOKIE_PREVIEW_FILE"]=str(path)
                        IDENTITY["native"](
                            args, agent, home, profile, "verify-cookie-export-panel.mjs" if getattr(args,"export_panel",False) else "verify-cookie-import-panel.mjs",
                            [(900,560)] if getattr(args,"compact_only",False) else None
                        )
                    finally:
                        for key,value in previous.items():
                            if value is None:os.environ.pop(key,None)
                            else:os.environ[key]=value
        finally:
            if agent.process and agent.process.poll() is None:
                with contextlib.suppress(Exception):
                    for id in agent.call("status")["running"]:
                        agent.call("profile.stop", dict(id=id))
            agent.stop()
            if not getattr(args, "isolated", False) and (home / "runtime.log").exists():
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
    p.add_argument("--build-ui", action="store_true", help="Embed an isolated Vite build for the Windows native check")
    p.add_argument("--gecko-root", type=Path, help="Reuse the verified existing Camoufox tree in native transfer qualification")
    p.add_argument("--native-only", action="store_true")
    p.add_argument("--export-panel", action="store_true")
    p.add_argument("--compact-only", action="store_true")
    p.add_argument("--pending", action="store_true")
    p.add_argument("--isolated", action="store_true", help="Keep verification output in the disposable fixture")
    p.add_argument("--cookie-preview-timing", action="store_true", help="Measure the isolated native 10,000-row/10 MiB preview")
    args=p.parse_args()
    if args.cookie_preview_timing and (not (args.native_only and args.desktop and args.isolated)
            or args.pending or args.export_panel or args.compact_only):
        p.error("--cookie-preview-timing requires --native-only --desktop --isolated and both import sizes")
    if args.build_ui and (os.name != "nt" or not args.desktop or args.desktop.name != "fury-desktop.exe" or not args.native_only):
        p.error("--build-ui requires Windows --native-only --desktop .../fury-desktop.exe. For GTK use verify-focus.py --build-ui.")
    if args.gecko_root and not (args.native_only or args.pending):
        p.error("--gecko-root requires --native-only or --pending")
    # GTK's parent already built the app before entering its private HOME.
    embedded_index = None
    if args.build_ui:
        build = runpy.run_path(str(HERE / "verify-group-tree.py"))["build_embedded_ui"]
        embedded_index = build(args.desktop, False)
    run(args, embedded_index=embedded_index)
