#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""EW04 real managed Cookie lifecycle, using only disposable local fixtures."""
import argparse
import concurrent.futures
import contextlib
import hashlib
import json
import os
import stat
import subprocess
from pathlib import Path
import runpy
import time
import uuid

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
        exit_proxy = stack.enter_context(helper["serve"](helper["proxy"]("exit-user", "exit-secret",
                                                                       {"check.invalid:80": origin.server_address})))
        exit_name = f"exit.invalid:{exit_proxy.server_address[1]}"
        front = stack.enter_context(helper["serve"](helper["proxy"]("fixture-user", "fixture-secret",
                                                                  {"check.invalid:80": origin.server_address,
                                                                   exit_name: exit_proxy.server_address})))
        agent = helper["Agent"](args.agent.resolve(), args.core.resolve(), home)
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

                agent.call("profile.launch", dict(id=ids[0], cdp=True, headless=True))
                agent.call("profile.cookies.export", dict(id=ids[0]))
                assert ids[0] in agent.call("status")["running"], "Pre-existing browser is never closed by exchange"
                agent.call("profile.cookies.import", dict(id=ids[0], cookies=[]), error=True)
                assert ids[0] in agent.call("status")["running"], "Failed import also preserves the existing browser"
                print(f"EW04_REAL_{engine}_RUNNING: PASS (reuse and successful/failed exchanges preserve the existing browser)", flush=True)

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
    assert helper["desktop_config_digest"]() == before, "Original desktop preferences unchanged"
    print("EW04_REAL_CLEANUP: PASS (owned Agent/browsers/proxy/server/profile scratch reclaimed; original desktop settings unchanged)", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--agent", type=Path, required=True)
    parser.add_argument("--core", type=Path, required=True)
    parser.add_argument("--gecko-root", type=Path, help="Reuse a verified installed Camoufox tree through an owned directory link")
    run(parser.parse_args())
