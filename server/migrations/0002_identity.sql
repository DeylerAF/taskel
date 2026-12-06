-- Identity and organisations (milestone M1, docs/milestones/M1-identity.md). Forward-only, like every migration.
-- Enumerations are text with a CHECK constraint and map to Rust enums (SPEC section 3).

create table clients (
  id uuid primary key,
  name text not null check (length(btrim(name)) between 1 and 120),
  slug citext not null unique check (slug ~ '^[a-z0-9][a-z0-9-]{1,48}$'),
  is_active boolean not null default true,
  ai_enabled boolean not null default false,   -- may this client's ticket text be sent to an AI model
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now()
);

create table users (
  id uuid primary key,
  email citext not null unique,
  name text not null check (length(btrim(name)) between 1 and 120),
  password_hash text,                          -- null until an invite is accepted
  kind text not null check (kind in ('staff','client')),
  role text not null check (role in ('admin','member','client_admin','client_user')),
  client_id uuid references clients(id) on delete restrict,
  locale text not null default 'es' check (locale in ('es','en')),
  timezone text not null default 'America/Costa_Rica',
  is_active boolean not null default true,
  last_login_at timestamptz,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now(),
  check ((kind = 'staff'  and role in ('admin','member')             and client_id is null)
      or (kind = 'client' and role in ('client_admin','client_user') and client_id is not null))
);
create index users_client_id_idx on users (client_id);

create table invites (
  id uuid primary key,
  user_id uuid not null references users(id) on delete cascade,
  token_hash text not null unique,
  purpose text not null check (purpose in ('invite','reset')),
  expires_at timestamptz not null,
  used_at timestamptz,
  created_by uuid references users(id) on delete set null,
  created_at timestamptz not null default now()
);
create index invites_user_id_idx on invites (user_id);

create table sessions (
  id uuid primary key,
  user_id uuid not null references users(id) on delete cascade,
  token_hash text not null unique,
  via text not null check (via in ('web','desktop')),
  user_agent text,
  created_at timestamptz not null default now(),
  last_seen_at timestamptz not null default now(),
  expires_at timestamptz not null,
  revoked_at timestamptz
);
create index sessions_user_id_idx on sessions (user_id);

create table api_tokens (
  id uuid primary key,
  user_id uuid not null references users(id) on delete cascade,
  name text not null check (length(btrim(name)) between 1 and 80),
  token_hash text not null unique,
  token_hint text not null,                    -- last 4 characters, for display only
  last_used_at timestamptz,
  expires_at timestamptz,
  revoked_at timestamptz,
  created_at timestamptz not null default now()
);
create index api_tokens_user_id_idx on api_tokens (user_id);

create table activity (
  id uuid primary key,
  at timestamptz not null default now(),
  actor_id uuid references users(id) on delete set null,
  via text not null check (via in ('web','desktop','api','mcp','assistant','system')),
  client_label text,                           -- e.g. the MCP client name
  entity_type text not null,
  entity_id uuid,
  action text not null,
  data jsonb not null default '{}'
);
create index activity_entity_idx on activity (entity_type, entity_id, at desc);
create index activity_actor_idx on activity (actor_id, at desc);
