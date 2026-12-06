# Meta Model API — facts checked on 2026-11-14

Source: `dev.meta.ai/docs` (overview, quickstart, pricing-rate-limits, protocols, protocols/messages), read on
2026-11-14. The owner tests the ticket assistant with Meta's Contributor mode instead of an Anthropic key. Before
writing code, read the pages named here: this note records only what shaped the design, and it marks what the
pages did not say.

## Formats

- Three formats over the same models, key and prices: Responses (`POST https://api.meta.ai/v1/responses`, Meta's
  recommended default), Chat Completions (`POST https://api.meta.ai/v1/chat/completions`) and Messages
  (`POST https://api.meta.ai/v1/messages`, compatible with Anthropic's Messages API; token counting at
  `/v1/messages/count_tokens`).
- Taskel uses the **Messages** format. The assistant was designed around it, so Claude and Muse Spark share
  one client and one stored history.
- Key: `Authorization: Bearer <key>`. The pages do not mention `x-api-key` or `anthropic-version`.

## Messages format: what the page says

- Required: `model`, `messages`, `max_tokens`. `system` is a string or text blocks.
- Tools: kind `custom` with `input_schema`, `description` and `strict`. `tool_choice` is `auto`, `any` or `none`;
  naming a tool is a 400. `disable_parallel_tool_use` exists.
- `output_config.effort`: `low`, `medium`, `high`, `xhigh`. Reasoning cannot be turned off (`thinking` of type
  `disabled` is a 400). Reasoning comes back as `thinking` and `redacted_thinking` blocks, and assistant turns
  accept them back; resending them keeps the reasoning chain.
- Streaming: `stream: true`, server-sent events `message_start`, `content_block_start`, `content_block_delta`,
  `content_block_stop`, `message_delta`, `message_stop`.
- `stop_reason`: `end_turn`, `tool_use`, `max_tokens`, `refusal`.
- Usage: `input_tokens`, `output_tokens`, `cache_read_input_tokens`, `output_tokens_details.thinking_tokens`.
- Rejected with 400: `stop_sequences`, `top_k`, `container`, `inference_geo` and **any unknown top-level field**,
  so Anthropic's `fallbacks` must never be sent. `temperature` is limited to 0..1.
- Stateless: the client resends the history.
- Not stated on that page. Check `/docs/api-reference/messages/create-message`, `/docs/tool-calling`,
  `/docs/reasoning`, `/docs/prompt-caching` and `/docs/error-handling` for: how tool input is streamed, whether
  `cache_control` is accepted, whether thinking blocks carry signatures, the error body, and whether the
  `-contributor` IDs are served on this endpoint (the page shows only `muse-spark-1.3`). Settle the last point with
  one real call when a key exists. If they are not served there, that profile uses Chat Completions or Responses,
  and the decision is recorded in the milestone file.

## Models, prices (USD per million tokens) and limits

| Model ID | Mode | Input | Cached input | Output | Requests / tokens per minute |
|---|---|---|---|---|---|
| `muse-spark-1.3-contributor`, `muse-spark-1.2-contributor` | Contributor | 0.10 | 0.002 | 0.20 | 150 / 3,000,000 |
| `muse-spark-1.3`, `muse-spark-1.2`, `muse-spark-1.1` | Standard | 1.25 | 0.15 | 4.25 | 3,000 / 4,000,000 |
| `muse-ember-1.0` | Standard | 0.10 (0.30 above 200K input tokens) | 0.004 | 0.50 | 3,000 / 4,000,000 |
| `muse-wonder-1.0` | Standard | 4.00 | 0.20 | 20.00 | 3,000 / 4,000,000 |

Limits count per team and per model.

## Contributor mode

- It is selected by the model ID. In exchange for the price Meta gets "permission to use your content to train
  future Meta models": the prompts, files and context sent, and the answers returned. In Standard mode the content
  is not used for training.
- The page gives no retention period and says nothing about human review or personal data.
- Consequence for Taskel: Contributor models are for tests with invented data. Real client tickets go to a
  Standard model (`muse-ember-1.0` costs about the same) or to Claude.

## Model list (the connection test), checked 2026-11-14

