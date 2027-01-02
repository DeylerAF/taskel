# Webhooks

Taskel tells another application that something changed. An administrator adds the address of the application in
Settings → Administration → Webhooks and chooses what it hears about. This works for any application; it is not tied to one.

## What is sent

One `POST` with a JSON body for each change:

```json
{
  "type": "ticket.status_changed",
  "timestamp": "2026-12-21T10:15:00.123456Z",
  "actor": { "id": "0198…", "kind": "client" },
  "ticket": { "key": "TK-1001", "project": "WEB" },
  "change": { "status": { "from": "waiting_client", "to": "in_progress" } }
}
```

| `type` | When | `change` |
|---|---|---|
| `ticket.created` | A ticket is created | empty |
| `ticket.commented` | A public message is sent, by the client or by staff | `message_id` |
| `ticket.status_changed` | The status changes | `status` |
| `ticket.assigned` | The assignee changes | `assignee_id`, with `from` and `to` |
| `ticket.solution_accepted` | The client says that the version it tried works (`docs/solutions.md`) | `message_id`, `version`, and `release`: `authorized`, `waiting` or `never` |
| `ticket.solution_rejected` | The client says that it is still wrong; its reason is the message of a `ticket.commented` | `message_id`, `version` |
| `ticket.release_authorized` | A person authorizes the release of an accepted version that waited for it | `message_id`, `version`, `release`: `authorized` |
| `task.created` | A task is created | empty |
| `task.updated` | A task changes | `fields` (names), and `status` or `assignee_id` when they changed |
| `task.commented` | Somebody comments on a task | `comment_id` |

- A task event has `task` in place of `ticket`. `project` is `null` for a ticket without one. `actor.id` is `null` for a change that no
  account made.
- **No text that a person wrote is ever sent**: no title, description, message or name. `version` is a commit, a tag or a
  release, which cannot hold a sentence. The application reads the ticket or the task
  with its own token, and gets what that token may see.
- Internal notes and drafts are not reported.
- A webhook marked "An AI reads these changes" gets nothing of a ticket whose client has no AI consent.
- A webhook may name the staff account that the application uses, such as an agent (`docs/agents.md`). What that account does is not sent back, so two applications do not
  answer each other for ever. What is outside the scope of that account is not sent either (`docs/permissions.md`).

## Checking a delivery

Deliveries follow [Standard Webhooks](https://www.standardwebhooks.com), so its libraries check them. Three headers come with the body:

- `webhook-id`: the delivery. It is the same in every attempt: an application that has seen it does nothing.
- `webhook-timestamp`: seconds since 1970, of this attempt. Refuse one that is more than five minutes away.
- `webhook-signature`: `v1,` and the base64 of the HMAC-SHA256 of `<webhook-id>.<webhook-timestamp>.<body>`. The key is the base64 text of
  the secret after `whsec_`.

The secret is shown once, when the webhook is added. To replace it, add another webhook and delete the old one.

## Delivery

- The delivery is written in the transaction of the change: a change that fails is not reported, and one that is saved is not lost.
- The server looks for deliveries every 2 seconds. An attempt has 10 seconds. Any `2xx` accepts the delivery; anything else, a redirect
  included, is a failure. The body of the answer is not read.
- A failed one is tried again after 5 seconds, 5 minutes, 30 minutes, 2 hours, 5 hours, 10 hours and 10 hours more. Then it is `failed`, and
  an administrator can send it again from the page.
- A delivery arrives at least once and may arrive out of order: use `webhook-id` for the first and `timestamp` for the second.
- A webhook that is switched off records no new change. What it still had to send waits until it is on again.
- Finished deliveries are deleted after 30 days.

## Where it may call

A webhook calls public `https` addresses. A name that resolves inside the server's machine or its private networks is refused at each
attempt. To call an application on a private network, or one without TLS, the operator lists its origin in
`TASKEL_WEBHOOK_PRIVATE_ORIGINS`, for example `http://10.0.0.5:8080`. An origin taken off the list is not called again.

## API

For `integrations_manage` with a session (`docs/permissions.md`); everybody else, personal tokens included, gets `forbidden`.

| Method and path | Does |
|---|---|
| `GET /api/v1/admin/webhooks` | Lists the webhooks |
| `POST /api/v1/admin/webhooks` | `{label, url, events, for_ai, account_id?}` → `{webhook, secret}` |
| `PATCH /api/v1/admin/webhooks/{id}` | Changes any of those fields, or `enabled` |
| `DELETE /api/v1/admin/webhooks/{id}` | Deletes it with its deliveries |
| `GET /api/v1/admin/webhooks/{id}/deliveries` | Lists its deliveries, newest first |
| `POST /api/v1/admin/webhooks/{id}/deliveries/{delivery}/resend` | Sends a finished one again; `conflict` while it waits |
