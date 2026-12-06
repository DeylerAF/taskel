-- Tickets and the client portal (milestone M3, docs/milestones/M3-tickets.md). Forward-only, like every migration.
-- Enumerations are text with a CHECK constraint and map to Rust enums (SPEC section 3). The tables of the whole milestone
-- are created here, so the later parts of M3 only add code. `tasks.ticket_id` links a task to a ticket (M3-B).
--
-- A draft or an internal note is never visible to a client. An attachment hangs on a message through `message_id`; when
-- that message is deleted (a discarded draft) its attachment rows are deleted first, because `set null` would turn them
-- into ticket-level attachments, which clients see.

create sequence ticket_number_seq start 1001;

create table tickets (
  id uuid primary key,
  number integer not null unique default nextval('ticket_number_seq'),     -- shown as TK-1001
  client_id uuid not null references clients(id) on delete restrict,
  project_id uuid references projects(id) on delete set null,
  kind text not null check (kind in ('bug','improvement','question')),
  title text not null check (length(btrim(title)) between 1 and 200),
  description text not null check (length(btrim(description)) between 1 and 50000),
  steps_to_reproduce text not null default '' check (length(steps_to_reproduce) <= 20000),
  expected_behavior text not null default '' check (length(expected_behavior) <= 20000),
  actual_behavior text not null default '' check (length(actual_behavior) <= 20000),
  environment text not null default '' check (length(environment) <= 5000),
  status text not null default 'new'
    check (status in ('new','triaged','in_progress','waiting_client','resolved','closed','rejected')),
  priority text not null default 'medium' check (priority in ('low','medium','high','urgent')),
  reporter_id uuid references users(id) on delete set null,
  assignee_id uuid references users(id) on delete set null,                -- staff
  source text not null default 'form' check (source in ('form','assistant','staff')),
  first_response_at timestamptz,
  resolved_at timestamptz,
  closed_at timestamptz,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now()
);
create index tickets_client_status_idx on tickets (client_id, status);
create index tickets_assignee_idx on tickets (assignee_id) where assignee_id is not null;
create index tickets_project_idx on tickets (project_id) where project_id is not null;
create index tickets_title_trgm_idx on tickets using gin (title gin_trgm_ops);

create table ticket_messages (
  id uuid primary key,
  ticket_id uuid not null references tickets(id) on delete cascade,
  author_id uuid references users(id) on delete set null,
  body text not null check (length(btrim(body)) between 1 and 20000),
  visibility text not null check (visibility in ('public','internal')),
  state text not null default 'sent' check (state in ('draft','sent')),
  drafted_via text check (drafted_via in ('web','desktop','api','mcp')),
  sent_by uuid references users(id) on delete set null,
  sent_at timestamptz,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now(),
  check (visibility = 'public' or state = 'sent'),          -- only public replies can be drafts
  check ((state = 'draft') = (sent_at is null))             -- a message has its send time once it is sent
);
create index ticket_messages_ticket_idx on ticket_messages (ticket_id, created_at);

create table attachments (
  id uuid primary key,
  ticket_id uuid not null references tickets(id) on delete cascade,
  message_id uuid references ticket_messages(id) on delete set null,
  uploader_id uuid references users(id) on delete set null,
  file_name text not null check (length(file_name) between 1 and 255),
  content_type text not null,
  size_bytes bigint not null check (size_bytes between 1 and 10485760),
  storage_key text not null unique,
  created_at timestamptz not null default now()
);
create index attachments_ticket_idx on attachments (ticket_id);
create index attachments_message_idx on attachments (message_id) where message_id is not null;

create table ticket_reads (
  ticket_id uuid not null references tickets(id) on delete cascade,
  user_id uuid not null references users(id) on delete cascade,
  last_read_at timestamptz not null,
  primary key (ticket_id, user_id)
);

alter table tasks add column ticket_id uuid references tickets(id) on delete set null;
create index tasks_ticket_idx on tasks (ticket_id) where ticket_id is not null;
