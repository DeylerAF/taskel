# Claude API for the ticket assistant — constraints checked on 2026-11-13

There is no official Rust SDK: the server calls the Messages API over HTTP (`reqwest`) and parses the SSE stream
itself. Before writing M6 code, load the `claude-api` skill and read its `curl/examples.md`,
`shared/tool-use-concepts.md` and the "Migrating to Claude Opus 5.5" section of `shared/model-migration.md`: those
are the authority; this file only records what shaped the design.

## Request

- `POST https://api.anthropic.com/v1/messages` with headers `x-api-key`, `anthropic-version: 2026-10-21`,
  `content-type: application/json`, and `anthropic-beta: server-side-fallback-2026-07-01` when `fallbacks` is sent.
- Default model `claude-opus-5-5` (configurable; `claude-sonnet-5-5` and `claude-haiku-5-5` are the cheaper
  options). Use the model ID exactly as written, no date suffix.
- `stream: true`; `max_tokens` sized for thinking plus the reply (16000 is a sane start).
- Thinking is always on for the default model: do not send `thinking: {type: "disabled"}` or `budget_tokens` (400).
  Control depth with `output_config: {"effort": "low"}` (the model's default is `medium`; chat does well at `low`).
- No sampling parameters (`temperature`, `top_p`, `top_k`): they are rejected.
- `fallbacks: "default"` so a safety decline is retried server-side on another model. Not available on Haiku 5.5:
  send it only for models that accept it.

## Tools

- Client tools with JSON Schema, `strict: true` (schema objects need `additionalProperties: false` and `required`).
- `tool_choice` must stay `auto` (or `none`): `any` and `tool` return 400 on the default model. `auto` does not
  guarantee a call, so the loop must cope with a turn that makes none.
- With streaming, set `eager_input_streaming: true` on each client tool, then parse the accumulated
  `input_json_delta` strictly and validate it against the schema before running the tool. On invalid input return a
  `tool_result` with `is_error: true` instead of executing.
- A turn may contain several `tool_use` blocks: run them all and return every `tool_result` in one user message.

## Loop and history

- Loop until `stop_reason` is `end_turn`. Before running tools check `stop_reason`: on `refusal` (see
  `stop_details`) or `max_tokens` do not execute that turn's tool calls.
- **Append-only history.** Thinking blocks are bound to the conversation prefix: store every content block exactly
  as received (thinking blocks with their signatures included) and replay them unchanged. Never edit, reorder or
  drop earlier turns, and never rebuild the top-level `system` prompt or the `tools` array inside one conversation.
  Per-user context goes into the first user message; later context (the client edited the draft by hand) is
  appended to the next user message.
- If a request fails with the "thinking block is bound to a different conversation" 400, strip all thinking blocks
  from the history and retry once.
- Read content blocks by `type`, not by position: a response can start with `thinking` blocks whose text is empty.

## Cost and safety

- Prompt caching: `cache_control: {"type": "ephemeral"}` on the system block (the stable prefix). Keep volatile
  text out of the prefix.
- Limits enforced by the server: messages per user per hour, turns per conversation, attachment size.
- The assistant's tools only read data of the caller's own client and only edit the draft; the ticket is created
  by the user pressing a button, never by the model.

## Model list (the connection test), checked 2026-11-14

Sources: `platform.claude.com/docs/en/api/models/list` (read, the reference page of `GET /v1/models`) and the
`claude-api` skill's model table and its "Models API" note. Used by the connection test of M6-S.

- Request: `GET https://api.anthropic.com/v1/models`, with the header `anthropic-version: 2026-10-21` (the version the
  Messages profile sends too) and the key in `x-api-key`, as the milestone's provider table says. The reference's curl
  example sends `Authorization: Bearer` instead; the server uses `x-api-key` for both requests, so the two stay alike.
- Query parameters: `limit` (1 to 1000, default 20), `after_id` and `before_id` (cursors) and `lifecycle` (up to three of
  `active`, `deprecated`, `retired`; without it the list holds `active` and `deprecated`). The connection test sends
  `limit=100` and reads the first page only: its `has_more` is not followed, because one request is the test.
- Response (200): `{"data":[ModelInfo],"first_id":string|null,"has_more":boolean,"last_id":string|null}`. A `ModelInfo`
  has `type` (always `"model"`), `id`, `display_name`, `created_at` (RFC 3339), `lifecycle` (`active`, `deprecated` or
  `retired`), `deprecated_at`, `retires_at`, `line` (`haiku`, `sonnet`, `opus`, `fable`, `mythos` or null),
  `max_input_tokens`, `max_tokens` and `capabilities`. The newest models come first. The server reads `data[].id` only.
- Training: the reference says nothing about training on API data. The connection test reports `trains_on_content:
  false` for every Anthropic model, as the milestone's rule for Claude says ("Real client data goes to ... Claude").
- Errors: the reference names no error body of its own here; the classification of the test uses the status alone
  (401 and 403 are `invalid_key`, 429 is `rate_limited`, a network failure or a 10 second timeout is `unreachable`, the
  rest is `error`).
- Not checked live: no key exists on this machine. The stand-in answers with the documented shape.
