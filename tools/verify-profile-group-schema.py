#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""EW03: actual PostgreSQL owner/RLS migration and legacy-client compatibility.

Uses one labelled, disposable, tmpfs-only container in local Docker Desktop.
No existing database, service, volume, port or personal profile is used.
"""
import argparse
import concurrent.futures
import json
import os
from pathlib import Path
import re
import subprocess
import time

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
NAME = "fury-ew-groups-fixture"
A = "11111111-1111-1111-1111-111111111111"
B = "22222222-2222-2222-2222-222222222222"
UA = "aaaaaaaa-0000-0000-0000-000000000001"
UB = "bbbbbbbb-0000-0000-0000-000000000002"
UM = "aaaaaaaa-0000-0000-0000-000000000003"
PA = "aaaaaaaa-1111-0000-0000-000000000001"
PA2 = "aaaaaaaa-1111-0000-0000-000000000002"
PB = "bbbbbbbb-1111-0000-0000-000000000001"
FA = "aaaaaaaa-2222-0000-0000-000000000001"
FB = "bbbbbbbb-2222-0000-0000-000000000001"
GA = "aaaaaaaa-3333-0000-0000-000000000001"
GB = "bbbbbbbb-3333-0000-0000-000000000001"
GM = "aaaaaaaa-3333-0000-0000-000000000003"


def cmd(*args, input=None):
    result = subprocess.run(args, input=input, text=True, encoding="utf-8", capture_output=True,
                            timeout=90, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    if result.returncode:
        raise AssertionError(result.stderr[-4000:])
    return result.stdout.strip()


def run(server_tests=False):
    cid = None
    assert cmd("docker", "context", "inspect", "--format", "{{.Endpoints.docker.Host}}").startswith("npipe:"), "Local Docker Desktop only"
    assert not cmd("docker", "ps", "-aq", "--filter", f"name=^/{NAME}$"), "An existing fixture remains protected"
    cmd("docker", "image", "inspect", "postgres:16-alpine", "--format", "{{.Id}}")
    try:
        cid = cmd("docker", "run", "--rm", "-d", "--name", NAME, "--label", "fury.task=environment-groups",
                  "--tmpfs", "/var/lib/postgresql/data:rw,size=256m", "-p", "127.0.0.1::5432", "-e", "POSTGRES_HOST_AUTH_METHOD=trust",
                  "postgres:16-alpine")
        mounts = json.loads(cmd("docker", "inspect", "--format", "{{json .Mounts}}", cid))
        assert not any(m["Type"] in ("volume", "bind") for m in mounts), "No persistent storage allocated"
        deadline = time.monotonic() + 25
        while time.monotonic() < deadline:
            # The image's bootstrap server accepts Unix sockets briefly, then
            # exits. Only the final daemon listens on TCP throughout this run.
            ready = subprocess.run(["docker", "exec", cid, "pg_isready", "-h", "127.0.0.1", "-U", "postgres"], capture_output=True)
            if ready.returncode == 0:
                break
            time.sleep(.25)
        else:
            raise AssertionError("Owned PostgreSQL readiness")
        cmd("docker", "exec", "-i", cid, "psql", "-X", "-q", "-v", "ON_ERROR_STOP=1", "-U", "postgres",
            input="CREATE ROLE fury_ew LOGIN NOSUPERUSER; CREATE DATABASE fury_fixture OWNER fury_ew;")

        def sql(text, user=None, atomic=True):
            prefix = f"SET app.user_id = '{user}';\n" if user else ""
            return cmd("docker", "exec", "-i", cid, "psql", "-X", "-qAt", "-v", "ON_ERROR_STOP=1",
                       *(["-1"] if atomic else []), "-U", "fury_ew", "-d", "fury_fixture", input=prefix + text)

        for path in sorted((ROOT / "server/migrations").glob("*.sql")):
            if path.name < "0024_":
                sql(path.read_text(encoding="utf-8"))
        sql(f"""
        INSERT INTO organizations(id,name) VALUES ('{A}','A'),('{B}','B');
        INSERT INTO users(id,email,password_hash,public_key,wrapped_private_key,kdf_salt) VALUES
          ('{UA}','a@example.test','fixture','\\x00','\\x00','\\x00'),
          ('{UB}','b@example.test','fixture','\\x00','\\x00','\\x00'),
          ('{UM}','m@example.test','fixture','\\x00','\\x00','\\x00');
        INSERT INTO org_members(org_id,user_id,role,wrapped_ork,ork_generation) VALUES
          ('{A}','{UA}','owner','\\x00',1),('{B}','{UB}','owner','\\x00',1),('{A}','{UM}','member','\\x00',1);
        """)
        for org, owner, project, profile in ((A, UA, PA, FA), (B, UB, PB, FB)):
            sql(f"""
              INSERT INTO projects(id,org_id,name,created_by) VALUES ('{project}','{org}','Project','{owner}');
              INSERT INTO profiles(id,org_id,project_id,name,persona_id,fp_seed,created_by)
                VALUES ('{profile}','{org}','{project}','Legacy','fixture','\\x0102030405060708','{owner}');
            """, owner)
        sql(f"INSERT INTO project_grants(project_id,user_id,permissions,granted_by) VALUES ('{PA}','{UM}',1023,'{UA}');", UA)
        migration = (ROOT / "server/migrations/0024_profile_groups.sql").read_text(encoding="utf-8")
        sql("BEGIN;\n" + migration + "\nROLLBACK;", atomic=False)
        assert sql("SELECT to_regclass('profile_groups') IS NULL;") == "t"
        assert sql("SELECT bool_and(relforcerowsecurity) FROM pg_class WHERE relname IN ('projects','profiles');") == "t"
        sql(migration)
        assert sql("SELECT rolsuper FROM pg_roles WHERE rolname=current_user;") == "f"
        assert sql("SELECT count(*) FROM profile_group_members;", UA) == "1"
        assert sql("SELECT count(*) FROM profile_group_members;", UB) == "1", "Migration seeded all tenants under forced owner RLS"
        assert sql(f"SELECT permissions FROM project_grants WHERE user_id='{UM}';", UA) == "1023"
        assert sql("SELECT bool_and(relrowsecurity AND relforcerowsecurity) FROM pg_class WHERE relname IN ('projects','profiles','profile_groups','profile_group_scopes','profile_group_members');") == "t"
        print("EW03_PG_MIGRATION: PASS (real non-superuser owner; transactional rollback; two-tenant seed; forced RLS restored; numeric grants unchanged)", flush=True)

        policy_query = "SELECT string_agg(policyname || ':' || COALESCE(qual,'') || ':' || COALESCE(with_check,''),'|' ORDER BY policyname) FROM pg_policies WHERE tablename='profile_group_members';"
        policies = sql(policy_query)
        permissions = (ROOT / "server/migrations/0025_group_member_permissions.sql").read_text(encoding="utf-8")
        sql("BEGIN;\n" + permissions + "\nROLLBACK;", atomic=False)
        assert sql(policy_query) == policies, "Policy migration rollback restores the original boundary"
        assert sql("SELECT to_regprocedure('profile_group_member_can(uuid,uuid,uuid)') IS NULL;") == "t"
        sql(permissions)
        rank_permissions = (ROOT / "server/migrations/0026_group_rank_permissions.sql").read_text(encoding="utf-8")
        policies = sql(policy_query)
        sql("BEGIN;\n" + rank_permissions + "\nROLLBACK;", atomic=False)
        assert sql(policy_query) == policies
        assert sql("SELECT to_regprocedure('profile_group_members_edit_guard()') IS NULL;") == "t"
        sql(rank_permissions)
        assert sql("SELECT bool_and(relrowsecurity AND relforcerowsecurity) FROM pg_class WHERE relname IN ('profile_groups','profile_group_scopes','profile_group_members');") == "t"
        print("EW15_PG_POLICY_MIGRATION: PASS (non-superuser owner; original policies restored on rollback; forced RLS preserved)", flush=True)

        for org, user, project, group in ((A, UA, PA, GA), (B, UB, PB, GB)):
            sql(f"INSERT INTO profile_groups(id,project_id,org_id,name,name_key,rank) VALUES ('{group}','{project}','{org}','Group','group',1024);", user)
        sql(f"UPDATE profile_group_members SET group_id='{GA}',rank=8192 WHERE profile_id='{FA}';", UA)
        sql(f"UPDATE profiles SET name='Old client rename',notes='kept',fp_seed='\\x0807060504030201' WHERE id='{FA}';", UA)
        assert sql(f"SELECT group_id::text||':'||rank FROM profile_group_members WHERE profile_id='{FA}';", UA) == GA + ":8192"
        assert sql("SELECT count(*) FROM profile_groups;", UB) == "1", "Other org cannot see A group"
        sql(f"""
          DO $$ BEGIN
            BEGIN
              UPDATE profile_group_members SET group_id='{GB}' WHERE profile_id='{FA}';
              RAISE EXCEPTION 'Unexpected cross-scope assignment';
            EXCEPTION WHEN raise_exception THEN
              IF SQLERRM <> 'groups.scopeMismatch' THEN RAISE; END IF;
            END;
          END $$;
        """, UA)
        sql(f"""
          DO $$ BEGIN
            BEGIN
              INSERT INTO profile_groups(id,project_id,org_id,name,name_key,rank) VALUES
                ('{GM}','{PA}','{A}','Denied','denied',2048);
              RAISE EXCEPTION 'Unexpected legacy grant expansion';
            EXCEPTION WHEN insufficient_privilege THEN NULL;
            END;
          END $$;
        """, UM)
        assert sql("UPDATE profile_groups SET name='Denied' RETURNING id;", UM) == ""
        assert sql(f"SELECT name FROM profile_groups WHERE id='{GA}';", UA) == "Group"

        # A genuinely authorised explicit grant enables the new action.
        sql(f"UPDATE project_grants SET permissions=4101 WHERE user_id='{UM}';", UA)
        sql(f"INSERT INTO profile_groups(id,project_id,org_id,name,name_key,rank) VALUES ('{GM}','{PA}','{A}','Allowed','allowed',2048);", UM)
        sql(f"UPDATE profile_group_members SET group_id='{GM}' WHERE profile_id='{FA}';", UM)
        assert sql(f"SELECT group_id FROM profile_group_members WHERE profile_id='{FA}';", UM) == GM
        sql(f"UPDATE project_grants SET permissions=4097 WHERE user_id='{UM}';", UA)
        assert sql(f"UPDATE profile_group_members SET rank=12345 WHERE profile_id='{FA}' RETURNING rank;", UM)=="12345", "Shared rank needs ManageGroups, not browser EditProfile"
        sql(f"""
          DO $$ BEGIN
            BEGIN
              UPDATE profile_group_members SET group_id='{GA}' WHERE profile_id='{FA}';
              RAISE EXCEPTION 'Rank permission became membership editing';
            EXCEPTION WHEN insufficient_privilege THEN NULL;
            END;
          END $$;
        """, UM)
        assert sql(f"SELECT group_id FROM profile_group_members WHERE profile_id='{FA}';", UM)==GM
        sql(f"UPDATE project_grants SET permissions=4101 WHERE user_id='{UM}';", UA)
        sql(f"UPDATE project_grants SET expires_at=now()-interval '1 second' WHERE user_id='{UM}';", UA)
        assert sql("SELECT count(*) FROM profile_groups;", UM) == "0", "Expired membership loses read access"
        print("EW03_PG_RBAC: PASS (tenant/project isolation; old grant denied; explicit grant allowed; expiry; cross-scope writes rejected)", flush=True)

        # New profiles from an old client with only View+CreateProfile still work.
        sql(f"UPDATE project_grants SET permissions=129,expires_at=NULL WHERE user_id='{UM}';", UA)
        old_revision = int(sql(f"SELECT revision FROM profile_group_scopes WHERE project_id='{PA}';", UA))
        sql(f"""INSERT INTO profiles(id,org_id,project_id,name,persona_id,fp_seed,created_by)
          VALUES ('aaaaaaaa-2222-0000-0000-000000000099','{A}','{PA}','Old create','fixture','\\x0102030405060708','{UM}');""", UM)
        assert int(sql(f"SELECT revision FROM profile_group_scopes WHERE project_id='{PA}';", UA)) > old_revision

        sql(f"INSERT INTO projects(id,org_id,name,created_by) VALUES ('{PA2}','{A}','Target','{UA}');", UA)
        sql(f"UPDATE profiles SET project_id='{PA2}' WHERE id='{FA}';", UA)
        assert sql(f"SELECT group_id IS NULL AND project_id='{PA2}' FROM profile_group_members WHERE profile_id='{FA}';", UA) == "t"
        sql(f"UPDATE profiles SET project_id='{PA}' WHERE id='{FA}';", UA)
        assert sql(f"SELECT group_id IS NULL FROM profile_group_members WHERE profile_id='{FA}';", UA) == "t"
        # An old EditProfile grant can still perform the original project move.
        sql(f"UPDATE project_grants SET permissions=5 WHERE user_id='{UM}'; INSERT INTO project_grants(project_id,user_id,permissions,granted_by) VALUES ('{PA2}','{UM}',5,'{UA}');", UA)
        sql(f"UPDATE profiles SET project_id='{PA2}' WHERE id='{FA}';", UM)
        assert sql(f"SELECT group_id IS NULL FROM profile_group_members WHERE profile_id='{FA}';", UA) == "t"
        sql(f"UPDATE profiles SET project_id='{PA}' WHERE id='{FA}';", UM)
        sql(f"UPDATE profile_group_members SET group_id='{GA}' WHERE profile_id='{FA}';", UA)
        sql(f"DELETE FROM profile_groups WHERE id='{GA}';", UA)
        assert sql(f"SELECT count(*) FROM profiles WHERE id='{FA}';", UA) == "1"
        assert sql(f"SELECT group_id IS NULL FROM profile_group_members WHERE profile_id='{FA}';", UA) == "t"
        sql(f"UPDATE project_grants SET permissions=257 WHERE user_id='{UM}';", UA)
        revision_before_trash = int(sql(f"SELECT revision FROM profile_group_scopes WHERE project_id='{PA}';", UA))
        sql(f"UPDATE profiles SET deleted_at=now() WHERE id='{FA}';", UM)
        assert int(sql(f"SELECT revision FROM profile_group_scopes WHERE project_id='{PA}';", UA)) > revision_before_trash
        sql(f"UPDATE profiles SET deleted_at=NULL WHERE id='{FA}';", UM)
        print("EW03_PG_COMPATIBILITY: PASS (old profile edits preserve groups; old narrow creator works; moves detach without resurrection; deleting group retains profile)", flush=True)

        revision = int(sql(f"SELECT revision FROM profile_group_scopes WHERE project_id='{PA}';", UA))
        query = f"UPDATE profile_group_scopes SET revision=revision+1 WHERE project_id='{PA}' AND revision={revision} RETURNING revision;"
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            results = list(pool.map(lambda _: sql(query, UA), range(2)))
        assert sum(bool(value) for value in results) == 1
        print("EW03_PG_CAS: PASS (two actual independent sessions; one revision winner, stale write changes nothing)", flush=True)
        sql((ROOT/'server/migrations/0027_profile_identity.sql').read_text(encoding='utf-8'))
        tree_migration=(ROOT/'server/migrations/0028_profile_group_tree.sql').read_text(encoding='utf-8')
        old_rows=sql("SELECT id::text||':'||rank FROM profile_groups ORDER BY id;",UA)
        sql("BEGIN;\n"+tree_migration+"\nROLLBACK;",atomic=False)
        assert sql("SELECT count(*) FROM information_schema.columns WHERE table_name='profile_groups' AND column_name='parent_id';")=="0"
        sql(tree_migration)
        assert sql("SELECT id::text||':'||rank FROM profile_groups ORDER BY id;",UA)==old_rows
        ids=[f'cccccccc-1111-0000-0000-{i:012}' for i in range(1,7)]
        for index,id in enumerate(ids[:5]):
            parent="NULL" if index==0 else "'"+ids[index-1]+"'"
            sql(f"INSERT INTO profile_groups(id,project_id,org_id,name,name_key,rank,parent_id) VALUES ('{id}','{PA}','{A}','Tree {index}','tree {index}',{1024*(index+1)},{parent});",UA)
        def rejected(statement,message):
            sql("DO $$ BEGIN BEGIN "+statement+"; RAISE EXCEPTION 'unexpected acceptance'; EXCEPTION WHEN check_violation THEN IF SQLERRM <> '"+message+"' THEN RAISE; END IF; END; END $$;",UA)
        rejected(f"UPDATE profile_groups SET parent_id='{ids[4]}' WHERE id='{ids[0]}'","groups.cycle")
        rejected(f"UPDATE profile_groups SET parent_id='{GB}' WHERE id='{ids[0]}'","groups.scopeMismatch")
        rejected(f"INSERT INTO profile_groups(id,project_id,org_id,name,name_key,rank,parent_id) VALUES ('{ids[5]}','{PA}','{A}','Too deep','too deep',8192,'{ids[4]}')","groups.depth")
        sql(f"UPDATE profile_group_members SET group_id='{ids[4]}' WHERE profile_id='{FA}';",UA)
        sql(f"UPDATE profiles SET notes='Legacy tree metadata' WHERE id='{FA}'; UPDATE profile_groups SET name='Legacy tree rename' WHERE id='{ids[4]}';",UA)
        assert sql(f"SELECT parent_id FROM profile_groups WHERE id='{ids[4]}';",UA)==ids[3]
        sql(f"DELETE FROM profile_groups WHERE id='{ids[3]}';",UA)
        assert sql(f"SELECT parent_id IS NULL FROM profile_groups WHERE id='{ids[4]}';",UA)=="t"
        assert sql(f"SELECT group_id FROM profile_group_members WHERE profile_id='{FA}';",UA)==ids[4]
        assert sql("SELECT bool_and(relrowsecurity AND relforcerowsecurity) FROM pg_class WHERE relname IN ('profile_groups','profiles','profile_group_scopes','profile_group_members');")=="t"
        # Rollback flattening is explicit and never discards a non-root edge.
        rollback="""DO $$ BEGIN IF EXISTS(SELECT 1 FROM profile_groups WHERE parent_id IS NOT NULL) THEN RAISE EXCEPTION 'groups.depth' USING ERRCODE='23514'; END IF; END $$;
        DROP TRIGGER profile_groups_validate_parent ON profile_groups;
        DROP FUNCTION profile_groups_validate_parent(); DROP INDEX profile_groups_parent_order;
        ALTER TABLE profile_groups DROP CONSTRAINT profile_groups_parent_fk, DROP CONSTRAINT profile_groups_parent_scope;
        ALTER TABLE profile_groups DROP COLUMN parent_id;"""
        rejected("DO $guard$ BEGIN IF EXISTS(SELECT 1 FROM profile_groups WHERE parent_id IS NOT NULL) THEN RAISE EXCEPTION 'groups.depth' USING ERRCODE='23514'; END IF; END $guard$",'groups.depth')
        sql('BEGIN; UPDATE profile_groups SET parent_id=NULL; '+rollback+' ROLLBACK;',UA,atomic=False)
        assert sql(f"SELECT parent_id FROM profile_groups WHERE id='{ids[2]}';",UA)==ids[1]
        print('AG16_PG_TREE: PASS transactional upgrade rollback; original ranks preserved; same-project FK/cycle/depth; old-client edits; parent delete promotes child and retains members; FORCE RLS unchanged',flush=True)

        sql((ROOT/'server/migrations/0029_pending_cookies.sql').read_text(encoding='utf-8'))
        credential_ids = ('aaaaaaaa-4444-0000-0000-000000000001', 'bbbbbbbb-4444-0000-0000-000000000001')
        for user, profile, credential, marker in ((UA, FA, credential_ids[0], '11'), (UB, FB, credential_ids[1], '22')):
            sql(f"""INSERT INTO credentials(id,profile_id,label,site,payload_enc,wrapped_dek)
                VALUES ('{credential}','{profile}','Historical login','https://fixture.invalid',decode('a1','hex'),decode('b2','hex'));
              INSERT INTO autofill_tokens(token_hash,credential_id,profile_id,issued_to,field,expires_at)
                VALUES (decode(repeat('{marker}',32),'hex'),'{credential}','{profile}','{user}','password',clock_timestamp()+interval '5 minutes');""", user)
        credential_policy = sql("SELECT string_agg(tablename||':'||policyname||':'||COALESCE(qual,'')||':'||COALESCE(with_check,''),'|' ORDER BY tablename,policyname) FROM pg_policies WHERE tablename IN ('credentials','autofill_tokens');")
        autofill_migration = (ROOT/'server/migrations/0030_credential_autofill_revision.sql').read_text(encoding='utf-8')
        sql('BEGIN;\n'+autofill_migration+'\nROLLBACK;', atomic=False)
        assert sql("SELECT count(*) FROM information_schema.columns WHERE (table_name='credentials' AND column_name='revision') OR (table_name IN ('org_members','project_grants','profile_grants') AND column_name='autofill_revision') OR (table_name='autofill_tokens' AND column_name IN ('credential_revision','lock_hash','session_hash','authority_revision'));") == '0'
        assert sql("SELECT count(*) FROM pg_trigger WHERE tgname IN ('org_members_autofill_revision','project_grants_autofill_revision','profile_grants_autofill_revision');") == '0'
        for user in (UA, UB):
            assert sql("SELECT count(*) FROM autofill_tokens;", user) == '1', 'Upgrade rollback retains historical tokens in each tenant'
        sql(autofill_migration)
        revisions = [sql("SELECT revision FROM credentials;", user) for user in (UA, UB)]
        assert len(set(revisions)) == 2 and all(revision and revision != '00000000-0000-0000-0000-000000000000' for revision in revisions)
        for user in (UA, UB):
            assert sql("SELECT count(*) FROM credentials;", user) == '1'
            assert sql("SELECT encode(payload_enc,'hex')||':'||encode(wrapped_dek,'hex') FROM credentials;", user) == 'a1:b2'
            assert sql("SELECT bool_and(t.credential_revision<>c.revision AND t.lock_hash=decode(repeat('00',32),'hex') AND t.session_hash=decode(repeat('00',32),'hex') AND t.authority_revision='null'::jsonb) FROM autofill_tokens t JOIN credentials c ON c.id=t.credential_id;", user) == 't', 'Historical grants fail closed after upgrade'
        assert sql("SELECT count(*) FROM information_schema.columns WHERE table_name='autofill_tokens' AND column_name IN ('credential_revision','lock_hash','session_hash','authority_revision') AND is_nullable='NO' AND column_default IS NULL;") == '4'
        assert sql("SELECT bool_and(relrowsecurity AND relforcerowsecurity) FROM pg_class WHERE relname IN ('credentials','autofill_tokens');") == 't'
        assert sql("SELECT string_agg(tablename||':'||policyname||':'||COALESCE(qual,'')||':'||COALESCE(with_check,''),'|' ORDER BY tablename,policyname) FROM pg_policies WHERE tablename IN ('credentials','autofill_tokens');") == credential_policy
        print('AG15_PG_AUTOFILL_MIGRATION: PASS upgrade/transaction rollback; two-tenant revision backfill; ciphertext/RLS preserved; historical grants invalid; new bindings mandatory', flush=True)
        if server_tests:
            port = cmd("docker", "port", cid, "5432/tcp").rsplit(":", 1)[1]
            env = {**os.environ, "DATABASE_URL": f"postgres://fury_ew@127.0.0.1:{port}/fury_fixture",
                   "DATABASE_SUPERUSER_URL": f"postgres://postgres@127.0.0.1:{port}/fury_fixture"}
            result = subprocess.run(["cargo", "test", "--locked", "-p", "fury-server", "--", "--nocapture"], cwd=ROOT,
                                    env=env, timeout=300, capture_output=True, text=True, encoding="utf-8",
                                    creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
            evidence = ROOT / "dist-win/ag15-team-autofill-server-tests.log"
            evidence.parent.mkdir(parents=True, exist_ok=True)
            evidence.write_text(result.stdout + result.stderr, encoding="utf-8")
            for line in (result.stdout + result.stderr).splitlines():
                if line.startswith(("running ", "test result:", "SKIPPED")) or "FAILED" in line:
                    print(line, flush=True)
            assert result.returncode == 0, "Real owner/RLS server suite failed"
            output = result.stdout + result.stderr
            assert 'SKIPPED' not in output, 'Real owner/RLS server suite skipped database checks'
            assert re.search(r'(?m)^test result: ok\. [1-9][0-9]* passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;', output), 'Real owner/RLS server suite did not run the complete test set'
            print("EW03_SERVER_SUITE: PASS (DATABASE_URL pointed only at the owned tmpfs fixture)", flush=True)
    finally:
        if cid:
            labels = json.loads(cmd("docker", "inspect", "--format", "{{json .Config.Labels}}", cid))
            assert labels.get("fury.task") == "environment-groups", "Only this owned container may be removed"
            cmd("docker", "rm", "-f", cid)
            assert not cmd("docker", "ps", "-aq", "--filter", f"name=^/{NAME}$")
            print("EW03_PG_CLEANUP: PASS (owned tmpfs container removed; no volume or host fixture allocated)", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--server-tests", action="store_true")
    run(parser.parse_args().server_tests)
