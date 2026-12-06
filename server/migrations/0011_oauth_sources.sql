-- The source of each consent request, kept as a hash (milestone M5, review finding 1): the undecided requests of one client from one source
-- are counted for their own share of the client's limit. Null for a request stored before this migration; it expires within ten minutes.
alter table oauth_requests add column source_hash text check (source_hash is null or char_length(source_hash) = 64);

-- The undecided requests of one client from one source, counted for the share of that source.
create index oauth_requests_pending_source_idx on oauth_requests (client_id, source_hash) where decided_at is null;

-- The undecided requests of one host, counted for the limit per host (milestone M5, review finding 2).
create index oauth_requests_pending_host_idx on oauth_requests (client_host) where decided_at is null;
