#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Identity protocol observations, inside the existing disposable team fixture."""

import concurrent.futures
import hashlib
from pathlib import Path
import time
import uuid


def verify(api, owner, member, stranger, proxy, inspect, home):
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
            dict(user_id=member["user_id"], permissions=rights, expires_at=None, domain_lists=[]),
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
                    if mode in ("replace", "reset")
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
    status, denied = api("POST", path, member_token, dict(
        action="prepare", request=dict(
            request_id=str(uuid.uuid4()), mode="reset", copy=None
        )
    ), expected=(403,))
    assert status == 403 and denied.get("missing_permission") == "reset_profile", denied
    assert api("GET", path, member_token) == original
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
    domain_list = api("POST", "/v1/org/domain-lists", token, dict(
        name="Current launch restrictions", body="blocked.example.test"
    ))["id"]
    state_query = ("SELECT jsonb_build_object("
        "'profiles',(SELECT jsonb_agg(to_jsonb(p) ORDER BY id) FROM profiles p),"
        "'operations',(SELECT jsonb_agg(to_jsonb(o) ORDER BY id) FROM profile_identity_operations o),"
        "'leases',(SELECT jsonb_agg(to_jsonb(l) ORDER BY profile_id) FROM profile_locks l),"
        "'audit',(SELECT count(*) FROM audit_events));")
    for table, action in [
        ("profile_identity_lock", "prepare"),
        ("profiles", "status"),
        ("profile_identity_operations", "commit"),
        ("audit_events", "restore"),
        ("profile_identity_lock", "commit_replay"),
        ("profile_identity_operations", "restore_replay"),
        ("audit_events", "copy"),
        ("profile_identity_lock", "launch"),
        ("profile_locks", "launch"),
        ("audit_events", "launch"),
        ("profile_locks", "force_launch"),
        ("audit_events", "force_launch"),
        ("profile_locks", "conflicting_launch"),
    ]:
        launch_action = "launch" in action
        revocations = ("session", "expiry", "oidc_expiry", "disabled", "permissions", "harden") if launch_action else ("session", "permissions")
        if action == "force_launch":
            revocations += ("force",)
        for revoke in revocations:
            if action == "conflicting_launch" and revoke == "harden":
                continue
            if launch_action:
                inspect(f"UPDATE org_members SET role='manager' WHERE org_id='{owner['org_id']}' AND user_id='{member['user_id']}';")
                grant(["view", "launch", "export_cookies", "reveal_secrets", "manage_access"])
            else:
                grant(["view", "edit_fingerprint", "create_profile"])
            actor = api("POST", "/v1/auth/login", body=dict(
                email="member@example.test", password="fixture-password-strong-enough"
            ))["token"]
            request = None
            request_path = path
            if launch_action:
                request_path = f"/v1/profiles/{profile}/lock"
                api("POST", request_path, token, dict(machine_id="original-holder", machine_name="Original holder", force=True))
                if action == "launch":
                    inspect(f"UPDATE profile_locks SET expires_at=clock_timestamp()-interval '1 second' WHERE profile_id='{profile}';")
                request = dict(machine_id="launch-wait", machine_name="Launch wait", force=action == "force_launch")
            elif action == "prepare":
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
            elif table == "profile_locks":
                lock = f"SELECT profile_id FROM profile_locks WHERE profile_id='{profile}' FOR UPDATE;"
            else:
                lock = "LOCK TABLE audit_events IN SHARE MODE;"
            with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
                barrier = pool.submit(inspect, f"BEGIN; {lock} SELECT pg_sleep(30) /* {marker} */; COMMIT;")
                try:
                    deadline = time.monotonic() + 8
                    while inspect(f"SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE pid<>pg_backend_pid() AND state='active' AND wait_event='PgSleep' AND query LIKE '%{marker}%');") != "t":
                        assert time.monotonic() < deadline and not barrier.done(), "Owned identity barrier readiness"
                        time.sleep(.05)
                    expected = 200 if revoke == "harden" else 403 if revoke in ("permissions", "force") else 401
                    waiting = pool.submit(api, "GET" if action == "status" else "POST", request_path, actor, request, expected)
                    deadline = time.monotonic() + 8
                    while inspect(f"SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE pid<>pg_backend_pid() AND usename='fury_fixture' AND wait_event_type='Lock' AND position('{table}' in query)>0);") != "t":
                        assert time.monotonic() < deadline and not waiting.done(), "HTTP identity request must actually wait after authentication"
                        time.sleep(.05)
                    if revoke in ("session", "expiry", "oidc_expiry"):
                        digest = hashlib.sha256(actor.encode()).hexdigest()
                        if revoke == "session":
                            inspect(f"DELETE FROM sessions WHERE token_hash=decode('{digest}','hex');")
                        else:
                            column = "oidc_expires_at" if revoke == "oidc_expiry" else "expires_at"
                            inspect(f"UPDATE sessions SET {column}=clock_timestamp()-interval '1 second' WHERE token_hash=decode('{digest}','hex');")
                    elif revoke == "disabled":
                        inspect(f"UPDATE users SET disabled_at=clock_timestamp() WHERE id='{member['user_id']}';")
                    else:
                        # Copy must retain EditFingerprint but independently
                        # lose CreateProfile, including the final write check.
                        bits = (515 if action == "force_launch" else 3) if revoke == "harden" else 3 if revoke == "force" else 9 if action == "copy" else 1
                        lists = f",domain_lists=ARRAY['{domain_list}'::uuid]" if revoke == "harden" else ""
                        inspect(f"UPDATE project_grants SET permissions={bits}{lists} WHERE project_id='{project}' AND user_id='{member['user_id']}';")
                finally:
                    assert inspect(f"SELECT pg_cancel_backend(pid) FROM pg_stat_activity WHERE pid<>pg_backend_pid() AND query LIKE '%{marker}%';") == "t"
                    cancelled = False
                    try:
                        barrier.result(timeout=8)
                    except AssertionError:
                        cancelled = True
                    assert cancelled, "Owned barrier was explicitly released, not timed out"
                try:
                    result = waiting.result(timeout=8)
                except AssertionError as error:
                    raise AssertionError(f"{action}/{table}/{revoke}: {error}") from error
            if revoke == "harden":
                assert all(result["restrictions"].values()), "Current restricted grant, not pre-wait export/reveal rights"
                assert result["spec"]["domain_lists"] == [dict(name="Current launch restrictions", body="blocked.example.test")], "Current domain policy, not the pre-wait list"
            else:
                assert inspect(state_query) == before, "Denied HTTP request rolls back profiles, operations, leases and audit writes"
                assert "lock_token" not in result and "spec" not in result and "owner@example.test" not in str(result)
            if launch_action:
                inspect(f"UPDATE users SET disabled_at=NULL WHERE id='{member['user_id']}';")
                valid_grant = api("POST", f"/v1/profiles/{profile}/lock", token, dict(machine_id="valid-owner", machine_name="Valid owner", force=True))
                api("POST", f"/v1/profiles/{profile}/unlock", token, dict(lock_token=valid_grant["lock_token"]))
                inspect(f"UPDATE org_members SET role='member' WHERE org_id='{owner['org_id']}' AND user_id='{member['user_id']}';")
            grant(["view", "edit_fingerprint", "create_profile"])
            assert api("GET", path, member_token)["version"] == api("GET", path, token)["version"], "Independent sessions retain ordinary access"
    # Team reset is the destructive cross-device path. Exercise it after the
    # ordinary identity/authority checks so its new generation does not change
    # the fixtures used by the preceding compatibility assertions.
    grant(["view", "edit_fingerprint", "reset_profile"])
    payload = b"bundle bytes that must be erased"
    bundle = Path(home) / "bundles" / profile / "1.bundle"
    bundle.parent.mkdir(parents=True, exist_ok=True)
    bundle.write_bytes(payload)
    inspect(
        f"INSERT INTO bundles (id, profile_id, version, kind, s3_key, size_bytes, sha256, wrapped_dek, uploaded_by) "
        f"VALUES ('{uuid.uuid4()}'::uuid, '{profile}'::uuid, 1, 'snapshot', '{profile}/1.bundle', "
        f"{len(payload)}, decode('00','hex'), decode('00','hex'), '{owner['user_id']}'::uuid); "
        f"UPDATE profiles SET current_version=1 WHERE id='{profile}'::uuid;"
    )
    reset_plan = api(
        "POST", path, member_token, dict(
            action="prepare",
            request=dict(request_id=str(uuid.uuid4()), mode="reset", copy=None),
        )
    )
    assert reset_plan["plan"]["mode"] == "reset"
    assert reset_plan["reset"]["phase"] == "prepared"
    assert reset_plan["reset"]["files"] >= 1 and reset_plan["reset"]["bytes"] >= len(payload)
    reset_command = dict(
        operation_id=reset_plan["plan"]["operation_id"],
        expected_version=reset_plan["plan"]["expected_version"],
        data_version=reset_plan["reset"]["version"],
        ack=True,
        erase_data=True,
    )
    competing = prepare(token, "reset")
    competing_command = dict(
        **confirm(competing), data_version=competing["reset"]["version"], erase_data=True
    )
    lease = api(
        "POST", f"/v1/profiles/{profile}/lock", token,
        dict(machine_id="reset-holder", machine_name="Reset holder", force=False,
             data_epoch_supported=True),
    )
    status, blocked = api(
        "POST", path, member_token,
        dict(action="reset", request=reset_command), expected=(400,)
    )
    assert status == 400 and blocked.get("message") == "identity.running"
    api(
        "POST", f"/v1/profiles/{profile}/unlock", token,
        dict(lock_token=lease["lock_token"]),
    )
    # A directory where the recorded file should be is a genuine, portable
    # remove_file failure. Only this disposable fixture is changed.
    bundle.unlink()
    bundle.mkdir()
    status, interrupted = api(
        "POST", path, member_token, dict(action="reset", request=reset_command), expected=(409,)
    )
    assert status == 409 and interrupted.get("message") == "identity.resetIncomplete"
    assert inspect(f"SELECT reset_phase FROM profiles WHERE id='{profile}';") == "erasing"
    status, rejected = api(
        "POST", path, token, dict(action="reset", request=competing_command), expected=(409,)
    )
    assert status == 409 and rejected.get("message") == "identity.resetIncomplete"
    owner_records = api("GET", path, token)["records"]
    assert next(r for r in owner_records if r["plan"]["operation_id"] == competing_command["operation_id"])["reset"]["phase"] == "prepared", (
        "a competing prepared operation must not enter an existing erase barrier"
    )
    bundle.rmdir()
    bundle.write_bytes(payload)
    # Pause at the real bundle read after the durable barrier. The erase
    # transaction must own the identity advisory lock throughout this wait and
    # must recheck authority before unlinking any file when the read resumes.
    for revoke in ("session", "permissions"):
        actor = api("POST", "/v1/auth/login", body=dict(
            email="member@example.test", password="fixture-password-strong-enough"
        ))["token"]
        marker = "fury_reset_erase_" + uuid.uuid4().hex
        waiting_query = "SELECT s3_key FROM bundles WHERE profile_id=$1"
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            barrier = pool.submit(inspect, f"BEGIN; LOCK TABLE bundles IN ACCESS EXCLUSIVE MODE; SELECT pg_sleep(30) /* {marker} */; COMMIT;")
            try:
                deadline = time.monotonic() + 8
                while inspect(f"SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE pid<>pg_backend_pid() AND state='active' AND wait_event='PgSleep' AND query LIKE '%{marker}%');") != "t":
                    assert time.monotonic() < deadline and not barrier.done(), "Owned erase barrier readiness"
                    time.sleep(.05)
                waiting = pool.submit(api, "POST", path, actor, dict(action="reset", request=reset_command), (401,) if revoke == "session" else (403,))
                deadline = time.monotonic() + 8
                while inspect(f"SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE usename='fury_fixture' AND wait_event_type='Lock' AND query='{waiting_query}');") != "t":
                    assert time.monotonic() < deadline and not waiting.done(), "Reset must actually wait before erasing"
                    time.sleep(.05)
                assert inspect(f"SELECT EXISTS(SELECT 1 FROM pg_stat_activity a JOIN pg_locks l ON l.pid=a.pid WHERE a.usename='fury_fixture' AND a.query='{waiting_query}' AND l.locktype='advisory' AND l.granted);") == "t", (
                    "the eraser must retain profile identity authority while reading bundle keys"
                )
                if revoke == "session":
                    digest = hashlib.sha256(actor.encode()).hexdigest()
                    inspect(f"DELETE FROM sessions WHERE token_hash=decode('{digest}','hex');")
                else:
                    grant(["view", "edit_fingerprint"])
            finally:
                assert inspect(f"SELECT pg_cancel_backend(pid) FROM pg_stat_activity WHERE pid<>pg_backend_pid() AND query LIKE '%{marker}%';") == "t"
                try:
                    barrier.result(timeout=8)
                except AssertionError:
                    pass
                else:
                    raise AssertionError("Owned erase barrier must be explicitly released")
            waiting.result(timeout=8)
        assert bundle.read_bytes() == payload, "authority lost during the read must preserve bundle bytes"
        assert inspect(f"SELECT data_epoch::text||':'||current_version::text||':'||reset_phase FROM profiles WHERE id='{profile}';") == "0:1:erasing"
        grant(["view", "edit_fingerprint", "reset_profile"])
    with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
        receipts = list(pool.map(
            lambda _: api("POST", path, member_token, dict(action="reset", request=reset_command)),
            range(8),
        ))
    receipt = receipts[0]
    assert all(result == receipt for result in receipts), "concurrent resumes return one immutable reset receipt"
    assert receipt["mode"] == "reset" and receipt["state"] == "applied"
    assert receipt["seed"] == reset_plan["plan"]["next_seed"]
    assert not bundle.exists(), "team reset removes the server-side bundle bytes"
    assert inspect(
        f"SELECT data_epoch::text||':'||current_version::text||':'||reset_phase FROM profiles WHERE id='{profile}'::uuid;"
    ) == "1:0:ready"
    assert api("POST", path, member_token, dict(action="reset", request=reset_command)) == receipt
    status, mismatched = api("POST", path, member_token, dict(
        action="reset", request={**reset_command, "data_version":"stale"}
    ), expected=(409,))
    assert status == 409 and mismatched.get("message") == "identity.changed"
    # Version numbers restart at one in the next epoch. A late retry of the
    # completed reset must not unlink this reused path or its new metadata.
    new_payload = b"new generation data must survive an old receipt replay"
    bundle.write_bytes(new_payload)
    inspect(
        f"INSERT INTO bundles (id, profile_id, version, kind, s3_key, size_bytes, sha256, wrapped_dek, uploaded_by) "
        f"VALUES ('{uuid.uuid4()}'::uuid, '{profile}'::uuid, 1, 'snapshot', '{profile}/1.bundle', "
        f"{len(new_payload)}, decode('00','hex'), decode('00','hex'), '{owner['user_id']}'::uuid); "
        f"UPDATE profiles SET current_version=1 WHERE id='{profile}'::uuid;"
    )
    assert api("POST", path, member_token, dict(action="reset", request=reset_command)) == receipt
    assert bundle.read_bytes() == new_payload, "late reset replay preserves the next generation's bytes"
    assert inspect(f"SELECT data_epoch::text||':'||current_version::text FROM profiles WHERE id='{profile}';") == "1:1"
    assert inspect(f"SELECT count(*) FROM bundles WHERE profile_id='{profile}';") == "1"
    status, old_client = api(
        "POST", f"/v1/profiles/{profile}/lock", token,
        dict(machine_id="legacy-client", machine_name="Legacy client", force=False),
        expected=(409,),
    )
    assert status == 409 and old_client.get("message") == "identity.resetClientUpgrade"
    current = api(
        "POST", f"/v1/profiles/{profile}/lock", token,
        dict(machine_id="new-client", machine_name="New client", force=False,
             data_epoch_supported=True),
    )
    assert current["spec"]["data_epoch"] == 1
    api(
        "POST", f"/v1/profiles/{profile}/unlock", token,
        dict(lock_token=current["lock_token"]),
    )
    print(
        "IDENTITY_TEAM_RESET: PASS (explicit reset_profile denial/grant; independent preview and confirmation; running lease barrier; bundle bytes and DB version erased; epoch rotated; legacy lock fenced; upgraded lock returns current epoch)",
        flush=True,
    )
    print("IDENTITY_TEAM_RESET_ISOLATION: PASS (real erase failure; competing preview unchanged; advisory lock through bundle read; session/permission revoke preserves bytes; eight resumed requests one receipt; mismatched replay rejected; new generation survives late replay)", flush=True)
    api("DELETE", f"/v1/projects/{project}", token)
    api("DELETE", f"/v1/org/domain-lists/{domain_list}", token)
    print("IDENTITY_TEAM_WAIT_AUTHORITY: PASS (actual HTTP/PG; identity/profile/operation/audit waits; session and fingerprint/create revocation; status/replays; zero denied mutations)", flush=True)
    print("IDENTITY_TEAM_LAUNCH_AUTHORITY: PASS (actual HTTP/PG; identity/lease/audit waits; normal/forced/conflicting launch; revocation/expiry/disabled; current restrictions and domain lists; zero denied mutations)", flush=True)
    print(
        "IDENTITY_TEAM: PASS (actual PG/RLS; read-only preview; actor/tenant isolation; narrow fingerprint/create rights; revoke; 8-way one receipt; restore replay; clean copy; real launch lock)",
        flush=True,
    )
