-- OAuth 2.1 for the Claude connectors (milestone M5, docs/milestones/M5-oauth.md). Every table of the milestone is created here,
-- so the migration is forward-only like the others: the consent requests and codes of M5-A, the grants and tokens of M5-B.
-- Opaque values are never stored: a request id, a code and a token are kept as their SHA-256 in hex (`auth::tokens::hash`).

-- A consent request of GET /oauth/authorize. It lives 10 minutes. A staff member decides it once (approved or denied), and a
-- decided or expired request answers `not_found` on the consent page.
create table oauth_requests (
  id uuid primary key,
  request_hash text not null unique,              -- SHA-256 of the request id, which the consent page address carries
  client_id text not null check (char_length(client_id) between 1 and 2048),
  client_host text not null,                      -- the host of the client_id URL: the first fact the consent page shows
  client_name text check (client_name is null or char_length(client_name) <= 200),  -- self-asserted; shown as not verified
  redirect_uri text not null check (char_length(redirect_uri) between 1 and 2048),   -- as the request sent it, character for character
  redirect_host text not null,
  redirect_loopback boolean not null,
  scopes text[] not null check (cardinality(scopes) between 1 and 2),
  code_challenge text not null check (char_length(code_challenge) = 43),           -- PKCE S256 (RFC 7636)
  state text check (state is null or char_length(state) <= 512),                    -- the client's own value, returned unchanged
  created_at timestamptz not null default now(),
  expires_at timestamptz not null,
  decided_at timestamptz,
  decision text check (decision in ('approved', 'denied')),
  check ((decided_at is null) = (decision is null))
);
create index oauth_requests_expires_at_idx on oauth_requests (expires_at);

-- A consent that a staff member approved: a connected application. It ends 90 days after its consent at the latest, or when it is
-- revoked. The limit of live grants per person counts the rows with neither (`revoked_at is null`, not expired).
create table oauth_grants (
  id uuid primary key,
  user_id uuid not null references users(id) on delete cascade,
  client_id text not null check (char_length(client_id) between 1 and 2048),
  client_host text not null,
  client_name text check (client_name is null or char_length(client_name) <= 200),
  scopes text[] not null check (cardinality(scopes) between 1 and 2),
  created_at timestamptz not null default now(),
  last_used_at timestamptz,
  expires_at timestamptz not null,
  revoked_at timestamptz
);
create index oauth_grants_user_id_idx on oauth_grants (user_id);

-- An authorization code of an approved request. It lives 60 seconds and is used once (`used_at`).
create table oauth_codes (
  id uuid primary key,
  code_hash text not null unique,                 -- SHA-256 of the code the client receives in its redirect
  grant_id uuid not null references oauth_grants(id) on delete cascade,
  client_id text not null check (char_length(client_id) between 1 and 2048),
  redirect_uri text not null check (char_length(redirect_uri) between 1 and 2048),
  code_challenge text not null check (char_length(code_challenge) = 43),
  created_at timestamptz not null default now(),
  expires_at timestamptz not null,
  used_at timestamptz
);
create index oauth_codes_grant_id_idx on oauth_codes (grant_id);
create index oauth_codes_expires_at_idx on oauth_codes (expires_at);

-- The access and refresh tokens of a grant (M5-B). A refresh token is retired when it is used, and a new one takes its place.
create table oauth_tokens (
  id uuid primary key,
  token_hash text not null unique,
  grant_id uuid not null references oauth_grants(id) on delete cascade,
  kind text not null check (kind in ('access', 'refresh')),
  created_at timestamptz not null default now(),
  expires_at timestamptz not null,
  retired_at timestamptz
);
create index oauth_tokens_grant_id_idx on oauth_tokens (grant_id);
