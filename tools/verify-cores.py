#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Real two-version manager/launch lifecycle, isolated from operator data."""

import argparse
import sys
import contextlib
import json
from pathlib import Path
import runpy
import subprocess
import time
import urllib.request

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
sys.stderr.reconfigure(encoding="utf-8", errors="replace")
health = runpy.run_path(str(Path(__file__).with_name("verify-health.py")))
helpers = health["helpers"]


def wait(check, label, timeout=180):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = check()
        if value:
            return value
        time.sleep(0.15)
    raise AssertionError(label)


def run(args):
    assert all(p.is_file() for p in [args.agent, args.core, args.archive]), (
        "Use existing verified artifacts"
    )
    with (
        helpers["fixture_home"]("fury-cores-") as temporary,
        contextlib.ExitStack() as stack,
    ):
        home = Path(temporary)
        app = None
        log = None
        profiles = []
        origin = stack.enter_context(
            helpers["serve"](helpers["Server"](("127.0.0.1", 0), health["Origin"]))
        )
        exit = stack.enter_context(
            helpers["serve"](
                helpers["proxy"](
                    "exit-user", "exit-pass", health["Routes"](origin.server_address)
                )
            )
        )
        route = f"exit.invalid:{exit.server_address[1]}"
        front = stack.enter_context(
            helpers["serve"](
                helpers["proxy"](
                    "front-user", "front-pass", {route: exit.server_address}
                )
            )
        )
        agent = helpers["Agent"](args.agent.resolve(), args.core.resolve(), home)
        agent.env["FURY_IP_CHECK"] = "http://check.invalid/ip"

        def status():
            return agent.call("core.downloadStatus")

        def install(path):
            agent.call(
                "core.installVersion", dict(version="157.0.8103.39", path=str(path))
            )
            return wait(
                lambda: status() if not status()["running"] else None,
                "Managed install finishes",
            )

        try:
            agent.start()
            rows = agent.call("core.versions")
            assert any(
                r["version"] == "158.0.8127.89" and not r["managed"]
                for r in rows["installed"]
            )
            bad = home / "bad.tar.xz"
            bad.write_bytes(b"truncated archive")
            report = install(bad)
            assert (
                report["stage"] == "failed" and "core.sizeMismatch" in report["error"]
            )
            assert not (home / "core-versions/157.0.8103.39").exists()
            assert not (home / "core-download.incoming").exists()
            report = install(args.archive.resolve())
            assert report["stage"] == "complete", report
            manifest = home / "core-versions/157.0.8103.39/manifest.json"
            before = manifest.stat().st_mtime_ns
            assert install(args.archive.resolve())["stage"] == "complete"
            assert manifest.stat().st_mtime_ns == before
            print(
                "CORE_MANAGER_INSTALL: PASS (bad-size rejection; explicit verified 157 import; persistent manifest; repeat reuses exact version; scratch reclaimed)",
                flush=True,
            )
            agent.call(
                "network.front_proxy.set",
                dict(
                    enabled=True,
                    kind="http",
                    host="127.0.0.1",
                    port=front.server_address[1],
                    username="front-user",
                    password="front-pass",
                    clear_auth=False,
                ),
            )
            proxy = agent.call(
                "proxies.upsert",
                dict(
                    id="",
                    name="Core exit",
                    kind="http",
                    host="exit.invalid",
                    port=exit.server_address[1],
                    username="exit-user",
                    password="exit-pass",
                    checker_url="http://check.invalid/ip",
                ),
            )["id"]
            persona = next(
                p for p in agent.call("personas.list") if p["os"].startswith("Windows ")
            )
            originals = []
            launches = []
            for n, version in enumerate(["157.0.8103.39", "158.0.8127.89"]):
                value = dict(
                    id="",
                    project_id=None,
                    name="Core fixture " + str(n),
                    notes="",
                    tags=[],
                    status="",
                    persona_id=persona["id"],
                    fp_seed=17 + n,
                    proxy_id=proxy,
                    timezone="Etc/UTC",
                    languages=["en-US", "en"],
                    overrides={"core_version": version},
                    start_urls=["http://check.invalid/business"],
                    allow_no_proxy=False,
                    last_opened_at=None,
                )
                value["id"] = agent.call("profiles.upsert", value)["id"]
                profiles.append(value["id"])
                originals.append(value)
                launches.append(
                    agent.call(
                        "profile.launch",
                        dict(id=value["id"], cdp=True, background=True),
                    )
                )
                agent.call(
                    "page.navigate", dict(id=value["id"], url=launches[-1]["probe_url"])
                )
            assert len(agent.call("status")["running"]) == 2
            subprocess.run(
                [
                    "node",
                    str(Path(__file__).with_suffix(".mjs")),
                    "--engines",
                    *[launch["ws_endpoint"] for launch in launches],
                ],
                check=True,
                timeout=55,
            )
            anchors = {}
            for pid in profiles:
                agent.call("profile.health.run", dict(id=pid))
                report = wait(
                    lambda: health["await_report"](agent, pid),
                    "Pinned version real health",
                )
                assert report["state"] == "complete"
                assert health["item"](report, "core")["verdict"] == "pass"
                assert health["item"](report, "exit")["verdict"] == "pass"
                assert (
                    health["item"](report, "fingerprint")["code"] == "fingerprintFirst"
                ), report
                anchors[pid] = report["fingerprint"]
            for pid in profiles:
                agent.call("profile.stop", dict(id=pid))
            task = agent.call(
                "farm.create",
                dict(
                    spec=dict(
                        action="health",
                        once_at_ms=int(time.time() * 1000),
                        close_after=True,
                        name="Pinned engine task",
                        urls=[],
                        days=1,
                        sites_per_day=[1, 1],
                        hours=[0, 24],
                        dwell_seconds=[1, 1],
                        follow_link=False,
                        at_once=1,
                        set_stage=False,
                    ),
                    targets=[
                        dict(
                            id=profiles[0],
                            name="Core fixture 0",
                            origin="local",
                            timezone="Etc/UTC",
                        )
                    ],
                ),
            )["id"]

            def task_done():
                row = next(
                    r for r in agent.call("farm.list")["farms"] if r["id"] == task
                )
                return (
                    row
                    if row["history"] and row["history"][-1]["state"] != "running"
                    else None
                )

            row = wait(task_done, "Task center runs the pinned 157 engine")
            assert row["history"][-1]["state"] == "done", row["history"][-1]
            assert agent.call("profile.health.history", dict(id=profiles[0]))[0][
                "browser_version"
            ].endswith("157.0.8103.39")
            scheduled = agent.call("profile.health.history", dict(id=profiles[0]))[0]
            assert (
                health["item"](scheduled, "fingerprint")["code"] == "fingerprintMatches"
            ), scheduled
            assert scheduled["fingerprint"] == anchors[profiles[0]]
            # Keep the active-version change assertion on a real live browser.
            agent.call(
                "profile.launch", dict(id=profiles[0], cdp=True, background=True)
            )
            print(
                "CORE_TASK_INTEGRATION: PASS (existing scheduler starts pinned 157, writes matching real browser report and releases the owned browser)",
                flush=True,
            )
            agent.call(
                "core.removeVersion",
                dict(version="157.0.8103.39"),
                error=True,
                code="core.referenced",
            )
            agent.call(
                "profiles.upsert",
                {**originals[0], "overrides": {"core_version": "158.0.8127.89"}},
                error=True,
                code="core.inUse",
            )
            for pid in profiles:
                agent.call("profile.stop", dict(id=pid))
            agent.stop()
            agent.start()
            rows = agent.call("profiles.list")
            assert {r["overrides"]["core_version"] for r in rows} == {
                "157.0.8103.39",
                "158.0.8127.89",
            }
            assert any(
                r["managed"] and r["valid"] and r["references"] == 1
                for r in agent.call("core.versions")["installed"]
            )
            print(
                "CORE_PROFILE_PIN: PASS (157/158 actual simultaneous engines; UA and full Client Hints match; real two-hop health expected versions; save/restart; active/reference guards)",
                flush=True,
            )
            pid = profiles[0]
            original_dir = home / "profiles" / pid
            marker = original_dir / "fixture-preserved.txt"
            marker.write_bytes(b"PRE_SWITCH_STATE")
            cookie = original_dir / "Default/Network/Cookies"
            import hashlib

            before_cookie = (
                hashlib.sha256(cookie.read_bytes()).hexdigest()
                if cookie.exists()
                else None
            )
            agent.call(
                "core.switchProfile",
                dict(id=pid, version="158.0.8127.89", ack=False),
                error=True,
                code="core.confirmRequired",
            )
            agent.call(
                "core.switchProfile", dict(id=pid, version="158.0.8127.89", ack=True)
            )
            recovery = agent.call("core.profileStatus", dict(id=pid))
            assert recovery["committed"] and recovery["old"] == "157.0.8103.39"
            backup = home / "core-recovery" / f"{pid}.previous"
            assert (
                backup / "fixture-preserved.txt"
            ).read_bytes() == b"PRE_SWITCH_STATE"
            if before_cookie:
                assert (
                    hashlib.sha256(
                        (backup / "Default/Network/Cookies").read_bytes()
                    ).hexdigest()
                    == before_cookie
                )
            assert (
                next(r for r in agent.call("profiles.list") if r["id"] == pid)[
                    "overrides"
                ]["core_version"]
                == "158.0.8127.89"
            )
            agent.call("profile.launch", dict(id=pid, cdp=True, background=True))
            agent.call("profile.health.run", dict(id=pid))
            upgraded = health["await_report"](agent, pid)
            assert health["item"](upgraded, "identity")["verdict"] == "pass", upgraded
            assert (
                health["item"](upgraded, "fingerprint")["code"]
                == "fingerprintVersionChanged"
            ), upgraded
            assert upgraded["fingerprint"] == anchors[pid], (
                "A real engine upgrade never silently replaces the old anchor"
            )
            agent.call("profile.stop", dict(id=pid))
            agent.call(
                "core.removeVersion",
                dict(version="157.0.8103.39"),
                error=True,
                code="core.referenced",
            )
            agent.call(
                "core.switchProfile",
                dict(id=pid, version="157.0.8103.39", ack=True),
                error=True,
                code="core.recoveryExists",
            )
            marker.write_bytes(b"AFTER_SWITCH_STATE")
            agent.stop()
            agent.start()
            assert agent.call("core.profileStatus", dict(id=pid))["committed"]
            agent.call("core.restoreProfile", dict(id=pid, ack=True))
            assert marker.read_bytes() == b"PRE_SWITCH_STATE"
            assert (
                next(r for r in agent.call("profiles.list") if r["id"] == pid)[
                    "overrides"
                ]["core_version"]
                == "157.0.8103.39"
            )
            if before_cookie:
                assert hashlib.sha256(cookie.read_bytes()).hexdigest() == before_cookie
            assert (
                agent.call("core.profileStatus", dict(id=pid)) is None
                and not backup.exists()
            )
            agent.call("profile.launch", dict(id=pid, cdp=True, background=True))
            agent.call("profile.health.run", dict(id=pid))
            report = health["await_report"](agent, pid)
            assert health["item"](report, "core")["verdict"] == "pass"
            agent.call("profile.stop", dict(id=pid))
            assert (
                health["item"](report, "fingerprint")["code"] == "fingerprintMatches"
            ), report
            assert report["fingerprint"] == anchors[pid]
            print(
                "CORE_FINGERPRINT_BASELINE: PASS (real 157/158 first observations, scheduled match, 157→158 version change stays unknown, original fixed anchor survives Agent restart and full engine/data rollback)",
                flush=True,
            )
            print(
                "CORE_PROFILE_RECOVERY: PASS (157→158 trial on cloned data; original cookie DB byte-for-byte backup; explicit consent; old-version uninstall protection; restart; full data/pin restoration; actual restored browser health)",
                flush=True,
            )

            # A valid executable is not enough: fail the real candidate startup
            # without touching the operator's default engine or original data.
            original_second = home / "profiles" / profiles[1]
            second_cookie = original_second / "Default/Network/Cookies"
            second_before = hashlib.sha256(second_cookie.read_bytes()).hexdigest()
            dependency = (
                manifest.parent
                / Path(
                    json.loads(manifest.read_text(encoding="utf-8"))["executable"]
                ).parent
                / "icudtl.dat"
            )
            held = dependency.with_suffix(".fixture-held")
            dependency.rename(held)
            try:
                agent.call(
                    "core.switchProfile",
                    dict(id=profiles[1], version="157.0.8103.39", ack=True),
                    error=True,
                    code="core.trialFailed",
                )
            finally:
                held.rename(dependency)
            assert (
                hashlib.sha256(second_cookie.read_bytes()).hexdigest() == second_before
            )
            assert (
                next(r for r in agent.call("profiles.list") if r["id"] == profiles[1])[
                    "overrides"
                ]["core_version"]
                == "158.0.8127.89"
            )
            assert agent.call("core.profileStatus", dict(id=profiles[1])) is None
            assert not (home / "core-recovery" / f"{profiles[1]}.incoming").exists()
            assert not agent.call("status")["running"]
            print(
                "CORE_TRIAL_FAILURE: PASS (real candidate startup failure; original cookie DB and version pin unchanged; no recovery journal, scratch or browser left)",
                flush=True,
            )

            journal = home / "core-recovery" / f"{profiles[1]}.json"
            journal.write_text(
                json.dumps(
                    dict(
                        schema=1,
                        old="157.0.8103.39",
                        selected="158.0.8127.89",
                        committed=True,
                        restoring=False,
                    )
                ),
                encoding="utf-8",
            )
            agent.call(
                "core.restoreProfile",
                dict(id=profiles[1], ack=True),
                error=True,
                code="core.backupMissing",
            )
            assert (
                hashlib.sha256(second_cookie.read_bytes()).hexdigest() == second_before
            )
            assert (
                next(r for r in agent.call("profiles.list") if r["id"] == profiles[1])[
                    "overrides"
                ]["core_version"]
                == "158.0.8127.89"
            )
            assert not agent.call("core.profileStatus", dict(id=profiles[1]))[
                "restoring"
            ]
            agent.call("core.keepProfile", dict(id=profiles[1], ack=True))
            assert not journal.exists()
            print(
                "CORE_MISSING_BACKUP: PASS (interrupted acceptance journal; restore rejects without changing cookie DB or version; explicit Keep clears journal)",
                flush=True,
            )

            if args.desktop:
                saved = json.loads(manifest.read_text(encoding="utf-8"))
                saved["executable_sha256"] = "0" * 64
                manifest.write_text(json.dumps(saved), encoding="utf-8")
                before_settings = helpers["desktop_config_digest"]()
                port = health["free_port"]()
                env = {
                    **agent.env,
                    "FURY_AGENT": str(args.agent.resolve()),
                    "WEBVIEW2_USER_DATA_FOLDER": str(home / "webview"),
                    "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS": f"--remote-debugging-port={port}",
                }
                log = (home / "desktop.log").open("wb")
                app = subprocess.Popen(
                    [str(args.desktop.resolve())],
                    env=env,
                    stdout=log,
                    stderr=log,
                    creationflags=subprocess.CREATE_NO_WINDOW,
                )
                opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))

                def ready():
                    assert app.poll() is None
                    try:
                        with opener.open(
                            f"http://127.0.0.1:{port}/json/version", timeout=1
                        ):
                            return True
                    except OSError:
                        return False

                wait(ready, "Native engine manager readiness", 30)
                subprocess.run(
                    [
                        "node",
                        str(Path(__file__).with_suffix(".mjs")),
                        f"http://127.0.0.1:{port}",
                        str(args.archive.resolve()),
                        str(app.pid),
                        str(bad),
                    ],
                    timeout=220,
                    check=True,
                )
                subprocess.run(
                    [
                        "pwsh",
                        "-NoProfile",
                        "-Command",
                        f"(Get-Process -Id {app.pid}).CloseMainWindow() | Out-Null",
                    ],
                    creationflags=subprocess.CREATE_NO_WINDOW,
                    capture_output=True,
                    timeout=8,
                )
                app.wait(timeout=12)
                assert helpers["desktop_config_digest"]() == before_settings
                child_count = subprocess.run(
                    [
                        "pwsh",
                        "-NoProfile",
                        "-Command",
                        f"@(Get-CimInstance Win32_Process | Where-Object {{$_.ParentProcessId -eq {app.pid} -and $_.Name -eq 'powershell.exe'}}).Count",
                    ],
                    capture_output=True,
                    text=True,
                    creationflags=subprocess.CREATE_NO_WINDOW,
                    timeout=8,
                )
                assert child_count.stdout.strip() == "0", (
                    "Production exit hook reaps its open native chooser"
                )
                print(
                    "CORE_PICKER_EXIT: PASS (normal desktop close reaps an intentionally open native picker)",
                    flush=True,
                )

                agent.stop()
                agent.start()
            # Removing the referencing profile does not release its engine:
            # Trash must remain restorable with the same pinned version.
            agent.call("profiles.delete", dict(id=profiles[0]))
            agent.call(
                "core.removeVersion",
                dict(version="157.0.8103.39"),
                error=True,
                code="core.referenced",
            )
            # Explicitly purge only this disposable profile, then remove the engine.
            agent.call("profiles.purge", dict(id=profiles[0]))
            agent.call("core.removeVersion", dict(version="157.0.8103.39"))
            assert not manifest.parent.exists()
            # A still-saved pin on a fresh fixture must fail closed, not silently
            # start the default browser and contradict its saved identity.
            missing = {**originals[0], "id": "", "name": "Missing pinned engine"}
            missing["id"] = agent.call("profiles.upsert", missing)["id"]
            profiles.append(missing["id"])
            agent.call(
                "profile.launch",
                dict(id=missing["id"], cdp=True),
                error=True,
                code="core.missing",
            )
            assert not agent.call("status")["running"]
            print(
                "CORE_MANAGER_GUARDS: PASS (Trash retains reference; explicit purge permits uninstall; missing pin rejects without fallback; no browser/relay left running)",
                flush=True,
            )
            if args.download:
                agent.call("profiles.delete", dict(id=missing["id"]))
                agent.call("profiles.purge", dict(id=missing["id"]))
                agent.call("core.installVersion", dict(version="157.0.8103.39"))
                agent.call("core.cancelDownload")
                cancelled = wait(
                    lambda: status() if not status()["running"] else None,
                    "Explicit download cancellation finishes",
                    35,
                )
                assert cancelled["stage"] == "cancelled", cancelled
                assert not (home / "core-download.incoming").exists()
                agent.call("core.installVersion", dict(version="157.0.8103.39"))
                downloaded = wait(
                    lambda: status() if not status()["running"] else None,
                    "Official download/verify/install finishes",
                    240,
                )
                assert downloaded["stage"] == "complete", downloaded
                installed = json.loads(manifest.read_text(encoding="utf-8"))
                assert (
                    installed["version"] == "157.0.8103.39"
                    and installed["archive_sha256"]
                    == "af9d5559ca1e147bad8123a5c41d68d3a12cc15357901ffdd8ddc46333f3cae4"
                )
                assert not (home / "core-download.incoming").exists()
                agent.call("core.removeVersion", dict(version="157.0.8103.39"))
                print(
                    "CORE_OFFICIAL_DOWNLOAD: PASS (explicit real HTTPS download cancellation/retry; exact release size+SHA-256; installed manifest; scratch reclaimed)",
                    flush=True,
                )
        except Exception:
            runtime = home / "runtime.log"
            if runtime.exists():
                Path("dist-win/cores-failure-runtime.log").write_bytes(
                    runtime.read_bytes()
                )
            raise
        finally:
            if app:
                # Cancel only this fixture's native picker before closing its
                # parent. A modal child can otherwise retain inherited handles.
                subprocess.run(
                    [
                        "pwsh",
                        "-NoProfile",
                        "-Command",
                        f"Get-CimInstance Win32_Process | Where-Object {{$_.ParentProcessId -eq {app.pid} -and $_.Name -eq 'powershell.exe'}} | ForEach-Object {{$p=Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue;if($p){{$p.CloseMainWindow() | Out-Null;$p.WaitForExit(3000) | Out-Null}}}}",
                    ],
                    creationflags=subprocess.CREATE_NO_WINDOW,
                    capture_output=True,
                    timeout=8,
                )
            if app and app.poll() is None:
                app.terminate()
                app.wait(timeout=10)
            if agent.process and agent.process.poll() is None:
                for pid in profiles:
                    with contextlib.suppress(Exception):
                        agent.call("profile.stop", dict(id=pid))
            agent.stop()
            if log:
                log.close()
    assert not home.exists()
    print("CORE_MANAGER_FIXTURE_CLEANUP: PASS", flush=True)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--agent", required=True, type=Path)
    p.add_argument("--core", required=True, type=Path)
    p.add_argument("--archive", required=True, type=Path)
    p.add_argument("--desktop", type=Path)
    p.add_argument("--download", action="store_true")
    run(p.parse_args())
