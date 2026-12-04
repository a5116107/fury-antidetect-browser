-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Shared display order requires View + ManageGroups, not permission to edit
-- browser identity. Changing the actual group still requires EditProfile.
CREATE FUNCTION profile_group_members_edit_guard() RETURNS TRIGGER LANGUAGE plpgsql
SET search_path = public, pg_temp AS $$
BEGIN
    -- Existing FK-cascaded profile moves retain the old client contract. The
    -- composite FK and profile_group_validate enforce the new project scope.
    IF (NEW.project_id, NEW.org_id) IS DISTINCT FROM (OLD.project_id, OLD.org_id) THEN
        RETURN NEW;
    END IF;
    IF NEW.group_id IS DISTINCT FROM OLD.group_id THEN
        -- Deleting a group unassigns its profiles via SET NULL. This is group
        -- deletion, not an independent request to edit every profile.
        IF OLD.group_id IS NOT NULL AND NEW.group_id IS NULL AND NOT EXISTS (
            SELECT 1 FROM profile_groups WHERE id=OLD.group_id
        ) THEN
            RETURN NEW;
        END IF;
        IF NOT profile_group_member_can(OLD.profile_id, OLD.project_id, OLD.org_id) THEN
            RAISE EXCEPTION 'groups.permissionDenied' USING ERRCODE='42501';
        END IF;
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER profile_group_members_edit_guard BEFORE UPDATE ON profile_group_members
    FOR EACH ROW EXECUTE FUNCTION profile_group_members_edit_guard();

DROP POLICY group_members_update ON profile_group_members;
CREATE POLICY group_members_update ON profile_group_members FOR UPDATE
    USING (profile_group_can(project_id, org_id, 4097))
    WITH CHECK (profile_group_can(project_id, org_id, 4097));
