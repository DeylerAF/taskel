-- Webhooks: how Taskel tells another application that something changed (docs/webhooks.md). Forward-only, like every migration.
-- A delivery is written in the transaction of the change it reports, so a change that is rolled back reports nothing and a
-- committed one is never lost. The signing secret is sealed like a provider key (server/src/secrets.rs).

create table webhooks (
  id uuid primary key,
  label text not null unique check (length(btrim(label)) between 1 and 80),
  url text not null check (length(url) between 1 and 500),
  secret_ciphertext bytea not null,
  secret_nonce bytea not null check (octet_length(secret_nonce) = 24),
  events text[] not null check (cardinality(events) between 1 and 7 and events <@ array[
    'ticket.created','ticket.commented','ticket.status_changed','ticket.assigned',
    'task.created','task.updated','task.commented']),
  for_ai boolean not null,                                       -- an AI reads it: clients without AI consent are left out
  account_id uuid references users(id) on delete set null,       -- the account the application acts as: its own changes are not sent
  enabled boolean not null default true,
  created_by uuid references users(id) on delete set null,
  updated_by uuid references users(id) on delete set null,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now()
);

create table webhook_deliveries (
  id uuid primary key,                                           -- sent as `webhook-id`, the same in every attempt
  webhook_id uuid not null references webhooks(id) on delete cascade,
  event text not null,
  payload jsonb not null check (jsonb_typeof(payload) = 'object'),
  state text not null default 'pending' check (state in ('pending','delivered','failed')),
  attempts integer not null default 0 check (attempts >= 0),
  next_at timestamptz not null,
  last_status integer,                                           -- the HTTP status of the last answer, when there was one
  last_error text check (last_error in ('status','timeout','unreachable','address_refused','secret_unreadable')),
  last_attempt_at timestamptz,
  created_at timestamptz not null default now()
);
create index webhook_deliveries_due_idx on webhook_deliveries (next_at) where state = 'pending';
create index webhook_deliveries_webhook_idx on webhook_deliveries (webhook_id, created_at desc, id desc);
create index webhook_deliveries_created_idx on webhook_deliveries (created_at) where state <> 'pending';
