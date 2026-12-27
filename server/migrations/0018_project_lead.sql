-- The person in charge of a project (docs/agents.md): who an agent hands a ticket of the project to. Forward-only, like every
-- migration. The domain takes an active person of the team only, never an agent.

alter table projects add column lead_id uuid references users(id) on delete set null;