Sources: `dev.meta.ai/docs/api-reference/models/list-models` (read), `dev.meta.ai/docs/api-reference/models/schemas`
(read; the schema page that the list page names). Used by the connection test of M6-S (`POST /admin/model-connections/{id}/test`).

- Request: `GET https://api.meta.ai/v1/models` (the page's base is `https://api.meta.ai/v1`, its path is `/models`). Header
  `Authorization: Bearer <key>`. One optional query parameter, `client` (a client-specific catalog view); the server does
  not send it. The list is not paginated as far as the pages say; no `limit`, `after` or `before` parameter exists.
- Response (200, `application/json`), from the schemas page: `{"object":"list","data":[Model]}`, where `object` is always
  `"list"`. A `Model` has `id` (string, required), `object` (always `"model"`), `created` (integer, Unix seconds, required),
  `owned_by` (string, required) and `metadata` (object, optional, only with a recognised `client` query value).
- Not on the pages: any field that gives the mode (Standard or Contributor), a price, a context window or a training
  tier. The page's error handling is not reproduced here: only `200` is documented. The only signal of a training tier is
  the `-contributor` suffix of the ID, as the Messages section above says; the connection test derives `trains_on_content`
  from that suffix.
- Not checked live: no key exists on this machine, so the response was never seen from the real endpoint. The stand-in
  (`server/standin`) answers with the documented shape, and the server reads only `data[].id`.
- The examples on the page read the key from `MODEL_API_KEY`; that is only the example's variable name.

## Live check, 2026-11-15

The first run against Meta's real API, with the owner's key entered in the administration panel of a local trial
(`pnpm try`) and invented text only. It settles what the pages left open:

- **The Contributor IDs are served on the Messages endpoint.** `muse-spark-1.3-contributor` at
  `https://api.meta.ai/v1/messages` answered a two-message conversation of the ticket assistant, effort `medium`.
- **The model list** (`GET /v1/models`) accepted the key: the panel's "Test" answered that the key was accepted.
- **Tool calls and streaming** work as the Messages format describes: the model called `update_ticket_draft` three
  times across the conversation, text arrived as it was written, and each call's input parsed and validated.
- **Reasoning** comes back as `redacted_thinking` blocks (no readable summary was sent). The server stored them and
  sent them back unchanged in the later requests of the conversation, and Meta accepted them.
- **Time and cost**: the first message took about 50 seconds (three model turns, two of them with a tool call) and
  the second under 30 seconds (two turns). The whole conversation used 23,048 input and 5,642 output tokens, about
  a third of a US cent at the Contributor prices above. Effort `low` was measured the same day, in the bullet below.
- **Effort `low`** (a run of two messages, the same day). The first tool call of the first message held the text `"null"` in
  the fields it meant to leave as they were: `"project": "null"` and `"environment": "null"`, next to a good title,
  description, steps, expected and actual behaviour. The server refused the whole call (`Nothing changed. project: Choose an
  active project of this client.`), so nothing was written, and the model answered as if the form were filled. At effort
  `medium` the model had sent JSON `null`. The first message was answered in about 18 seconds (the first text after 12
  seconds) and the second in about 9 seconds; at effort `medium` they took about 50 and under 30 seconds. The two messages
  used 9,314 input and 1,916 output tokens. The fix is in `docs/milestones/M6-assistant.md`, "Live check, 2026-11-15": JSON
  `null` and the text `null` both leave a field, and a call is applied field by field.
- **After the fix** (effort `low`, the same two invented messages, through the API). The model still sends
  the text `"null"` in the fields it leaves alone (`kind`, `priority`, `project` and `environment` in the first call; seven
  fields in the second), so the server-side rule is what matters, not the tool description. Each message took one tool
  call and nothing was refused: the first message filled the title, description, expected and actual behaviour (first
  text after 10.5 seconds, end at 16.1), and the second the project and the environment (first text after 3.2 seconds,
  end at 6.4). The two messages used 10,279 input and 1,602 output tokens.
- Not checked: the Standard models (`muse-ember-1.0`, `muse-spark-1.3`), a refusal, the 429 and 5xx retries against
  the real service, and whether cached input is billed at the cached price.
