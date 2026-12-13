-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Cookie values and masked scope are separately client-encrypted. Only a
-- successful current-lease claim returns the former; terminal states erase it.
CREATE TABLE profile_cookie_pending (
    profile_id UUID PRIMARY KEY REFERENCES profiles(id) ON DELETE CASCADE,
    org_id UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    version UUID NOT NULL UNIQUE,
    staged_by UUID NOT NULL REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    binding TEXT NOT NULL CHECK (length(binding)=64),
    key_generation INT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('queued','applying','applied','needs_review','cancelled')),
    cookie_count INT NOT NULL CHECK (cookie_count BETWEEN 1 AND 10000),
    wrapped_dek BYTEA NOT NULL CHECK (octet_length(wrapped_dek)=72),
    summary BYTEA NOT NULL CHECK (octet_length(summary) BETWEEN 41 AND 16777216),
    payload BYTEA CHECK (octet_length(payload) BETWEEN 41 AND 16777216),
    stage_hash BYTEA NOT NULL CHECK (octet_length(stage_hash)=32),
    claim_hash BYTEA,
    claimed_by UUID REFERENCES users(id),
    reason TEXT,
    CHECK ((state IN ('queued','applying')) = (payload IS NOT NULL))
);
ALTER TABLE profile_cookie_pending ENABLE ROW LEVEL SECURITY;
ALTER TABLE profile_cookie_pending FORCE ROW LEVEL SECURITY;
CREATE POLICY org_isolation ON profile_cookie_pending
    USING (user_in_org(org_id) AND EXISTS (
        SELECT 1 FROM profiles p WHERE p.id=profile_cookie_pending.profile_id AND p.org_id=profile_cookie_pending.org_id
    ))
    WITH CHECK (user_in_org(org_id) AND EXISTS (
        SELECT 1 FROM profiles p WHERE p.id=profile_cookie_pending.profile_id AND p.org_id=profile_cookie_pending.org_id
    ));
