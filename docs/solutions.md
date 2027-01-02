# Solutions

A public reply may say "this is ready, try it". It names the version to try and, if there is one, the address where to try it. The
client answers with one of two buttons: **It works** or **It is still wrong**. A comment is never an answer, whatever it says.

## Offering one

`POST /api/v1/tickets/{key}/messages` takes `solution: { version, test_url? }` beside `body`, for a public reply only.

- `version` is a commit, a tag or a release: 1 to 64 letters, digits and `. _ + / -`, starting with a letter or a digit. It cannot
  hold a sentence, so it may travel in a webhook.
- `test_url` is an `http` or `https` address of at most 500 characters, with no user or password.
- Whoever may publish to the client offers it at once: anybody in a session whose profile replies to clients, and the agent that holds the ticket. Another
  token writes a draft, which offers nothing until a person sends it (`docs/agents.md`).
- Sent, it moves the ticket to `waiting_client`. On a closed or rejected ticket it is `conflict`.
- Over MCP, `reply_to_ticket` takes `version` and `test_url`.

## Answering it

`POST /api/v1/tickets/{key}/solutions/{message_id}/answer` with `{ verdict: "accepted" }`, or
`{ verdict: "rejected", body }`, where `body` says what is still wrong. It answers the ticket.

- Only the person who reported the ticket and an administrator of its client may answer. Everybody else gets `forbidden`, staff and
  agents included.
- The answer names the message that offered the version. Only the newest version sent, still without an answer, takes one; any other is
  `conflict`. Nobody accepts one version while looking at another.
- `accepted` moves the ticket to `in_progress`: the version is still to be published. The client reads "Accepted, still to be
  published". Once it is published, the team or the agent sets the ticket to `resolved`.
- `rejected` moves the ticket to `in_progress` and writes `body` as the client's public message.
- A comment moves the ticket to `in_progress`, as always, and the version keeps waiting for its answer.
- Either answer makes the ticket unread for everybody else.

## Authorizing its release

When the client accepts, the version gets a `release`, which only the team and its tokens read:

- `authorized`: it may be released now.
- `waiting`: a person authorizes it first, with `POST /api/v1/tickets/{key}/solutions/{message_id}/release`, from a session and with
  `releases_authorize`; anybody else is `forbidden`. It answers the ticket, and `authorized_by_name` says who did it. Only the current
  version, accepted and waiting, takes it; any other is `conflict`.
- `never`: the agent does not release it; a person does.

The setting `releases` of the agent that wrote the message decides (`docs/agents.md`). What a person offered is `authorized` when they
have `releases_authorize`, and `waiting` when they do not. An application that releases reads this and never goes ahead without
`authorized`.

## Reading it

`solution` on a ticket is the version that counts now: the newest one sent, with its `verdict` (null while it waits),
`answered_by_name` and `answered_at`. It is null once the ticket is resolved, closed or rejected: a ticket that is reopened needs a
new version, and an old yes does not count for it. `solution` on a message stays there for good, as the record of what was offered and
answered. A client's ticket also has `can_answer_solution`: whether the reader may answer now.

The activity log keeps `ticket.solution_accepted` and `ticket.solution_rejected`, and webhooks report both with `message_id` and
`version`, the first with `release` too. `ticket.release_authorized` tells of the authorization (`docs/webhooks.md`).
