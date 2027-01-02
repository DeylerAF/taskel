-- Permissions of the team (docs/permissions.md). Forward-only, like every migration.
-- A person of the team has one profile (what they may do) and a scope (where). `users.role` stays as the kind of account: `admin`
-- is the one that holds the Administrator profile, and the CHECK below keeps the two together. Nobody gains or loses anything here:
-- administrators get the Administrator profile, members and agents the Member profile, and everybody the whole scope.

create table profiles (
  id uuid primary key,
  builtin text unique check (builtin in ('admin','support','developer','reader','member')),  -- null: made by the team
  name citext not null unique check (length(btrim(name::text)) between 1 and 120),
  permissions text[] not null default '{}' check (permissions <@ array[
    'tickets_work','tickets_reply','tasks_work','projects_manage','reports_view','time_manage','client_accounts',
    'clients_manage','releases_authorize','team_manage','integrations_manage']),
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now()
);

insert into profiles (id, builtin, name, permissions) values
  ('00000000-0000-7000-8000-000000000001', 'admin', 'Administrator', array[
    'tickets_work','tickets_reply','tasks_work','projects_manage','reports_view','time_manage','client_accounts',
    'clients_manage','releases_authorize','team_manage','integrations_manage']),
  ('00000000-0000-7000-8000-000000000002', 'support', 'Support',
    array['tickets_work','tickets_reply','tasks_work','client_accounts']),
  ('00000000-0000-7000-8000-000000000003', 'developer', 'Developer',
    array['tickets_work','tasks_work','projects_manage']),
  ('00000000-0000-7000-8000-000000000004', 'reader', 'Read only', array['reports_view']),
  ('00000000-0000-7000-8000-000000000005', 'member', 'Member',
    array['tickets_work','tickets_reply','tasks_work','projects_manage','reports_view']);

alter table users add column profile_id uuid references profiles(id) on delete restrict;
alter table users add column scope_all boolean not null default true;
update users set profile_id = case role
  when 'admin' then '00000000-0000-7000-8000-000000000001'::uuid
  else '00000000-0000-7000-8000-000000000005'::uuid end
where kind = 'staff';
alter table users add constraint users_profile_check check (
  (kind = 'client' and profile_id is null and scope_all)
  or (kind = 'staff' and profile_id is not null
      and (role = 'admin') = (profile_id = '00000000-0000-7000-8000-000000000001')
      and (role <> 'admin' or scope_all)));
create index users_profile_id_idx on users (profile_id);

-- What a person whose scope is not the whole company sees: every ticket, project and task of these clients, and these projects.
create table staff_scope_clients (
  user_id uuid not null references users(id) on delete cascade,
  client_id uuid not null references clients(id) on delete cascade,
  primary key (user_id, client_id)
);
create index staff_scope_clients_client_idx on staff_scope_clients (client_id);
create table staff_scope_projects (
  user_id uuid not null references users(id) on delete cascade,
  project_id uuid not null references projects(id) on delete cascade,
  primary key (user_id, project_id)
);
create index staff_scope_projects_project_idx on staff_scope_projects (project_id);

-- True when the scope of `person` holds something of `client` (null: internal) in `project` (null: none).
create function staff_sees(person uuid, client uuid, project uuid) returns boolean
language sql stable parallel safe as $$
  select exists (select 1 from users u where u.id = person and u.kind = 'staff' and u.scope_all)
      or exists (select 1 from staff_scope_clients s where s.user_id = person and s.client_id = client)
      or exists (select 1 from staff_scope_projects s where s.user_id = person and s.project_id = project)
$$;

-- True when `person` may know the client: the whole client is in the scope, or one of its projects is.
create function staff_sees_client(person uuid, client uuid) returns boolean
language sql stable parallel safe as $$
  select staff_sees(person, client, null)
      or exists (select 1 from staff_scope_projects s join projects p on p.id = s.project_id
                 where s.user_id = person and p.client_id = client)
$$;

-- True when the profile of `person` holds `permission`.
create function staff_may(person uuid, permission text) returns boolean
language sql stable parallel safe as $$
  select exists (select 1 from users u join profiles p on p.id = u.profile_id
                 where u.id = person and u.kind = 'staff' and permission = any (p.permissions))
$$;
