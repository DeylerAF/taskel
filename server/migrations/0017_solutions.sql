-- Solutions: a public reply that says "this is ready, try it", names the version to try, and waits for the client's answer
-- (docs/solutions.md). Forward-only, like every migration.

create table ticket_solutions (
  message_id uuid primary key references ticket_messages(id) on delete cascade,
  version text not null check (version ~ '^[A-Za-z0-9][A-Za-z0-9._+/-]{0,63}$'),   -- a commit, a tag or a release: never a sentence
  test_url text check (length(test_url) between 1 and 500),
  verdict text check (verdict in ('accepted','rejected')),
  answered_by uuid references users(id) on delete set null,
  answered_at timestamptz,
  settled_at timestamptz,              -- the ticket was resolved, closed or rejected after it: it is no longer the current solution
  check ((verdict is null) = (answered_at is null))
);

alter table webhooks drop constraint webhooks_events_check;
alter table webhooks add constraint webhooks_events_check check (cardinality(events) between 1 and 9 and events <@ array[
  'ticket.created','ticket.commented','ticket.status_changed','ticket.assigned',
  'ticket.solution_accepted','ticket.solution_rejected',
  'task.created','task.updated','task.commented']);
