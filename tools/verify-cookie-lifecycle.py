#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""EW04 real managed Cookie lifecycle, using only disposable local fixtures."""
import argparse
import contextlib
import hashlib
from pathlib import Path
import runpy
import time

HERE = Path(__file__).resolve().parent
helper = runpy.run_path(str(HERE / "verify-front-proxy.py"))


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def run(args):
    agent_digest, core_digest = digest(args.agent), digest(args.core)
    before = helper["desktop_config_digest"]()
    with helper["fixture_home"]("fury-ew-cookie-") as name, contextlib.ExitStack() as stack:
        home = Path(name)
        origin = stack.enter_context(helper["serve"](helper["origin"]("203.0.113.42")))
        front = stack.enter_context(helper["serve"](helper["proxy"]("fixture-user", "fixture-secret",
                                                                  {"check.invalid:80": origin.server_address})))
        agent = helper["Agent"](args.agent.resolve(), args.core.resolve(), home)
        ids = []
        try:
            agent.start()
            agent.call("network.front_proxy.set", dict(enabled=True, kind="http", host="127.0.0.1",
                       port=front.server_address[1], username="fixture-user", password="fixture-secret"))
            persona = next(p["id"] for p in agent.call("personas.list") if p["os"].startswith("Windows "))
            for index in range(2):
                row = dict(id="", project_id=None, name=f"Cookie fixture {index}", notes="", tags=[], status="",
                           persona_id=persona, fp_seed=701 + index, proxy_id=None, timezone="Etc/UTC",
                           languages=["en-US"], overrides={}, start_urls=[], allow_no_proxy=True, last_opened_at=None)
                ids.append(agent.call("profiles.upsert", row)["id"])
            cookies = [dict(name="ew_identity", value="fixture-not-a-login", domain="check.invalid", path="/",
                            expires=int(time.time()) + 3600, httpOnly=True, secure=False, sameSite="Lax")]
            imported = agent.call("profile.cookies.import", dict(id=ids[0], cookies=cookies))
            assert imported["imported"] == 1
            assert ids[0] not in agent.call("status")["running"], "Only self-started browser closes after import"
            exported = agent.call("profile.cookies.export", dict(id=ids[0]))
            assert any(c["name"] == "ew_identity" and c["value"] == "fixture-not-a-login" for c in exported["cookies"])
            assert ids[0] not in agent.call("status")["running"]
            print("EW04_REAL_CLOSED: PASS (ordinary managed launch/import/close/reopen/readback; persistent Cookie retained)", flush=True)

            agent.call("profile.launch", dict(id=ids[0], cdp=True, headless=True))
            agent.call("profile.cookies.export", dict(id=ids[0]))
            assert ids[0] in agent.call("status")["running"], "Pre-existing browser is never closed by exchange"
            agent.call("profile.cookies.import", dict(id=ids[0], cookies=[]), error=True)
            assert ids[0] in agent.call("status")["running"], "Failed import also preserves the existing browser"
            print("EW04_REAL_RUNNING: PASS (reuse and successful/failed exchanges preserve the existing browser)", flush=True)

            agent.call("profile.launch", dict(id=ids[1], cdp=False, headless=True))
            agent.call("profile.cookies.export", dict(id=ids[1]), error=True, code="ck.debugRequired")
            assert set(ids) <= set(agent.call("status")["running"]), "Missing endpoint closes neither browser"
            agent.call("profile.stop", dict(id=ids[1]))
            agent.call("profile.stop", dict(id=ids[0]))

            agent.call("profile.cookies.import", dict(id=ids[0], cookies=[]), error=True)
            assert ids[0] not in agent.call("status")["running"], "Failed self-started exchange releases its own browser"
            print("EW04_REAL_FAILURE: PASS (missing endpoint is coded; other browser retained; failing temporary exchange closes normally)", flush=True)
            assert front.targets and set(front.targets) == {"check.invalid:80"}
        finally:
            for profile in ids:
                with contextlib.suppress(Exception):
                    agent.call("profile.stop", dict(id=profile))
            agent.stop()
    assert not home.exists(), "Task-owned browser files were reclaimed"
    assert digest(args.agent) == agent_digest and digest(args.core) == core_digest
    assert helper["desktop_config_digest"]() == before, "Original desktop preferences unchanged"
    print("EW04_REAL_CLEANUP: PASS (owned Agent/browsers/proxy/server/profile scratch reclaimed; original desktop settings unchanged)", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--agent", type=Path, required=True)
    parser.add_argument("--core", type=Path, required=True)
    run(parser.parse_args())
