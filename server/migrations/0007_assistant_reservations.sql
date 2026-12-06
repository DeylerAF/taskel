-- Tokens reserved by the model turns that run now, per UTC day (milestone M6, security review). A turn reserves its worst case
-- before its call, and gives back what it does not use when it ends; the budget check counts the reserved tokens as spent.
alter table assistant_usage
  add column reserved_tokens bigint not null default 0 check (reserved_tokens >= 0);
