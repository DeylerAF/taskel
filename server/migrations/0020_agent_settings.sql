-- What an agent may do alone (docs/agents.md): how it replies to a client, and whether the version a client accepted is released
-- without a person. Forward-only, like every migration. The agents that exist keep what they did: they reply at once and release alone.

alter table users add column agent_replies text check (agent_replies in ('direct','draft'));
alter table users add column agent_releases text check (agent_releases in ('alone','confirm','never'));
update users set agent_replies = 'direct', agent_releases = 'alone' where agent_autonomy is not null;
alter table users add constraint users_agent_settings_check check (
  (agent_autonomy is null) = (agent_replies is null) and (agent_autonomy is null) = (agent_releases is null));

-- Whether the version may be released, decided when the client accepts it (docs/solutions.md). `authorized_by` is the person who
-- authorized one that waited.
alter table ticket_solutions add column release text check (release in ('authorized','waiting','never'));
alter table ticket_solutions add column authorized_by uuid references users(id) on delete set null;
alter table ticket_solutions add column authorized_at timestamptz;
update ticket_solutions set release = 'authorized' where verdict = 'accepted';
alter table ticket_solutions add constraint ticket_solutions_released_check check (
  (verdict is not null and verdict = 'accepted') = (release is not null)
  and (authorized_at is null or (release is not null and release = 'authorized')));

alter table webhooks drop constraint webhooks_events_check;
alter table webhooks add constraint webhooks_events_check check (cardinality(events) between 1 and 10 and events <@ array[
  'ticket.created','ticket.commented','ticket.status_changed','ticket.assigned',
  'ticket.solution_accepted','ticket.solution_rejected','ticket.release_authorized',
  'task.created','task.updated','task.commented']);
