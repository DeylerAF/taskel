-- A project description holds at most 50 000 characters, as a task's does (milestone M2, text limits; M2 security review).
-- The list rows and the MCP answers carry descriptions, so the limit holds for every writer, not only for the domain.
-- Forward-only, like every migration.

alter table projects
  add constraint projects_description_length check (length(description) <= 50000);
