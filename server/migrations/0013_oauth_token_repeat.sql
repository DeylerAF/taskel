-- A retired refresh token that comes back inside its grace window is refreshed once; the repeat marks it here (milestone M7
-- review). Its next use is a reuse and revokes the grant, so a copy of the token cannot take the grant over again inside the
-- window. Forward-only like the others.
alter table oauth_tokens add column repeated_at timestamptz;
