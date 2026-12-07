-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Additive after schema.sql; a legacy metadata write never touches this edge.
CREATE INDEX IF NOT EXISTS profile_groups_parent_order ON profile_groups(scope_key,parent_id,rank,id);

CREATE TRIGGER IF NOT EXISTS profile_group_parent_insert
BEFORE INSERT ON profile_groups
BEGIN
    SELECT CASE WHEN NEW.parent_id IS NOT NULL AND NOT EXISTS (
        SELECT 1 FROM profile_groups WHERE id=NEW.parent_id AND scope_key=NEW.scope_key
    ) THEN RAISE(ABORT,'groups.scopeMismatch') END;
    SELECT CASE WHEN NEW.parent_id=NEW.id THEN RAISE(ABORT,'groups.cycle') END;
    SELECT CASE WHEN EXISTS (
        WITH RECURSIVE parents(id,parent_id,depth) AS (
            SELECT id,parent_id,1 FROM profile_groups WHERE id=NEW.parent_id
            UNION ALL
            SELECT g.id,g.parent_id,p.depth+1 FROM parents p JOIN profile_groups g ON g.id=p.parent_id WHERE p.depth<5
        ) SELECT 1 FROM parents WHERE depth>=5
    ) THEN RAISE(ABORT,'groups.depth') END;
END;

CREATE TRIGGER IF NOT EXISTS profile_group_parent_update
BEFORE UPDATE OF parent_id ON profile_groups
WHEN NEW.parent_id IS NOT OLD.parent_id
BEGIN
    SELECT CASE WHEN NEW.parent_id IS NOT NULL AND NOT EXISTS (
        SELECT 1 FROM profile_groups WHERE id=NEW.parent_id AND scope_key=NEW.scope_key
    ) THEN RAISE(ABORT,'groups.scopeMismatch') END;
    SELECT CASE WHEN NEW.parent_id=NEW.id OR EXISTS (
        WITH RECURSIVE parents(id,parent_id,depth) AS (
            SELECT id,parent_id,1 FROM profile_groups WHERE id=NEW.parent_id
            UNION ALL
            SELECT g.id,g.parent_id,p.depth+1 FROM parents p JOIN profile_groups g ON g.id=p.parent_id WHERE p.depth<5
        ) SELECT 1 FROM parents WHERE id=NEW.id
    ) THEN RAISE(ABORT,'groups.cycle') END;
    SELECT CASE WHEN EXISTS (
        WITH RECURSIVE edges(id,parent_id) AS (
            SELECT id,CASE WHEN id=NEW.id THEN NEW.parent_id ELSE parent_id END FROM profile_groups WHERE scope_key=NEW.scope_key
        ), parents(id,parent_id,depth) AS (
            SELECT id,parent_id,1 FROM edges
            UNION ALL
            SELECT e.id,e.parent_id,p.depth+1 FROM parents p JOIN edges e ON e.id=p.parent_id WHERE p.depth<=5
        ) SELECT 1 FROM parents WHERE depth>5
    ) THEN RAISE(ABORT,'groups.depth') END;
END;
