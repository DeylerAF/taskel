# Agents

An agent is a staff account that an AI works through, such as the ticket agent of Fragua. It answers clients on the tickets it
holds, and people see it named as an agent. Migrations 0016 and 0020; the rules are in `server/src/domain/agents.rs`, `tickets.rs`,
`ticket_messages.rs` and `ticket_solutions.rs`.

## What an agent is

- A **member** with no password: it never signs in and gets no invitation or reset link. It acts only with the personal token an
  administrator gives it, so every call it makes is AI-facing and keeps the AI consent of the clients (a client without it is
  `conflict`, as for any token).
- It may do what the `member` profile allows (`docs/permissions.md`): tickets, tasks, time, projects, through REST and `/mcp`. Like
  a person, it has a scope: everything, or some clients and projects. What is outside does not exist for it.
- Its address is `agent-<id>@agents.invalid`. `.invalid` is reserved (RFC 2606), so no mail reaches it and no person holds it.
- People see it named as one: `UserDto.agent` holds its autonomy, and a message carries `author_is_agent`, staff and client views
  alike. The portal shows the badge "Agente IA"; the staff screens show "Agente" beside the name and in the assignee choice.

## Publishing to a client

| Caller | Public reply | Sending a draft |
|---|---|---|
| A person in a session whose profile replies to clients (`tickets_reply`) | sent at once, or a draft if asked | yes |
| A person without `tickets_reply` | a draft; asking for `draft: false` is `validation` on `draft` | `forbidden` |
| The agent that holds the ticket (its assignee), with `replies: direct` | sent at once, or a draft if asked | yes |
| Any other token: an agent that does not hold the ticket or has `replies: draft`, a person's personal token, MCP | a draft; asking for `draft: false` is `validation` on `draft` | `forbidden` |

A public reply that names no `draft` is sent when the caller may publish, and is a draft otherwise. `reply_to_ticket` names none, so
its answer says which it was (`state`, `next_step`).

The same rule says who asks the client to try a version (`docs/solutions.md`). The client's answer is never given by an agent.

## Releasing what the client accepted

`releases` says what becomes of a version that the agent offered and the client accepted (`docs/solutions.md`). Taskel releases nothing
itself: it tells the application, which obeys.

| `releases` | The accepted version is |
|---|---|
| `alone` | `authorized` at once. Only somebody with `releases_authorize` may choose it (`validation` on `releases`) |
| `confirm` (the default) | `waiting`, until a person with `releases_authorize` authorizes it on the ticket |
| `never` | `never`: a person releases it outside the agent |

The setting counts when the client accepts. An agent that is off by then releases nothing alone: the version waits. An application with
rules of its own, such as the autonomy of a project in Fragua, keeps them: the stricter of the two wins. The agents that existed before
migration 0020 kept what they did: `direct` and `alone`.

## Taking a ticket

The autonomy of an agent says which tickets it may take for itself. An administrator sets it, and changes it at any time.

| Autonomy | Takes a ticket nobody holds | Works a ticket a person assigns to it |
|---|---|---|
| `delegated` (the default of the form) | no | yes |
| `all` | yes | yes |

Whatever its autonomy, an agent never takes a ticket that someone else holds, and never changes the assignee of a ticket it does not
hold. On a ticket it holds it may hand it to anyone (a person of the team, to escalate) or back to nobody. People assign as before,
agents included. A refusal is `validation` on `assignee_id`.

### The person in charge of a project

A project may name one person in charge (`projects.lead_id`, migration 0018): an active person of the team who sees it and works tickets, never an
agent (`validation` on `lead_id`). Whoever manages projects chooses them when they create or edit the project, and the project's page shows who it
is. An agent that finished with a ticket hands it to them with `update_ticket` and `assignee: "lead"`, without knowing who they are.
A ticket with no project, or a project with nobody in charge, is `validation` on `assignee`. Someone who leaves the team stays named
until another person is chosen, and a ticket is refused for them as for any inactive account.

## Administration

Settings → Administration → Agents, for somebody with `integrations_manage` and everything a member may do, from a session (any other
caller is `forbidden`):

| Route | Body → answer |
|---|---|
| `GET /api/v1/admin/agents` | → `{items: AgentDto[], total}`, ordered by name; `token` is the live token's list entry, never the token |
| `POST /api/v1/admin/agents` | `{name, autonomy, replies?, releases?, scope?, expires_in_days?}` → 201 `{agent, token}`: the token is answered this once |
| `PATCH /api/v1/admin/agents/{id}` | `{name?, autonomy?, replies?, releases?, scope?, is_active?}` → `AgentDto` |
| `POST /api/v1/admin/agents/{id}/token` | `{expires_in_days?}` → 201 `{agent, token}`: a new token; the old one stops at once. An agent that is off is `conflict` |
| `DELETE /api/v1/admin/agents/{id}/token` | → 204: the agent stops acting until it gets a new token |

An agent holds one token at a time: 1 to 365 days, 90 by default. Turning an agent off revokes its token, as it does for a person.
The account endpoints (`PATCH /users/{id}`, `POST /users/{id}/invite`) answer `not_found` for an agent, and `GET /users?agent=false`
lists people only (the accounts page); without the filter agents are listed, so they can be chosen as assignees.

The activity rows `agent.created`, `agent.updated`, `agent.token_issued` and `agent.token_revoked` are read like those of the other
settings: by a session with `integrations_manage` only. Issuing a token also writes `token.created`.

## With webhooks

A webhook that names the agent as its account (`docs/webhooks.md`) does not send back what the agent did, so the agent never answers
itself. It reports nothing outside the scope of the agent either.
