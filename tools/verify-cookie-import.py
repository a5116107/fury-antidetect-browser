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
            agent.call("profile.launch", dict(id=profile, cdp=True, headless=True))
            if not args.native_only:
                verify(agent, profile)
            agent.call("profile.stop", dict(id=profile))
            if args.desktop:
                IDENTITY["native"](
                    args, agent, home, profile, "verify-cookie-import-panel.mjs"
                )
        finally:
            if agent.process and agent.process.poll() is None:
                with contextlib.suppress(Exception):
                    for id in agent.call("status")["running"]:
                        agent.call("profile.stop", dict(id=id))
            agent.stop()
            if (home / "runtime.log").exists():
                (HERE.parent / "dist-win/cookie-import-agent.log").write_bytes(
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
    run(p.parse_args())
