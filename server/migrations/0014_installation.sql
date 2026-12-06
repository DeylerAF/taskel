-- The identity of this database's installation (milestone M7 review): one random id, written once. The attachments folder is
-- stamped with it, so a folder that another database uses is never swept by this one. One row, like `assistant_settings`.
create table installation (
  singleton boolean primary key default true check (singleton),
  id uuid not null,
  created_at timestamptz not null default now()
);
