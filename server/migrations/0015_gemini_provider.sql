-- A third model provider, Google Gemini through its OpenAI-compatible API (milestone M6, "Gemini"; docs/research/gemini-openai-api.md).
-- Forward-only, like every migration: the checks of 0006 that list the providers are replaced by checks that add 'gemini'. The
-- inline checks of 0006 carry PostgreSQL's default names, `<table>_provider_check`.

alter table model_connections drop constraint model_connections_provider_check;
alter table model_connections
  add constraint model_connections_provider_check check (provider in ('meta','anthropic','gemini'));

alter table assistant_sessions drop constraint assistant_sessions_provider_check;
alter table assistant_sessions
  add constraint assistant_sessions_provider_check check (provider in ('meta','anthropic','gemini'));
