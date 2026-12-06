-- OAuth review fixes of milestone M5 (docs/milestones/M5-oauth.md, section "M5 reviews"). Forward-only like the others.

-- A consent request belongs to the browser that started it. GET /oauth/authorize sets a random value in an HttpOnly cookie, and the
-- server keeps only its SHA-256 here; the consent endpoints answer `not_found` without the matching cookie. Null only for a request
-- stored before this migration, which can no longer be approved (it expires within ten minutes).
alter table oauth_requests add column binding_hash text check (binding_hash is null or char_length(binding_hash) = 64);

-- The undecided requests of one client, counted for the limit per client (milestone M5, limits).
create index oauth_requests_pending_client_id_idx on oauth_requests (client_id) where decided_at is null;
