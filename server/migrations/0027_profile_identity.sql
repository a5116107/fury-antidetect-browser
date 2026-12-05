-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Additive; rollback is documented with the identity protocol, not data deletion.
ALTER TABLE profiles ADD COLUMN identity_revision BIGINT NOT NULL DEFAULT 0;
CREATE FUNCTION profile_identity_revision() RETURNS TRIGGER LANGUAGE plpgsql
SET search_path=public,pg_temp AS $$
BEGIN
    IF (NEW.name,NEW.notes,NEW.tags,NEW.status,NEW.persona_id,NEW.fp_seed,NEW.timezone,NEW.languages,
        NEW.proxy_id,NEW.project_id,NEW.start_urls,NEW.overrides,NEW.deleted_at)
       IS DISTINCT FROM
       (OLD.name,OLD.notes,OLD.tags,OLD.status,OLD.persona_id,OLD.fp_seed,OLD.timezone,OLD.languages,
        OLD.proxy_id,OLD.project_id,OLD.start_urls,OLD.overrides,OLD.deleted_at) THEN
        NEW.identity_revision := OLD.identity_revision+1;
    ELSE NEW.identity_revision := OLD.identity_revision;
    END IF;
    RETURN NEW;
END; $$;
CREATE TRIGGER profile_identity_revision BEFORE UPDATE ON profiles
    FOR EACH ROW EXECUTE FUNCTION profile_identity_revision();

CREATE TABLE profile_identity_operations (
    id UUID PRIMARY KEY, profile_id UUID NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    org_id UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    actor_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    operation_order BIGINT NOT NULL, record JSONB NOT NULL
);
CREATE INDEX profile_identity_order ON profile_identity_operations(profile_id,actor_id,operation_order,id);
ALTER TABLE profile_identity_operations ENABLE ROW LEVEL SECURITY;
ALTER TABLE profile_identity_operations FORCE ROW LEVEL SECURITY;
CREATE POLICY identity_actor ON profile_identity_operations
    USING (actor_id=current_app_user() AND user_in_org(org_id))
    WITH CHECK (actor_id=current_app_user() AND user_in_org(org_id));

-- Serializes launch-spec construction with identity changes. Identity and normal
-- launch acquire this lock before reading their configuration in one transaction.
CREATE FUNCTION profile_identity_lock(profile UUID) RETURNS VOID LANGUAGE SQL AS $$
    SELECT pg_advisory_xact_lock(hashtextextended(profile::text,217821));
$$;
