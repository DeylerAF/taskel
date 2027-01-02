# Permissions of the team

A person of the team has one **profile**, which says what they may do, and one **scope**, which says where. Migration 0019; the rules
are in `server/src/domain/access.rs` and `profiles.rs`, and every service of `server/src/domain/` checks its own. The users of a
client are not part of this: their two roles and their client decide, as always.

## Profiles

Every person of the team sees the tickets, the projects and the tasks of their scope. The rest needs a permission of the profile:

| Permission | What it allows |
|---|---|
| `tickets_work` | create and change tickets, assign them, write internal notes and drafts, add files to those |
| `tickets_reply` | with `tickets_work`: send a reply, a draft, a file or a version to try to the client |
| `tasks_work` | create, change and comment tasks; log, change and delete one's own time |
| `projects_manage` | create and change projects |
| `reports_view` | the reports, and the time of everybody |
| `time_manage` | log, change and delete the time of others |
| `client_accounts` | create, change and invite the users of the clients |
| `clients_manage` | create and change clients |
| `releases_authorize` | authorize the release of a version that a client accepted |
| `team_manage` | the accounts of the team, their profiles and their scopes |
| `integrations_manage` | the agents, the webhooks and the AI models, always from a session |

Five profiles come with Taskel. They never change and cannot be deleted; a copy can.

| | `admin` | `support` | `developer` | `reader` | `member` |
|---|---|---|---|---|---|
| `tickets_work` | ✓ | ✓ | ✓ | | ✓ |
| `tickets_reply` | ✓ | ✓ | | | ✓ |
| `tasks_work` | ✓ | ✓ | ✓ | | ✓ |
| `projects_manage` | ✓ | | ✓ | | ✓ |
| `reports_view` | ✓ | | | ✓ | ✓ |
| `client_accounts` | ✓ | ✓ | | | |
| the others | ✓ | | | | |

`member` is what a member could do before there were profiles: the migration gives it to every member and every agent, and a new member
without a profile gets it. `users.role` stays: `admin` is whoever holds the `admin` profile, and `member` anybody else of the team. The
database keeps the two together (`users_profile_check`).

Somebody without `tickets_reply` writes a public reply as a draft, and somebody who has it sends it. Without `reports_view` or
`time_manage`, a person lists only their own time, and the time figures of `GET /reports/summary` are their own. A running timer can
always be read and stopped by its person.

## Scope

The whole company (`all`), or some clients and projects. A client brings all its tickets, projects and tasks, the ones to come too. A
project brings its own tickets and tasks, and lets the person know the name of its client, but not the rest of the client.

What is outside does not exist for the person: it is in no list, search, count, report, file or history row, its address answers
`not_found`, and naming it in a request is the same `validation` as naming something that does not exist. The rule is in the query
(`access::sees`), so it holds for the REST API, `/mcp` and the tokens alike.

- A new client needs the whole scope; a new project of a limited person needs a client that is wholly in their scope.
- A ticket may not leave the scope of whoever moves it, nor the one of its assignee.
- An assignee, and the person in charge of a project, must see the work and be able to do it. When an access is reduced, what the
  person holds stays assigned until somebody else takes it, as for an account that is turned off.
- Everybody of the team sees the names of the team.
- The `admin` profile, `team_manage` and `integrations_manage` reach the whole company, so they go only with the whole scope.

## Who gives what

Managing the team needs `team_manage`, and:

- nobody gives a profile, or writes one, with a permission they do not have;
- nobody changes, turns off or issues a link for the account of somebody who may do something they may not;
- nobody changes their own access, nor the profile they hold (`conflict`);
- the last active administrator stays one (`conflict`);
- a new role, profile or scope needs a session: a personal token is `forbidden`;
- an agent acts with the `member` permissions, so whoever makes one, changes it or issues its token must hold them too.

A change counts at once, for the sessions and tokens that are already open.

## API

| Route | Body → answer |
|---|---|
| `GET /api/v1/profiles` | → `{items: ProfileDto[], total}`: the ready ones first |
| `POST /api/v1/profiles` | `{name, permissions}` → 201 `ProfileDto` |
| `PATCH /api/v1/profiles/{id}` | `{name?, permissions?}` → `ProfileDto`. A ready profile is `conflict` |
| `DELETE /api/v1/profiles/{id}` | → 204. A profile that somebody holds is `conflict` |
| `POST /api/v1/users`, `PATCH /api/v1/users/{id}` | also take `profile_id` and `scope: {all, clients?, projects?}` for a person of the team |

`GET /auth/me` answers the caller's `permissions` and `scope_all`. `UserDto.access` holds the profile and the scope of a person, and is
`null` for a reader without `team_manage`. The activity rows are `profile.created`, `profile.updated` and `profile.deleted`, read with
`team_manage`; `user.created` and `user.updated` hold the old and the new access under `access`, which the other readers do not get.

## Screens

Settings → Administration → Profiles makes, copies, changes and deletes profiles. The form of an account chooses the profile and the
scope. Each screen leaves out what the person may not do; the server checks it again.
