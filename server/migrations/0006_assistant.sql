-- The ticket assistant and its model connections (milestone M6-S, docs/milestones/M6-assistant.md). Forward-only, like every
-- migration. The tables of the whole milestone are created here, so the later parts of M6 only add code. A provider key is
-- never stored in plain text: `api_key_ciphertext` and `api_key_nonce` are sealed with XChaCha20-Poly1305 (server/src/secrets.rs),
-- and `key_hint` holds only its last four characters, for display.

create table model_connections (
  id uuid primary key,
  label text not null unique check (length(btrim(label)) between 1 and 80),
  provider text not null check (provider in ('meta','anthropic')),
  api_key_ciphertext bytea not null,
  api_key_nonce bytea not null check (octet_length(api_key_nonce) = 24),
  key_hint text not null check (length(key_hint) between 1 and 4),
  key_set_at timestamptz not null,
  base_url text check (base_url is null or length(base_url) <= 300),   -- an origin only; set only when the server allows it
  last_test_result text check (last_test_result in ('ok','invalid_key','rate_limited','unreachable','error')),
  last_tested_at timestamptz,
  created_by uuid references users(id) on delete set null,
  updated_by uuid references users(id) on delete set null,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now(),
  check ((last_test_result is null) = (last_tested_at is null))
);

-- The settings of the whole installation: one row. A null connection means the assistant is off.
create table assistant_settings (
  id smallint primary key default 1 check (id = 1),
  connection_id uuid references model_connections(id) on delete restrict,
  model text not null default '' check (length(model) <= 120),
  effort text not null default 'low' check (effort in ('low','medium','high','xhigh','max')),
  allow_training boolean not null default false,
  updated_by uuid references users(id) on delete set null,
  updated_at timestamptz not null default now()
);
insert into assistant_settings (id) values (1);
create index assistant_settings_connection_idx on assistant_settings (connection_id) where connection_id is not null;

-- One conversation with the assistant. Its provider, model and connection are fixed when it opens (a later change of the
-- settings reaches only the sessions that open after it). `ticket_id` names the ticket made from it.
create table assistant_sessions (
  id uuid primary key,
  user_id uuid not null references users(id) on delete cascade,
  client_id uuid not null references clients(id) on delete restrict,
  status text not null default 'open' check (status in ('open','submitted','closed')),
  draft jsonb not null default '{}' check (jsonb_typeof(draft) = 'object'),
  connection_id uuid references model_connections(id) on delete set null,
  provider text not null check (provider in ('meta','anthropic')),
  model text not null check (length(model) between 1 and 120),
  language text not null check (language in ('es','en')),
  user_messages integer not null default 0 check (user_messages >= 0),
  input_tokens bigint not null default 0 check (input_tokens >= 0),
  output_tokens bigint not null default 0 check (output_tokens >= 0),
  ticket_id uuid references tickets(id) on delete set null,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now(),
  check ((status = 'submitted') = (ticket_id is not null))
);
create index assistant_sessions_user_idx on assistant_sessions (user_id, updated_at desc);
create index assistant_sessions_connection_idx on assistant_sessions (connection_id) where connection_id is not null;
create index assistant_sessions_ticket_idx on assistant_sessions (ticket_id) where ticket_id is not null;

-- Every content block of the conversation, in order, exactly as it was sent or received (reasoning blocks included).
create table assistant_messages (
  id uuid primary key,
  session_id uuid not null references assistant_sessions(id) on delete cascade,
  seq integer not null check (seq >= 1),
  role text not null check (role in ('user','assistant')),
  content jsonb not null check (jsonb_typeof(content) = 'array'),
  token_usage jsonb check (token_usage is null or jsonb_typeof(token_usage) = 'object'),
  created_at timestamptz not null default now(),
  unique (session_id, seq)
);

-- The tokens of the whole server, one row per UTC day. The daily budget is read from here.
create table assistant_usage (
  day date primary key,
  input_tokens bigint not null default 0 check (input_tokens >= 0),
  output_tokens bigint not null default 0 check (output_tokens >= 0),
  updated_at timestamptz not null default now()
);
