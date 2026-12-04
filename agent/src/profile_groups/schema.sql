-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Additive metadata: legacy Profile writes never carry or erase group fields.
CREATE TABLE IF NOT EXISTS profile_group_scopes (
    scope_key TEXT PRIMARY KEY,
    project_id TEXT REFERENCES projects(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL DEFAULT 0 CHECK(revision >= 0),
    CHECK(scope_key = COALESCE('project:' || project_id, 'local'))
);
CREATE UNIQUE INDEX IF NOT EXISTS profile_group_scope_project
    ON profile_group_scopes(project_id) WHERE project_id IS NOT NULL;
INSERT OR IGNORE INTO profile_group_scopes(scope_key) VALUES ('local');
INSERT OR IGNORE INTO profile_group_scopes(scope_key, project_id)
    SELECT 'project:' || id, id FROM projects;

CREATE TABLE IF NOT EXISTS profile_groups (
    id TEXT PRIMARY KEY,
    scope_key TEXT NOT NULL REFERENCES profile_group_scopes(scope_key) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK(length(CAST(name AS BLOB)) BETWEEN 1 AND 80 AND trim(name) <> ''),
    name_key TEXT NOT NULL CHECK(length(CAST(name_key AS BLOB)) BETWEEN 1 AND 240),
    rank INTEGER NOT NULL CHECK(rank >= 0),
    revision INTEGER NOT NULL DEFAULT 0 CHECK(revision >= 0),
    created_at TEXT NOT NULL,
    UNIQUE(scope_key, name_key)
);
CREATE INDEX IF NOT EXISTS profile_groups_order ON profile_groups(scope_key, rank, id);
CREATE TABLE IF NOT EXISTS profile_group_members (
    profile_id TEXT PRIMARY KEY REFERENCES profiles(id) ON DELETE CASCADE,
    scope_key TEXT NOT NULL REFERENCES profile_group_scopes(scope_key) ON DELETE CASCADE,
    group_id TEXT REFERENCES profile_groups(id) ON DELETE SET NULL,
    rank INTEGER NOT NULL CHECK(rank >= 0)
);
CREATE INDEX IF NOT EXISTS profile_group_members_order
    ON profile_group_members(scope_key, group_id, rank, profile_id);

-- Match the existing local profile listing's name order with an ID tie-breaker.
-- Reopening the store preserves every existing assignment and manual rank.
INSERT OR IGNORE INTO profile_group_members(profile_id, scope_key, group_id, rank)
    SELECT id, COALESCE('project:' || project_id, 'local'), NULL,
           1024 * row_number() OVER (PARTITION BY project_id ORDER BY name, id)
    FROM profiles p WHERE NOT EXISTS (
        SELECT 1 FROM profile_group_members m WHERE m.profile_id = p.id
    );

CREATE TRIGGER IF NOT EXISTS profile_group_members_scope_insert
BEFORE INSERT ON profile_group_members
WHEN NOT EXISTS (
    SELECT 1 FROM profiles p WHERE p.id = NEW.profile_id
      AND COALESCE('project:' || p.project_id, 'local') = NEW.scope_key
) OR (NEW.group_id IS NOT NULL AND NOT EXISTS (
    SELECT 1 FROM profile_groups g WHERE g.id = NEW.group_id AND g.scope_key = NEW.scope_key
))
BEGIN SELECT RAISE(ABORT, 'groups.scopeMismatch'); END;

CREATE TRIGGER IF NOT EXISTS profile_group_members_scope_update
BEFORE UPDATE OF profile_id, scope_key, group_id ON profile_group_members
WHEN NEW.profile_id IS NOT OLD.profile_id OR NOT EXISTS (
    SELECT 1 FROM profiles p WHERE p.id = NEW.profile_id
      AND COALESCE('project:' || p.project_id, 'local') = NEW.scope_key
) OR (NEW.group_id IS NOT NULL AND NOT EXISTS (
    SELECT 1 FROM profile_groups g WHERE g.id = NEW.group_id AND g.scope_key = NEW.scope_key
))
BEGIN SELECT RAISE(ABORT, 'groups.scopeMismatch'); END;

CREATE TRIGGER IF NOT EXISTS profile_group_scopes_immutable
BEFORE UPDATE OF scope_key, project_id ON profile_group_scopes
WHEN NEW.scope_key IS NOT OLD.scope_key OR NEW.project_id IS NOT OLD.project_id
BEGIN SELECT RAISE(ABORT, 'groups.scopeMismatch'); END;

CREATE TRIGGER IF NOT EXISTS profile_groups_immutable_scope
BEFORE UPDATE OF id, scope_key ON profile_groups
WHEN NEW.id IS NOT OLD.id OR NEW.scope_key IS NOT OLD.scope_key
BEGIN SELECT RAISE(ABORT, 'groups.scopeMismatch'); END;

CREATE TRIGGER IF NOT EXISTS profile_group_project_insert AFTER INSERT ON projects
BEGIN
    INSERT OR IGNORE INTO profile_group_scopes(scope_key, project_id)
        VALUES ('project:' || NEW.id, NEW.id);
END;
CREATE TRIGGER IF NOT EXISTS profile_group_profile_insert AFTER INSERT ON profiles
BEGIN
    INSERT INTO profile_group_members(profile_id, scope_key, rank)
        VALUES (NEW.id, COALESCE('project:' || NEW.project_id, 'local'),
        1024 + COALESCE((SELECT max(rank) FROM profile_group_members
          WHERE scope_key = COALESCE('project:' || NEW.project_id, 'local') AND group_id IS NULL), 0));
END;
CREATE TRIGGER IF NOT EXISTS profile_group_profile_move AFTER UPDATE OF project_id ON profiles
WHEN NEW.project_id IS NOT OLD.project_id
BEGIN
    DELETE FROM profile_group_members WHERE profile_id = NEW.id;
    INSERT INTO profile_group_members(profile_id, scope_key, rank)
        VALUES (NEW.id, COALESCE('project:' || NEW.project_id, 'local'),
        1024 + COALESCE((SELECT max(rank) FROM profile_group_members
          WHERE scope_key = COALESCE('project:' || NEW.project_id, 'local') AND group_id IS NULL), 0));
END;
CREATE TRIGGER IF NOT EXISTS profile_group_profile_visibility AFTER UPDATE OF deleted_at ON profiles
WHEN NEW.deleted_at IS NOT OLD.deleted_at
BEGIN
    UPDATE profile_group_scopes SET revision = revision + 1
        WHERE scope_key = COALESCE('project:' || NEW.project_id, 'local');
END;
CREATE TRIGGER IF NOT EXISTS profile_group_changed_insert AFTER INSERT ON profile_groups
BEGIN UPDATE profile_group_scopes SET revision = revision + 1 WHERE scope_key = NEW.scope_key; END;
CREATE TRIGGER IF NOT EXISTS profile_group_changed_update AFTER UPDATE ON profile_groups
BEGIN UPDATE profile_group_scopes SET revision = revision + 1 WHERE scope_key = NEW.scope_key; END;
CREATE TRIGGER IF NOT EXISTS profile_group_changed_delete AFTER DELETE ON profile_groups
BEGIN UPDATE profile_group_scopes SET revision = revision + 1 WHERE scope_key = OLD.scope_key; END;
CREATE TRIGGER IF NOT EXISTS profile_group_member_insert AFTER INSERT ON profile_group_members
BEGIN UPDATE profile_group_scopes SET revision = revision + 1 WHERE scope_key = NEW.scope_key; END;
CREATE TRIGGER IF NOT EXISTS profile_group_member_update AFTER UPDATE ON profile_group_members
BEGIN UPDATE profile_group_scopes SET revision = revision + 1 WHERE scope_key IN (NEW.scope_key, OLD.scope_key); END;
CREATE TRIGGER IF NOT EXISTS profile_group_member_delete AFTER DELETE ON profile_group_members
BEGIN UPDATE profile_group_scopes SET revision = revision + 1 WHERE scope_key = OLD.scope_key; END;
