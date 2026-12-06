-- Projects, tasks, comments, time entries and the MCP call log (milestone M2, docs/milestones/M2-work-and-mcp.md).
-- Forward-only, like every migration. Enumerations are text with a CHECK constraint (SPEC section 3). The four tables of
-- the milestone and mcp_calls are created here, so the later parts of M2 only add code.

create table projects (
  id uuid primary key,
  key text not null unique check (key ~ '^[A-Z][A-Z0-9]{1,9}$'),
  name text not null check (length(btrim(name)) between 1 and 120),
  description text not null default '',
  client_id uuid references clients(id) on delete restrict,      -- null: internal project
  is_archived boolean not null default false,
  next_task_number integer not null default 1,
  created_by uuid references users(id) on delete set null,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now()
);
create index projects_client_id_idx on projects (client_id);

create table tasks (
  id uuid primary key,
  project_id uuid not null references projects(id) on delete restrict,
  number integer not null,
  title text not null check (length(btrim(title)) between 1 and 200),
  description text not null default '' check (length(description) <= 50000),
  status text not null default 'todo'
    check (status in ('backlog','todo','in_progress','in_review','done','canceled')),
  priority text not null default 'medium' check (priority in ('low','medium','high','urgent')),
  kind text not null default 'task' check (kind in ('task','bug','improvement')),
  assignee_id uuid references users(id) on delete set null,
  reporter_id uuid references users(id) on delete set null,
  estimate_minutes integer check (estimate_minutes is null or estimate_minutes between 0 and 600000),
  due_date date,
  completed_at timestamptz,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now(),
  unique (project_id, number)
);
create index tasks_project_status_idx on tasks (project_id, status);
create index tasks_assignee_idx on tasks (assignee_id) where assignee_id is not null;
create index tasks_title_trgm_idx on tasks using gin (title gin_trgm_ops);

create table task_comments (
  id uuid primary key,
  task_id uuid not null references tasks(id) on delete cascade,
  author_id uuid references users(id) on delete set null,
  body text not null check (length(btrim(body)) between 1 and 20000),
  created_at timestamptz not null default now()
);
create index task_comments_task_idx on task_comments (task_id, created_at);

create table time_entries (
  id uuid primary key,
  task_id uuid not null references tasks(id) on delete restrict,
  user_id uuid not null references users(id) on delete restrict,
  started_at timestamptz not null,
  ended_at timestamptz,                        -- null while the timer runs
  work_date date not null,                     -- local date of started_at in `timezone`, frozen at write
  timezone text not null,                      -- the user's zone when the entry was written
  source text not null check (source in ('timer','manual')),
  note text not null default '' check (length(note) <= 2000),
  billable boolean not null default true,
  deleted_at timestamptz,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now(),
  check (ended_at is null or ended_at > started_at),
  check (source = 'timer' or ended_at is not null)
);
create unique index time_entries_one_running_idx on time_entries (user_id)
  where ended_at is null and deleted_at is null;
create index time_entries_user_date_idx on time_entries (user_id, work_date) where deleted_at is null;
create index time_entries_task_idx on time_entries (task_id) where deleted_at is null;

create table mcp_calls (
  id uuid primary key,
  at timestamptz not null default now(),
  user_id uuid references users(id) on delete set null,
  client_label text,
  tool text not null,
  ok boolean not null,
  duration_ms integer not null,
  args jsonb not null default '{}',            -- arguments, long strings cut to 200 characters
  result_chars integer
);
create index mcp_calls_user_idx on mcp_calls (user_id, at desc);
