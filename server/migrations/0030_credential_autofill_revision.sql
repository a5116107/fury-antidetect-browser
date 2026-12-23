-- SPDX-License-Identifier: AGPL-3.0-or-later
-- A credential edit retires every previously prepared autofill grant. The
-- server still stores only ciphertext; the revision is an opaque capability
-- version checked before a one-shot token is consumed.
ALTER TABLE credentials
    ADD COLUMN revision UUID NOT NULL DEFAULT gen_random_uuid();

-- Existing rows in this table are historical-only in normal deployments, but
-- keep the migration valid if an operator has inspected or seeded one before
-- upgrading. The zero value is only a migration placeholder; every new token
-- is written with the credential's real revision and the default is removed.
ALTER TABLE autofill_tokens
    ADD COLUMN credential_revision UUID NOT NULL
        DEFAULT '00000000-0000-0000-0000-000000000000';
ALTER TABLE autofill_tokens
    ALTER COLUMN credential_revision DROP DEFAULT;

-- Binding a token to the exact launch lease prevents a token surviving a
-- force-release and being used after the profile is opened again. Existing
-- rows are invalidated by the zero hash and cannot pass the lease comparison.
ALTER TABLE autofill_tokens
    ADD COLUMN lock_hash BYTEA NOT NULL
        DEFAULT decode(repeat('00', 32), 'hex');
ALTER TABLE autofill_tokens
    ALTER COLUMN lock_hash DROP DEFAULT;

-- Logging in again never inherits a grant from an earlier session, even when
-- the user still holds the same launch lease. Historical tokens fail closed.
ALTER TABLE autofill_tokens
    ADD COLUMN session_hash BYTEA NOT NULL
        DEFAULT decode(repeat('00', 32), 'hex');
ALTER TABLE autofill_tokens
    ALTER COLUMN session_hash DROP DEFAULT;

-- A permission check alone cannot distinguish an unchanged grant from one
-- revoked and restored in between requests. Version the actual authority rows,
-- not the launch lease: restored operators may prepare again without restarting
-- their browser. Row-local versions also cover edits from linked access roles
-- and direct shares, including deletion followed by a new grant.
ALTER TABLE org_members
    ADD COLUMN autofill_revision UUID NOT NULL DEFAULT gen_random_uuid();
ALTER TABLE project_grants
    ADD COLUMN autofill_revision UUID NOT NULL DEFAULT gen_random_uuid();
ALTER TABLE profile_grants
    ADD COLUMN autofill_revision UUID NOT NULL DEFAULT gen_random_uuid();

CREATE FUNCTION rotate_autofill_authority_revision() RETURNS trigger
    LANGUAGE plpgsql AS $$
BEGIN
    NEW.autofill_revision := gen_random_uuid();
    RETURN NEW;
END;
$$;

CREATE TRIGGER org_members_autofill_revision
    BEFORE UPDATE OF role ON org_members
    FOR EACH ROW WHEN (OLD.role IS DISTINCT FROM NEW.role)
    EXECUTE FUNCTION rotate_autofill_authority_revision();
CREATE TRIGGER project_grants_autofill_revision
    BEFORE UPDATE OF permissions, expires_at ON project_grants
    FOR EACH ROW WHEN (OLD.permissions IS DISTINCT FROM NEW.permissions
        OR OLD.expires_at IS DISTINCT FROM NEW.expires_at)
    EXECUTE FUNCTION rotate_autofill_authority_revision();
CREATE TRIGGER profile_grants_autofill_revision
    BEFORE UPDATE OF permissions, expires_at ON profile_grants
    FOR EACH ROW WHEN (OLD.permissions IS DISTINCT FROM NEW.permissions
        OR OLD.expires_at IS DISTINCT FROM NEW.expires_at)
    EXECUTE FUNCTION rotate_autofill_authority_revision();

-- The ordered snapshot includes the profile's project and the three authority
-- revisions (absent grants are JSON null). Historical tokens fail closed.
ALTER TABLE autofill_tokens
    ADD COLUMN authority_revision JSONB NOT NULL DEFAULT 'null'::jsonb;
ALTER TABLE autofill_tokens
    ALTER COLUMN authority_revision DROP DEFAULT;

CREATE INDEX ON autofill_tokens (profile_id, issued_to, expires_at)
    WHERE consumed_at IS NULL;
