# Google Gemini through its OpenAI-compatible API — facts checked on 2026-12-12

Source: Google's page on OpenAI compatibility, https://ai.google.dev/gemini-api/docs/openai, read on 2026-12-12 (no API call was
made). Meta retires `muse-spark-1.3-contributor` and `muse-spark-1.2-contributor` on 2026-12-16, and the owner tests the ticket
assistant with Gemini's free tier instead. This note records only what shaped the design (`docs/milestones/M6-assistant.md`,
"Gemini, a third provider"), and it marks what the page did not say.

## Formats

- Gemini has no endpoint compatible with Anthropic's Messages API. It has its native API and an OpenAI-compatible one.
- Taskel uses the **OpenAI-compatible Chat Completions** endpoint, translated to and from the Messages format of the rest of the
  assistant (`server/src/assistant/chat.rs`). Google labels the compatibility layer **beta** ("Support for the OpenAI libraries is
  still in beta while we extend feature support").
- Base: `https://generativelanguage.googleapis.com/v1beta/openai/`. Key: `Authorization: Bearer <key>`.

## What the page says

- `POST chat/completions`: `stream: true` gives server-sent events in OpenAI's chunk format (`choices[].delta.content`); `tools`
  with `{"type": "function", "function": {name, description, parameters}}` and `tool_choice` (`"auto"` in the example) for function
  calling; `response_format` for structured output.
- `stream_options: {"include_usage": true}` appears in one example, which prints the chunk's usage. The page does not say that a
  stream carries usage without it.
- `GET models` lists the models; the example prints each `id`. The examples name models with bare IDs (`gemini-3.8-flash`).
- `reasoning_effort`: `low`, `medium`, `high`. Reasoning cannot be turned off on Gemini 3 models (or 2.5 Pro).
  `reasoning_effort` and `thinking_level`/`thinking_budget` cannot be used together.
- "Gemini 3 supports OpenAI compatibility for thought signatures in chat completion APIs", with a link to the thinking guide.
- Parameters the page does not list "will be silently ignored by the compatibility layer" (said in the image generation section).
- Free-tier models: `gemini-3.8-flash`, `gemini-3.6-flash`, `gemini-3.5-flash-lite`, `gemini-3.1-flash-lite`. Suggested in the panel:
  `gemini-3.8-flash` (first, for tests with invented data) and `gemini-3.5-flash-lite`.
- **Training.** On the free tier Google uses submitted content to improve its products, like Meta's Contributor tier. Only invented
  or public data goes to it. The tier belongs to the key's Google project, not to the model ID, so Taskel marks every Gemini model as
  one that trains on the content.

## What the page does not say (handled, to be checked live)

- `max_tokens` (or `max_completion_tokens`) is not listed. Taskel sends `max_tokens`, the OpenAI field, which the operator's limit
  needs; per the sentence above an unlisted field would be ignored, not refused.
- The raw shape of the model list is not shown. Taskel reads `data[].id` (OpenAI's shape) and drops a `models/` prefix, the form of
  Google's native API, so either form works.
- The error format is not documented there. Google's API answers an invalid key with `400`, status `INVALID_ARGUMENT` and the reason
  `API_KEY_INVALID`; Taskel reads that as a refused key, and an error body as `{"error": …}` or a list of them.
- Where a thought signature travels in a Chat Completions tool call is not shown on that page. Taskel keeps a tool call's
  `extra_content` as it came and sends it back on the same call.
- Whether a streamed tool call carries `index` and `id`, and whether `finish_reason` is `tool_calls` or `stop` when the model calls a
  function, is not shown. Taskel reads either.
- Whether `parameters` accepts the full JSON Schema of the tool (`"type": ["string", "null"]`, `additionalProperties: false`) is not
  shown. Taskel sends the schema as it is.

The owner's live check (`scripts/assistant-live.sh`, with a Gemini connection and invented data) settles these points.
