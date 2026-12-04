-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Business grouping is independent of project ACLs and the Profile write DTO.
-- Legacy explicit grants are numeric masks: this migration never changes them.
ALTER TABLE projects ADD CONSTRAINT projects_group_scope UNIQUE(id, org_id);
CREATE TABLE profile_group_scopes (
    project_id UUID PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
    org_id UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    revision BIGINT NOT NULL DEFAULT 0 CHECK(revision >= 0),
    UNIQUE(project_id, org_id),
    FOREIGN KEY(project_id, org_id) REFERENCES projects(id, org_id) ON DELETE CASCADE
);
CREATE TABLE profile_groups (
    id UUID PRIMARY KEY,
    project_id UUID NOT NULL,
    org_id UUID NOT NULL,
    name TEXT NOT NULL CHECK(octet_length(name) BETWEEN 1 AND 80 AND btrim(name) <> ''),
    name_key TEXT NOT NULL CHECK(octet_length(name_key) BETWEEN 1 AND 240),
    rank BIGINT NOT NULL CHECK(rank >= 0),
    revision BIGINT NOT NULL DEFAULT 0 CHECK(revision >= 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE(project_id, name_key),
    FOREIGN KEY(project_id, org_id) REFERENCES profile_group_scopes(project_id, org_id) ON DELETE CASCADE
);
CREATE INDEX profile_groups_order ON profile_groups(project_id, rank, id);

-- Composite reference enforces the profile's actual organisation and project.
-- Cascade preserves old clients' cross-project move behavior, while the BEFORE
-- trigger below detaches the former business group rather than resurrecting it.
ALTER TABLE profiles ADD CONSTRAINT profiles_group_scope UNIQUE(id, project_id, org_id);
CREATE TABLE profile_group_members (
    profile_id UUID PRIMARY KEY,
    project_id UUID NOT NULL,
    org_id UUID NOT NULL,
    group_id UUID REFERENCES profile_groups(id) ON DELETE SET NULL,
    rank BIGINT NOT NULL CHECK(rank >= 0),
    FOREIGN KEY(profile_id, project_id, org_id) REFERENCES profiles(id, project_id, org_id)
        ON DELETE CASCADE ON UPDATE CASCADE
);
CREATE INDEX profile_group_members_order ON profile_group_members(project_id, group_id, rank, profile_id);

-- SQLx runs this migration in a transaction; these ACCESS EXCLUSIVE locks and
-- owner-only seed reads are never visible as a committed RLS relaxation.
-- Without this, an owner migration role silently seeds zero rows under FORCE.
ALTER TABLE projects NO FORCE ROW LEVEL SECURITY;
ALTER TABLE profiles NO FORCE ROW LEVEL SECURITY;
INSERT INTO profile_group_scopes(project_id, org_id) SELECT id, org_id FROM projects;
INSERT INTO profile_group_members(profile_id, project_id, org_id, rank)
    SELECT id, project_id, org_id, 1024 * row_number() OVER (PARTITION BY project_id ORDER BY name, id) FROM profiles;
ALTER TABLE projects FORCE ROW LEVEL SECURITY;
ALTER TABLE profiles FORCE ROW LEVEL SECURITY;

-- No policy cycle: this helper reads only organisation membership and the
-- existing project grants, never groups, group members or profile shares.
CREATE FUNCTION profile_group_can(project UUID, organization UUID, bits BIGINT)
RETURNS BOOLEAN LANGUAGE SQL STABLE SECURITY DEFINER
SET search_path = public, pg_temp AS $$
    SELECT EXISTS (
        SELECT 1 FROM org_members m
        WHERE m.user_id = current_app_user() AND m.org_id = organization
          AND (m.role IN ('owner', 'admin') OR EXISTS (
            SELECT 1 FROM project_grants g
            WHERE g.project_id = project AND g.user_id = m.user_id
              AND (g.expires_at IS NULL OR g.expires_at > now())
              AND (g.permissions & bits) = bits
          ))
    );
$$;
ALTER TABLE profile_group_scopes ENABLE ROW LEVEL SECURITY;
ALTER TABLE profile_group_scopes FORCE ROW LEVEL SECURITY;
ALTER TABLE profile_groups ENABLE ROW LEVEL SECURITY;
ALTER TABLE profile_groups FORCE ROW LEVEL SECURITY;
ALTER TABLE profile_group_members ENABLE ROW LEVEL SECURITY;
ALTER TABLE profile_group_members FORCE ROW LEVEL SECURITY;

CREATE POLICY group_scope_read ON profile_group_scopes FOR SELECT
    USING (profile_group_can(project_id, org_id, 1));
CREATE POLICY group_scope_create ON profile_group_scopes FOR INSERT
    WITH CHECK (profile_group_can(project_id, org_id, 4097) OR profile_group_can(project_id, org_id, 513));
-- Legacy EditProfile moves must still advance the metadata revision.
CREATE POLICY group_scope_update ON profile_group_scopes FOR UPDATE
    USING (profile_group_can(project_id, org_id, 4097) OR profile_group_can(project_id, org_id, 5) OR profile_group_can(project_id, org_id, 129) OR profile_group_can(project_id, org_id, 257))
    WITH CHECK (profile_group_can(project_id, org_id, 4097) OR profile_group_can(project_id, org_id, 5) OR profile_group_can(project_id, org_id, 129) OR profile_group_can(project_id, org_id, 257));
CREATE POLICY groups_read ON profile_groups FOR SELECT USING (profile_group_can(project_id, org_id, 1));
CREATE POLICY groups_insert ON profile_groups FOR INSERT WITH CHECK (profile_group_can(project_id, org_id, 4097));
CREATE POLICY groups_update ON profile_groups FOR UPDATE
    USING (profile_group_can(project_id, org_id, 4097)) WITH CHECK (profile_group_can(project_id, org_id, 4097));
CREATE POLICY groups_delete ON profile_groups FOR DELETE USING (profile_group_can(project_id, org_id, 4097));
CREATE POLICY group_members_read ON profile_group_members FOR SELECT USING (profile_group_can(project_id, org_id, 1));
CREATE POLICY group_members_insert ON profile_group_members FOR INSERT
    WITH CHECK (profile_group_can(project_id, org_id, 4101)
        OR (group_id IS NULL AND profile_group_can(project_id, org_id, 129)));
CREATE POLICY group_members_update ON profile_group_members FOR UPDATE
    USING (profile_group_can(project_id, org_id, 4101)) WITH CHECK (profile_group_can(project_id, org_id, 4101));
CREATE POLICY group_members_delete ON profile_group_members FOR DELETE
    USING (profile_group_can(project_id, org_id, 4101));

CREATE FUNCTION profile_group_validate() RETURNS TRIGGER LANGUAGE plpgsql
SET search_path = public, pg_temp AS $$
BEGIN
    IF TG_OP = 'UPDATE' THEN
        IF NEW.profile_id <> OLD.profile_id THEN
            RAISE EXCEPTION 'groups.scopeMismatch';
        END IF;
        IF (NEW.project_id, NEW.org_id) IS DISTINCT FROM (OLD.project_id, OLD.org_id) THEN
            NEW.group_id := NULL;
            NEW.rank := 1024 + COALESCE((SELECT max(rank) FROM profile_group_members m
                WHERE m.project_id = NEW.project_id AND m.group_id IS NULL), 0);
        END IF;
    END IF;
    IF NEW.group_id IS NOT NULL AND NOT EXISTS (
        SELECT 1 FROM profile_groups g WHERE g.id = NEW.group_id
            AND g.project_id = NEW.project_id AND g.org_id = NEW.org_id
    ) THEN
        RAISE EXCEPTION 'groups.scopeMismatch';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER profile_group_validate BEFORE INSERT OR UPDATE ON profile_group_members
    FOR EACH ROW EXECUTE FUNCTION profile_group_validate();

CREATE FUNCTION profile_group_project_created() RETURNS TRIGGER LANGUAGE plpgsql
SET search_path = public, pg_temp AS $$
BEGIN
    INSERT INTO profile_group_scopes(project_id, org_id) VALUES (NEW.id, NEW.org_id);
    RETURN NEW;
END;
$$;
CREATE TRIGGER profile_group_project_created AFTER INSERT ON projects
    FOR EACH ROW EXECUTE FUNCTION profile_group_project_created();

CREATE FUNCTION profile_group_profile_created() RETURNS TRIGGER LANGUAGE plpgsql
SET search_path = public, pg_temp AS $$
BEGIN
    INSERT INTO profile_group_members(profile_id, project_id, org_id, rank)
        VALUES (NEW.id, NEW.project_id, NEW.org_id, 1024 + COALESCE((
            SELECT max(rank) FROM profile_group_members m
            WHERE m.project_id = NEW.project_id AND m.group_id IS NULL), 0));
    RETURN NEW;
END;
$$;
CREATE TRIGGER profile_group_profile_created AFTER INSERT ON profiles
    FOR EACH ROW EXECUTE FUNCTION profile_group_profile_created();

CREATE FUNCTION profile_group_revision() RETURNS TRIGGER LANGUAGE plpgsql
SET search_path = public, pg_temp AS $$
BEGIN
    IF TG_OP <> 'DELETE' THEN
        UPDATE profile_group_scopes SET revision = revision + 1 WHERE project_id = NEW.project_id;
    END IF;
    IF TG_OP = 'DELETE' OR (TG_OP = 'UPDATE' AND OLD.project_id <> NEW.project_id) THEN
        UPDATE profile_group_scopes SET revision = revision + 1 WHERE project_id = OLD.project_id;
    END IF;
    RETURN NULL;
END;
$$;
CREATE TRIGGER profile_group_revision AFTER INSERT OR UPDATE OR DELETE ON profile_groups
    FOR EACH ROW EXECUTE FUNCTION profile_group_revision();
CREATE TRIGGER profile_group_member_revision AFTER INSERT OR UPDATE OR DELETE ON profile_group_members
    FOR EACH ROW EXECUTE FUNCTION profile_group_revision();

CREATE FUNCTION profile_group_visibility() RETURNS TRIGGER LANGUAGE plpgsql
SET search_path = public, pg_temp AS $$
BEGIN
    IF NEW.deleted_at IS DISTINCT FROM OLD.deleted_at THEN
        UPDATE profile_group_scopes SET revision = revision + 1 WHERE project_id = NEW.project_id;
    END IF;
    RETURN NULL;
END;
$$;
CREATE TRIGGER profile_group_visibility AFTER UPDATE OF deleted_at ON profiles
    FOR EACH ROW EXECUTE FUNCTION profile_group_visibility();

CREATE FUNCTION profile_group_fixed_scope() RETURNS TRIGGER LANGUAGE plpgsql
SET search_path = public, pg_temp AS $$
BEGIN
    IF (NEW.id, NEW.project_id, NEW.org_id) IS DISTINCT FROM (OLD.id, OLD.project_id, OLD.org_id) THEN
        RAISE EXCEPTION 'groups.scopeMismatch';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER profile_group_fixed_scope BEFORE UPDATE ON profile_groups
    FOR EACH ROW EXECUTE FUNCTION profile_group_fixed_scope();
