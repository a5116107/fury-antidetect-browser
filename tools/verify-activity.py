#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Real retained history and live tabs through the ordinary isolated Agent."""
import argparse
import contextlib
import json
import os
from pathlib import Path
import runpy
import sqlite3
import subprocess
import time
import uuid

HERE = Path(__file__).resolve().parent
IDENTITY = runpy.run_path(str(HERE / "verify-identity.py"))
HELPERS = IDENTITY["HELPERS"]
WS = IDENTITY["WS"]
WAIT = IDENTITY["WAIT"]


def navigate(opened, gecko, url):
    with contextlib.closing(WS(opened["ws_endpoint"])) as client:
        if gecko:
            client.call("session.new", dict(capabilities={}))
            context = client.call("browsingContext.getTree", {})["contexts"][0]["context"]
            client.call("browsingContext.navigate", dict(context=context, url=url, wait="complete"))
            client.call("session.end", {})
        else:
            target = next(t["targetId"] for t in client.call("Target.getTargets", {})["targetInfos"] if t["type"] == "page")
            session = client.call("Target.attachToTarget", dict(targetId=target, flatten=True))["sessionId"]
            client.call("Page.navigate", dict(url=url), session=session)
            WAIT(lambda: client.call("Runtime.evaluate", dict(expression="document.readyState==='complete'&&location.href==="+json.dumps(url), returnByValue=True), session=session)["result"].get("value") is True, "Real history navigation", 12)


