#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Identity protocol observations, inside the existing disposable team fixture."""

import concurrent.futures
import hashlib
import time
import uuid


def verify(api, owner, member, stranger, proxy, inspect):
    token = owner["token"]
    member_token = member["token"]
    project = api("POST", "/v1/projects", token, dict(name="Identity fixture"))["id"]
    profile = api(
        "POST",
        f"/v1/projects/{project}/profiles",
        token,
        dict(
            name="Identity source",
            persona_id="win11-rtx4060-1920x1080",
            fp_seed="0123456789abcdef",
            timezone="Etc/UTC",
            languages=["en"],
            proxy_id=proxy,
        ),
    )["id"]
    path = f"/v1/profiles/{profile}/identity"

    def grant(rights):
        api(
            "POST",
            f"/v1/projects/{project}/grants",
            token,
            dict(user_id=member["user_id"], permissions=rights, expires_at=None),
        )

    def prepare(actor=token, mode="replace"):
        return api(
            "POST",
            path,
            actor,
            dict(
                action="prepare",
                request=dict(
                    request_id=str(uuid.uuid4()),
                    mode=mode,
                    copy=None
                    if mode == "replace"
                    else dict(
                        name="New identity copy",
                        proxy=True,
                        locale=True,
                        start_urls=False,
                        annotations=False,
                    ),
                ),
            ),
        )

    def confirm(plan):
        return dict(
            operation_id=plan["plan"]["operation_id"],
            expected_version=plan["plan"]["expected_version"],
            ack=True,
        )

    api("GET", path, expected=401)
    api("GET", path, stranger["token"], expected=(403, 404))
    grant(["view"])
    api("GET", path, member_token, expected=403)
    grant(["view", "edit_fingerprint"])
    original = api("GET", path, member_token)
    for actor in (token, member_token):
        status, denied = api("POST", path, actor, dict(action="prepare", request=dict(
            request_id=str(uuid.uuid4()), mode="reset", copy=None)), expected=(400,))
        assert status == 400 and "identity.localOnly" in str(denied)
        assert api("GET", path, member_token) == original
    print("IDENTITY_TEAM_RESET_BOUNDARY: PASS (actual PG/server rejects local-only reset for owner and member; no seed, record or synchronized data mutation)", flush=True)
    plan = prepare(member_token)
    assert api("GET", path, member_token)["seed"] == original["seed"], (
        "Preview changes no identity"
    )
    assert api("GET", path, token)["records"] == [], (
        "Operation records belong to the current actor"
    )
    command = confirm(plan)
    api("POST", path, token, dict(action="commit", request=command), expected=404)
    api(
        "POST",
        path,
        member_token,
        dict(action="commit", request={**command, "ack": False}),
        expected=400,
    )
    grant(["view"])
    api(
        "POST", path, member_token, dict(action="commit", request=command), expected=403
    )
    grant(["view", "edit_fingerprint"])
    with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
        receipts = list(
            pool.map(
                lambda _: api(
                    "POST", path, member_token, dict(action="commit", request=command)
                ),
                range(8),
            )
        )
    assert all(row == receipts[0] for row in receipts), (
        "One mutation; identical persisted replay receipts"
    )
    assert receipts[0]["seed"] == plan["plan"]["next_seed"] != original["seed"]
    replay = api("GET", path, member_token)
    assert len(replay["records"]) == 1
    restore = dict(
        operation_id=command["operation_id"],
        expected_version=receipts[0]["version"],
        ack=True,
    )
    reverted = api("POST", path, member_token, dict(action="restore", request=restore))
    assert reverted["state"] == "restored" and reverted["seed"] == original["seed"]
    assert (
        api("POST", path, member_token, dict(action="restore", request=restore))
        == reverted
    )
    copy_request = dict(
        action="prepare",
        request=dict(
            request_id=str(uuid.uuid4()),
            mode="copy",
            copy=dict(
                name="New identity copy",
                proxy=True,
                locale=True,
                start_urls=False,
                annotations=False,
            ),
        ),
    )
    api("POST", path, member_token, copy_request, expected=403)
    grant(["view", "edit_fingerprint", "create_profile"])
    copy_plan = api("POST", path, member_token, copy_request)
    copied = api(
        "POST", path, member_token, dict(action="commit", request=confirm(copy_plan))
    )
    assert copied["target_id"] != profile
    assert api("GET", path, member_token)["seed"] == original["seed"]
    rows = api("GET", f"/v1/projects/{project}/profiles", token)
    fresh = next(row for row in rows if row["id"] == copied["target_id"])
    assert (
        fresh["name"] == "New identity copy"
        and not fresh["notes"]
        and not fresh["tags"]
    )
    owner_plan = prepare()
    # A real launch lease, not a fabricated running Boolean, blocks changes.
    lease = api(
        "POST",
        f"/v1/profiles/{profile}/lock",
        token,
        dict(
            machine_id="identity-fixture", machine_name="Identity fixture", force=False
        ),
    )
    api(
        "POST",
        path,
        token,
        dict(action="commit", request=confirm(owner_plan)),
        expected=400,
    )
    api(
        "POST",
        f"/v1/profiles/{profile}/unlock",
        token,
        dict(lock_token=lease["lock_token"]),
    )
    # A later ordinary edit invalidates both commit and restoration; no silent overwrite.
    api(
        "POST",
        path,
        token,
        dict(action="commit", request=confirm(owner_plan), extra="ignored?"),
        expected=422,
    )

    for _ in range(3):
        plan = prepare()
        before = api("GET", path, token)["seed"]
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            mutation = pool.submit(
                api,
                "POST",
                path,
                token,
                dict(action="commit", request=confirm(plan)),
                (200, 400, 409),
            )
            launching = pool.submit(
                api,
                "POST",
                f"/v1/profiles/{profile}/lock",
                token,
                dict(
                    machine_id="identity-race",
                    machine_name="Identity race",
                    force=False,
                ),
            )
            code, change = mutation.result()
            lease = launching.result()
        expected = change["seed"] if code == 200 else before
        assert lease['spec']['fp_seed'] == expected, (
            "Actual launch spec must match the serialized identity winner"
        )
        api(
            "POST",
            f"/v1/profiles/{profile}/unlock",
            token,
            dict(lock_token=lease["lock_token"]),
        )
    plan = prepare()
    settings = plan["plan"]["before"]["settings"]
    expected = {k: settings[k] for k in ["status", "notes", "tags"]}
    api(
        "PATCH",
        f"/v1/profiles/{profile}/metadata",
        token,
        dict(expected=expected, changes=dict(notes="Later independent edit")),
    )
    api("POST", path, token, dict(action="commit", request=confirm(plan)), expected=409)
    plan = prepare()
    applied = api("POST", path, token, dict(action="commit", request=confirm(plan)))
    settings = plan["plan"]["before"]["settings"]
    expected = {k: settings[k] for k in ["status", "notes", "tags"]}
    api(
        "PATCH",
        f"/v1/profiles/{profile}/metadata",
        token,
        dict(expected=expected, changes=dict(notes="Must be retained")),
    )
    api(
        "POST",
        path,
        token,
        dict(
            action="restore",
            request=dict(
                operation_id=applied["operation_id"],
                expected_version=applied["version"],
                ack=True,
            ),
        ),
        expected=409,
    )
    expired = prepare()
    operation = expired["plan"]["operation_id"]
    uuid.UUID(operation)
    inspect(
        f"UPDATE profile_identity_operations SET record=jsonb_set(record,'{{plan,expires_at}}','0'::jsonb) WHERE id='{operation}'"
    )
    api(
        "POST",
        path,
        token,
        dict(action="commit", request=confirm(expired)),
        expected=400,
    )
    for _ in range(22):
        plan = prepare()
        api("POST", path, token, dict(action="commit", request=confirm(plan)))
    assert len([r for r in api("GET", path, token)["records"] if r["result"]]) <= 20
    assert (
        inspect(
            "BEGIN; DROP TRIGGER profile_identity_revision ON profiles; DROP FUNCTION profile_identity_revision(); DROP TABLE profile_identity_operations; DROP FUNCTION profile_identity_lock(uuid); ALTER TABLE profiles DROP COLUMN identity_revision; SELECT count(*)>0 FROM profiles; ROLLBACK;"
        ).splitlines()[-1]
        == "t"
    )
    assert api("GET", path, token)["records"], (
        "Rollback check preserves actual operation recovery data"
    )
    print(
        "IDENTITY_TEAM_FAILURES: PASS (real lock/identity races; launch spec agrees with winner; later edit fences commit/restore; expiry; bounded recovery; actual schema rollback/retained data)",
        flush=True,
    )
    state_query = ("SELECT jsonb_build_object("
        "'profiles',(SELECT jsonb_agg(to_jsonb(p) ORDER BY id) FROM profiles p),"
        "'operations',(SELECT jsonb_agg(to_jsonb(o) ORDER BY id) FROM profile_identity_operations o),"
        "'audit',(SELECT count(*) FROM audit_events));")
    for table, action in [
        ("profile_identity_lock", "prepare"),
        ("profiles", "status"),
        ("profile_identity_operations", "commit"),
        ("audit_events", "restore"),
        ("profile_identity_lock", "commit_replay"),
        ("profile_identity_operations", "restore_replay"),
        ("audit_events", "copy"),
    ]:
        for revoke in ("session", "permissions"):
            grant(["view", "edit_fingerprint", "create_profile"])
            actor = api("POST", "/v1/auth/login", body=dict(
                email="member@example.test", password="fixture-password-strong-enough"
            ))["token"]
            request = None
            if action == "prepare":
                request = dict(action="prepare", request=dict(
                    request_id=str(uuid.uuid4()), mode="replace", copy=None
                ))
            elif action != "status":
                plan = prepare(actor, "copy" if action == "copy" else "replace")
                command = dict(action="commit", request=confirm(plan))
                if action in ("commit", "copy"):
                    request = command
                else:
                    applied = api("POST", path, actor, command)
                    if action == "commit_replay":
                        request = command
                    else:
                        request = dict(action="restore", request=dict(
                            operation_id=applied["operation_id"],
                            expected_version=applied["version"], ack=True
                        ))
                        if action == "restore_replay":
                            api("POST", path, actor, request)
            before = inspect(state_query)
            marker = "fury_identity_authority_" + uuid.uuid4().hex
            if table == "profile_identity_lock":
                lock = f"SELECT profile_identity_lock('{profile}');"
            elif table == "profiles":
                lock = f"SELECT id FROM profiles WHERE id='{profile}' FOR UPDATE;"
            elif table == "profile_identity_operations":
                operation = str(uuid.UUID(request["request"]["operation_id"]))
                lock = f"SELECT id FROM profile_identity_operations WHERE id='{operation}' FOR UPDATE;"
            else:
                lock = "LOCK TABLE audit_events IN SHARE MODE;"
            with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
                barrier = pool.submit(inspect, f"BEGIN; {lock} SELECT pg_sleep(30) /* {marker} */; COMMIT;")
                try:
                    deadline = time.monotonic() + 8
                    while inspect(f"SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE pid<>pg_backend_pid() AND state='active' AND wait_event='PgSleep' AND query LIKE '%{marker}%');") != "t":
                        assert time.monotonic() < deadline and not barrier.done(), "Owned identity barrier readiness"
                        time.sleep(.05)
                    waiting = pool.submit(api, "GET" if action == "status" else "POST", path, actor, request, 401 if revoke == "session" else 403)
                    deadline = time.monotonic() + 8
                    while inspect(f"SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE pid<>pg_backend_pid() AND usename='fury_fixture' AND wait_event_type='Lock' AND position('{table}' in query)>0);") != "t":
                        assert time.monotonic() < deadline and not waiting.done(), "HTTP identity request must actually wait after authentication"
                        time.sleep(.05)
                    if revoke == "session":
                        digest = hashlib.sha256(actor.encode()).hexdigest()
                        inspect(f"DELETE FROM sessions WHERE token_hash=decode('{digest}','hex');")
                    else:
                        # Copy must retain EditFingerprint but independently
                        # lose CreateProfile, including the final write check.
                        bits = 9 if action == "copy" else 1
                        inspect(f"UPDATE project_grants SET permissions={bits} WHERE project_id='{project}' AND user_id='{member['user_id']}';")
                finally:
                    assert inspect(f"SELECT pg_cancel_backend(pid) FROM pg_stat_activity WHERE pid<>pg_backend_pid() AND query LIKE '%{marker}%';") == "t"
                    cancelled = False
                    try:
                        barrier.result(timeout=8)
                    except AssertionError:
                        cancelled = True
                    assert cancelled, "Owned barrier was explicitly released, not timed out"
                waiting.result(timeout=8)
            assert inspect(state_query) == before, "Denied HTTP request rolls back profile, operation and audit writes"
            grant(["view", "edit_fingerprint", "create_profile"])
            assert api("GET", path, member_token)["version"] == api("GET", path, token)["version"], "Independent sessions retain ordinary access"
    print("IDENTITY_TEAM_WAIT_AUTHORITY: PASS (actual HTTP/PG; identity/profile/operation/audit waits; session and fingerprint/create revocation; status/replays; zero denied mutations)", flush=True)
    api("DELETE", f"/v1/projects/{project}", token)
    print(
        "IDENTITY_TEAM: PASS (actual PG/RLS; read-only preview; actor/tenant isolation; narrow fingerprint/create rights; revoke; 8-way one receipt; restore replay; clean copy; real launch lock)",
        flush=True,
    )
