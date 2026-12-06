-- The sweep of every OAuth authorization deletes the tokens that have run out (`expires_at <= $1 and retired_at is null`). Without an
-- index on the expiry, that deletion scans the whole table (milestone M7-0S, item 5). Forward-only like the others.
create index oauth_tokens_expires_at_idx on oauth_tokens (expires_at);