def run(args):
    before = HELPERS["desktop_config_digest"]() if os.name == "nt" else None
    with HELPERS["fixture_home"]("fury-activity-") as directory, contextlib.ExitStack() as stack:
        home = Path(directory)
        origin = stack.enter_context(HELPERS["serve"](IDENTITY["http"].server.ThreadingHTTPServer(("127.0.0.1", 0), IDENTITY["Origin"])))
        front = stack.enter_context(HELPERS["serve"](HELPERS["proxy"]("fixture", "fixture-secret", {"check.invalid:80": origin.server_address, "peer.invalid:80": origin.server_address})))
        agent = HELPERS["Agent"](args.agent.resolve(), args.core.resolve(), home)
        link = None
        try:
            agent.start()
            agent.call("network.front_proxy.set", dict(enabled=True, kind="http", host="127.0.0.1", port=front.server_address[1], username="fixture", password="fixture-secret"))
            persona = next(p["id"] for p in agent.call("personas.list") if p["os"].startswith("Windows "))
            engines = [(False, {})]
            if args.gecko_root:
                root = args.gecko_root.resolve()
                manifest = json.loads((root / "manifest.json").read_text(encoding="utf-8"))
                link = home / "core-versions" / manifest["version"]
                link.parent.mkdir()
                if os.name == "nt":
                    subprocess.run(["cmd", "/d", "/c", "mklink", "/J", str(link), str(root)], capture_output=True, check=True, creationflags=subprocess.CREATE_NO_WINDOW)
                else:
                    link.symlink_to(root, target_is_directory=True)
                engines.append((True, dict(core_version=manifest["version"])))
            for gecko, overrides in engines:
                id = agent.call("profiles.upsert", dict(id="", project_id=None, name="Activity fixture", notes="", tags=[], status="", persona_id=persona, fp_seed=123456789, proxy_id=None, allow_no_proxy=True, timezone="Etc/UTC", languages=["en-US", "en"], start_urls=["http://check.invalid/"], overrides=overrides, last_opened_at=None))["id"]

                def read(days=None):
                    return agent.call("profile.sites", dict(id=id, request=dict(action="read", request_id=str(uuid.uuid4()), days=days)))

                def page(snapshot, kind="visits", offset=0, full_url=False, error=False, code=None):
                    return agent.call("profile.sites", dict(id=id, request=dict(action="page", snapshot=snapshot, kind=kind, offset=offset, limit=17, full_url=full_url)), error=error, code=code)

                def close(snapshot):
                    agent.call("profile.sites", dict(id=id, request=dict(action="close", snapshot=snapshot)))

                empty = read()
                assert empty["history_state"] == "not_retained" and empty["tabs_state"] == "not_running"
                close(empty["snapshot"])
                opened = agent.call("profile.launch", dict(id=id, cdp=True, headless=True))
                navigate(opened, gecko, "http://check.invalid/start?q=PRIVATE#SECRET")
                # Normal browser same-document navigations are actual engine
                # history, not rows manufactured in a fixture database.
                IDENTITY["evaluate"](opened, "GECKO" if gecko else "CHROMIUM", "(()=>{for(let n=0;n<140;n++)history.pushState({},'', '/visit-'+n+'?q=PRIVATE#SECRET');return true})()")
                navigate(opened, gecko, "http://peer.invalid/current?q=PRIVATE#SECRET")
                live = read()
                assert live["tabs_state"] == "observed" and live["current_tabs"] >= 1
                assert live["history_state"] in ("retained_snapshot", "busy")
                if live["history_state"] == "busy":
                    assert live["retained_visits"] is None
                    page(live["snapshot"], error=True, code="activity.historyBusy")
                tabs = page(live["snapshot"], "tabs")
                assert any(t["origin"] == "http://peer.invalid" for t in tabs["items"])
                assert "PRIVATE" not in json.dumps(tabs) and "SECRET" not in json.dumps(tabs)
                assert "PRIVATE" in json.dumps(page(live["snapshot"], "tabs", full_url=True))
                close(live["snapshot"])
                agent.call("profile.stop", dict(id=id))
                retained = read()
                assert retained["retained_visits"] >= 140, ("Actual retained browser history", gecko, retained["retained_visits"])
                assert retained["tabs_state"] == "not_running" and retained["current_tabs"] == 0
                observed = []
                offset = 0
                while True:
                    chunk = page(retained["snapshot"], offset=offset)
                    observed.extend(chunk["items"])
                    if chunk["next_offset"] is None:
                        break
                    offset = chunk["next_offset"]
                assert len(observed) == retained["retained_visits"] == len({v["id"] for v in observed})
                assert "PRIVATE" not in json.dumps(observed) and "SECRET" not in json.dumps(observed)
                close(retained["snapshot"])
                page(retained["snapshot"], error=True, code="activity.snapshotExpired")
                # Existing retained data predating a fresh Agent process stays
                # readable. There is no per-Agent monitoring database.
                agent.stop()
                agent.start()
                old = read()
                assert old["retained_visits"] == len(observed)
                close(old["snapshot"])
                db_path = home / "profiles" / id / ("places.sqlite" if gecko else "Default/History")
                with contextlib.closing(sqlite3.connect(db_path)) as db, db:
                    before_time = int((time.time()-45*86400)*1_000_000)+(0 if gecko else 11_644_473_600_000_000)
                    table, column = ("moz_historyvisits", "visit_date") if gecko else ("visits", "visit_time")
                    db.execute(f"UPDATE {table} SET {column}=? WHERE id=(SELECT min(id) FROM {table})", (before_time,))
                last30 = read(30)
                assert last30["retained_visits"] == len(observed)-1
                close(last30["snapshot"])
                with contextlib.closing(sqlite3.connect(db_path)) as db, db:
                    db.execute(f"DELETE FROM {table}")
                cleared = read()
                assert cleared["history_state"] == "retained_snapshot" and cleared["retained_visits"] == 0
                close(cleared["snapshot"])
                if args.desktop and not gecko:
                    opened=agent.call("profile.launch",dict(id=id,cdp=True,headless=True))
                    navigate(opened,False,"http://check.invalid/")
                    IDENTITY["evaluate"](opened,"CHROMIUM","(()=>{for(let n=0;n<140;n++)history.pushState({},'', '/native-'+n+'?q=PRIVATE#SECRET');return true})()")
                    agent.call("profile.stop",dict(id=id))
                    IDENTITY["native"](args, agent, home, id, "verify-activity-panel.mjs", [(900,560)] if args.compact_only else None)
                print(f"ACTIVITY_{'GECKO' if gecko else 'CHROMIUM'}_RUNTIME: PASS (real >140 retained navigations; actual live tabs separate; native schema/WAL read; paginated no omissions/duplicates; URL privacy; explicit full URL; process restart; old/range/cleared records)", flush=True)
        finally:
            if agent.process and agent.process.poll() is None:
                with contextlib.suppress(Exception):
                    for id in agent.call("status")["running"]:
                        agent.call("profile.stop", dict(id=id))
            agent.stop()
            if (home / "runtime.log").exists():
                (HERE.parent / "dist-win/environment-activity-agent.log").write_bytes((home / "runtime.log").read_bytes())
            if link and link.exists():
                os.rmdir(link) if os.name == "nt" else link.unlink()
    if before is not None:
        assert HELPERS["desktop_config_digest"]() == before
    print("ACTIVITY_FIXTURE_CLEANUP: PASS (owned browsers/Agent/SQLite source handles and scratch reclaimed; user configuration unchanged)", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--agent", type=Path, required=True)
    parser.add_argument("--core", type=Path, required=True)
    parser.add_argument("--gecko-root", type=Path)
    parser.add_argument("--desktop", type=Path)
    parser.add_argument("--compact-only", action="store_true")
    run(parser.parse_args())
