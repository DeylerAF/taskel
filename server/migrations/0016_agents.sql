-- Agents: staff accounts that an AI works through (docs/agents.md). Forward-only, like every migration.
-- An agent is a member with no password: it acts only by the personal token an administrator gives it, and never signs in.
-- Its autonomy says which tickets it may take for itself: `all` takes any ticket that nobody holds, `delegated` only works the
-- tickets a person assigns to it. It publishes to a client only on a ticket it holds.

alter table users add column agent_autonomy text check (agent_autonomy in ('all','delegated'));
alter table users add constraint users_agent_check
  check (agent_autonomy is null or (kind = 'staff' and role = 'member' and password_hash is null));
