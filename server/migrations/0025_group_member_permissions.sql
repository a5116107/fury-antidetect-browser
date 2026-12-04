-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Match the established project + direct-profile EditProfile contract.
-- A direct profile grant never grants visibility of other project members,
-- ManageGroups, or any permission to another organisation.
CREATE FUNCTION profile_group_member_can(profile UUID, project UUID, organization UUID)
RETURNS BOOLEAN LANGUAGE SQL STABLE SECURITY DEFINER
SET search_path = public, pg_temp AS $$
    SELECT profile_group_can(project, organization, 4097)
      AND (profile_group_can(project, organization, 5) OR EXISTS (
        SELECT 1 FROM profile_grants g
        WHERE g.profile_id = profile AND g.user_id = current_app_user()
          AND (g.expires_at IS NULL OR g.expires_at > now())
          AND (g.permissions & 4) = 4
      ));
$$;

DROP POLICY group_members_insert ON profile_group_members;
DROP POLICY group_members_update ON profile_group_members;
DROP POLICY group_members_delete ON profile_group_members;
CREATE POLICY group_members_insert ON profile_group_members FOR INSERT
    WITH CHECK (profile_group_member_can(profile_id, project_id, org_id)
        OR (group_id IS NULL AND profile_group_can(project_id, org_id, 129)));
CREATE POLICY group_members_update ON profile_group_members FOR UPDATE
    USING (profile_group_member_can(profile_id, project_id, org_id))
    WITH CHECK (profile_group_member_can(profile_id, project_id, org_id));
CREATE POLICY group_members_delete ON profile_group_members FOR DELETE
    USING (profile_group_member_can(profile_id, project_id, org_id));
