-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Metadata only: all existing ACLs, memberships, ranks and browser rows remain.
ALTER TABLE profile_groups ADD COLUMN parent_id UUID;
ALTER TABLE profile_groups ADD CONSTRAINT profile_groups_parent_scope UNIQUE(id,project_id,org_id);
ALTER TABLE profile_groups ADD CONSTRAINT profile_groups_parent_fk
    FOREIGN KEY(parent_id,project_id,org_id) REFERENCES profile_groups(id,project_id,org_id)
    ON DELETE SET NULL (parent_id);
CREATE INDEX profile_groups_parent_order ON profile_groups(project_id,parent_id,rank,id);

CREATE FUNCTION profile_groups_validate_parent() RETURNS TRIGGER LANGUAGE plpgsql
SET search_path = public, pg_temp AS $$
BEGIN
    -- The same scope row serializes API and direct-SQL structure mutations.
    PERFORM 1 FROM profile_group_scopes WHERE project_id=NEW.project_id FOR UPDATE;
    IF TG_OP='UPDATE' AND (NEW.id,NEW.project_id,NEW.org_id) IS DISTINCT FROM (OLD.id,OLD.project_id,OLD.org_id) THEN
        RAISE EXCEPTION 'groups.scopeMismatch' USING ERRCODE='23514';
    END IF;
    IF TG_OP='UPDATE' AND NEW.parent_id IS NOT DISTINCT FROM OLD.parent_id THEN RETURN NEW; END IF;
    IF NEW.parent_id IS NOT NULL AND NOT EXISTS (
        SELECT 1 FROM profile_groups WHERE id=NEW.parent_id AND project_id=NEW.project_id AND org_id=NEW.org_id
    ) THEN RAISE EXCEPTION 'groups.scopeMismatch' USING ERRCODE='23514'; END IF;
    IF NEW.parent_id=NEW.id OR EXISTS (
        WITH RECURSIVE parents(id,parent_id,depth) AS (
            SELECT id,parent_id,1 FROM profile_groups WHERE id=NEW.parent_id
            UNION ALL
            SELECT g.id,g.parent_id,p.depth+1 FROM parents p JOIN profile_groups g ON g.id=p.parent_id WHERE p.depth<5
        ) SELECT 1 FROM parents WHERE id=NEW.id
    ) THEN RAISE EXCEPTION 'groups.cycle' USING ERRCODE='23514'; END IF;
    IF EXISTS (
        WITH RECURSIVE edges(id,parent_id) AS (
            SELECT id,CASE WHEN id=NEW.id THEN NEW.parent_id ELSE parent_id END FROM profile_groups WHERE project_id=NEW.project_id
            UNION ALL SELECT NEW.id,NEW.parent_id WHERE TG_OP='INSERT'
        ), parents(id,parent_id,depth) AS (
            SELECT id,parent_id,1 FROM edges
            UNION ALL
            SELECT e.id,e.parent_id,p.depth+1 FROM parents p JOIN edges e ON e.id=p.parent_id WHERE p.depth<=5
        ) SELECT 1 FROM parents WHERE depth>5
    ) THEN RAISE EXCEPTION 'groups.depth' USING ERRCODE='23514'; END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER profile_groups_validate_parent BEFORE INSERT OR UPDATE ON profile_groups
    FOR EACH ROW EXECUTE FUNCTION profile_groups_validate_parent();
