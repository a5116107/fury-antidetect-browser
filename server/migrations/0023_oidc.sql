-- Explicit, existing-member OIDC admission. These are authentication tables,
-- like users/sessions: login resolves them before a request identity exists.
-- All management handlers bind the authenticated organization and owner role.
CREATE TABLE org_oidc (
    org_id UUID PRIMARY KEY REFERENCES organizations(id) ON DELETE CASCADE,
    slug TEXT NOT NULL UNIQUE CHECK (slug ~ '^[a-z0-9][a-z0-9-]{2,63}$'),
    label TEXT NOT NULL,
    issuer TEXT NOT NULL,
    client_id TEXT NOT NULL,
    redirect_uri TEXT NOT NULL,
    enabled BOOLEAN NOT NULL DEFAULT FALSE,
    revision UUID NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE oidc_bindings (
    id UUID PRIMARY KEY,
    org_id UUID NOT NULL REFERENCES org_oidc(org_id) ON DELETE CASCADE,
    user_id UUID NOT NULL,
    issuer TEXT NOT NULL,
    subject TEXT NOT NULL CHECK (length(subject) BETWEEN 1 AND 255),
    FOREIGN KEY (org_id, user_id) REFERENCES org_members(org_id, user_id) ON DELETE CASCADE,
    UNIQUE (org_id, issuer, subject),
    UNIQUE (org_id, user_id)
);

-- Null preserves pre-existing password/recovery sessions. SSO is constrained
-- to its actual organization and an absolute IdP expiry, even while idle expiry
-- slides. Removing a binding revokes its sessions and unfinished challenges.
ALTER TABLE sessions ADD COLUMN oidc_binding_id UUID REFERENCES oidc_bindings(id) ON DELETE CASCADE;
ALTER TABLE sessions ADD COLUMN oidc_expires_at TIMESTAMPTZ;
ALTER TABLE sessions ADD COLUMN org_id UUID REFERENCES organizations(id) ON DELETE CASCADE;
ALTER TABLE login_challenges ADD COLUMN oidc_binding_id UUID REFERENCES oidc_bindings(id) ON DELETE CASCADE;
ALTER TABLE login_challenges ADD COLUMN oidc_expires_at TIMESTAMPTZ;
ALTER TABLE login_challenges ADD COLUMN org_id UUID REFERENCES organizations(id) ON DELETE CASCADE;
ALTER TABLE login_challenges ADD COLUMN oidc_revision UUID;
CREATE INDEX ON sessions(oidc_binding_id) WHERE oidc_binding_id IS NOT NULL;

-- A member can belong to several workspaces. An authenticated request selects
-- one; RLS must not widen a pinned SSO session to the user's other memberships.
-- Unbound bootstrap/background calls retain the existing user-only behavior.
CREATE OR REPLACE FUNCTION user_in_org(target_org UUID) RETURNS BOOLEAN
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog, public AS $$
    SELECT (NULLIF(current_setting('app.org_id', TRUE), '') IS NULL
            OR target_org = NULLIF(current_setting('app.org_id', TRUE), '')::UUID)
       AND EXISTS (SELECT 1 FROM org_members m
                   WHERE m.org_id = target_org AND m.user_id = current_app_user())
$$;
