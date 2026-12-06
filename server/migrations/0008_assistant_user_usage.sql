-- The tokens of one user on one UTC day, with the reservations of the calls in progress: a user's daily share of the budget (milestone M6,
-- security review). Written in the same transactions as `assistant_usage`.
create table assistant_user_usage (
  user_id uuid not null references users(id) on delete cascade,
  day date not null,
  input_tokens bigint not null default 0 check (input_tokens >= 0),
  output_tokens bigint not null default 0 check (output_tokens >= 0),
  reserved_tokens bigint not null default 0 check (reserved_tokens >= 0),
  updated_at timestamptz not null default now(),
  primary key (user_id, day)
);
