# Demonstration: a walk through Taskel

This is the walk that `scripts/gate.sh demo` records (`scripts/demo.sh`, the spec `app/e2e/demo/walk.demo.ts`). It has thirteen
recorded steps, in this order, and a closing section that is not recorded. A person can follow the same steps after the
demonstration data is loaded (see "Before you start"). The screen words in quotes are the texts the interface shows when the
step ends, in Spanish, the default language. The walk checks them: a step whose words are missing fails the gate, and so does a
step of this document that the walk does not run.

The recorded walk lasts about two and a half minutes; a person following it by hand takes longer. The recorded video is one
file, `target/demo/video/taskel-walk.webm`, at 1280 by 800, and every step leaves its screen in `target/demo/screens/`.

## Before you start

- Load the demonstration company into an empty database: `scripts/try-local.sh --demo` runs it on http://localhost:8788 with
  its own database and prints the accounts and their password. The same data comes from `seed --demo`
  (`cargo run -p taskel-server -- seed --demo`, with `TASKEL_DEMO_PASSWORD` set or the generated password printed once).
- The accounts all share the demonstration password. Staff: `jane.doe@demo.test` and `john.doe@demo.test` (administrators),
  `alice.smith@demo.test`, `bob.jones@demo.test` and `carol.white@demo.test` (members). Clients: `dave.miller@initech.test`
  (client administrator of Initech, AI consent on), `grace.wilson@contoso.test` (Contoso Dental, AI consent on)
  and `henry.taylor@northwind.test` (Northwind Logistics, AI consent off).
- Step 1 needs a model provider. The recorded walk answers through the stand-in of the providers that `scripts/demo.sh` starts, and
  its connection carries the stand-in's address, which the server accepts only in that run. To follow the walk by hand, add a real
  provider key in Settings → Administration → AI models; the model then writes its own answers, and the question of step 4 can differ.
- **The by-hand assistant steps (1 and 4) were run once with a real provider**, on 2026-11-15: Meta's
  `muse-spark-1.3-contributor`, with invented text, filled the form in a two-message conversation that ended in a ticket (ROADMAP,
  M6). Every gate still answers through the stand-in, so before a demonstration repeat that check with the provider and the model
  of the day. The model writes its own answers: do not promise their wording, and expect an answer to take between ten seconds and
  a minute.
- Steps 8 to 13 use Claude. The calls of steps 8 and 9 are the ones Claude makes through the MCP endpoint with a personal token; the
  recorded walk makes them with a token it creates for Jane. By hand, ask Claude "what did I do this week?" and "triage the new
  tickets" once Claude is connected (steps 11 to 13).

## 1. Connect the assistant's model

Jane Doe, an administrator, opens Settings → Administration → AI models. She adds the connection "Anthropic de demostración"
with the provider "Anthropic API" and a key, tests it, and picks `claude-haiku-5-5` with the effort "Alto" for the ticket assistant.
The panel sets no address. In the recorded walk the operator gives the connection the stand-in's address through the API, as the
gates do.

Screen: `01-assistant-connected.png`
On screen: `Añadir conexión`, `La usa el asistente`, `El asistente está activo.`

## 2. The team dashboard

Jane opens "Inicio", the staff home. The figures are for this week, all people and all projects: her own hours, the open tasks,
and the tickets by status and by week.

Screen: `02-dashboard.png`
On screen: `Mis horas esta semana`, `Tickets abiertos por estado`

## 3. Start and stop a timer on a task

Jane opens "Mis tareas" and the task "Documentar los límites del asistente", which is hers. The task opens in its sheet. She starts
the timer, lets it run for a few seconds, and stops it. The activity at the foot of the sheet shows both marks.

Screen: `03-task-timer.png`
On screen: `Temporizador iniciado`, `Actividad`

## 4. A client describes a bug to the assistant

Dave Miller, a client administrator of Initech, signs in and opens "Nuevo ticket". He tells the assistant the bug in one
line, "El envío a Canarias se cobra dos veces", which becomes the title. The assistant writes the title and a description into the
form, and its notice says so. Dave then writes the details into the description by hand, answers the assistant's question about
how to reproduce the problem (he has seen it on the phone and on the computer), and writes the steps in the form by hand.

Screen: `04-bug-with-assistant.png`
On screen: `Asistente de tickets`, `El asistente ha escrito: Título, Descripción.`

## 5. The client files the ticket

Dave sends the ticket. The ticket page shows its title and its conversation.

Screen: `05-ticket-filed.png`
On screen: `Conversación`, `El envío a Canarias se cobra dos veces`

## 6. The team answers, with a public reply and an internal note

Alice Smith, a member of the team, signs in and finds the ticket in "Tickets". She publishes a public reply, which the client sees,
and then an internal note, which the client never sees.

Screen: `06-team-answers.png`
On screen: `Respuesta pública`, `Nota interna`

## 7. A task made from the ticket

From the same ticket Alice creates a task in the project "Tienda online", titled "Revisar el cálculo del envío a Canarias". The
task is linked to the ticket, and the ticket becomes "Revisado".

Screen: `07-task-from-ticket.png`
On screen: `Tareas vinculadas`, `Revisar el cálculo del envío a Canarias`

## 8. Claude reads the week through MCP

Jane asks Claude "what did I do this week?". Claude calls the dashboard's summary through the MCP endpoint, with a personal token of
Jane, and gets her hours of the week. Her time page shows the same week, and the recorded walk checks that its total is the figure
Claude read.

Screen: `08-week-time.png`
On screen: `Esta semana`

## 9. Claude triages the new tickets and drafts a reply

Claude searches the new tickets through the MCP endpoint. It moves one of them, a question about cancelling an appointment of
Contoso Dental, to "Revisado" with the low priority and assigns it to Jane. Then it drafts a public reply to Dave's
ticket. The draft is not sent: the activity of the ticket marks what Claude did as "vía Claude".

Screen: `09-claude-triage.png`
On screen: `vía Claude`, `Borrador creado`

## 10. A staff member sends Claude's draft

Jane opens Dave's ticket. The draft written with Claude waits in the conversation until someone sends it. She reads it and sends
it to the client with "Enviar al cliente", and the client sees it on the ticket. Nothing reaches the client before a staff member
sends it.

Screen: `10-draft-sent.png`
On screen: `Conversación y notas`, `Respuesta pública`

## 11. Connect Claude with a sign-in instead of a token

Jane opens Settings → Claude. The page says how Claude connects: with her account, so no token is pasted. Claude Code starts the
connection and opens the approval page of this server in the browser.

Screen: `11-connect-claude.png`
On screen: `Dirección del servidor MCP`, `Claude Code`

## 12. Approve the connection in the app

The approval page names the application, "Claude Code", and the host it came from, and it says that the application is not
verified. Jane sees the access the application asks for and approves it with "Aprobar".

Screen: `12-approve-connection.png`
On screen: `¿Conectar esta aplicación a Taskel?`, `Claude Code`, `Aprobar`, `Rechazar`

## 13. The application is connected

The walk then approves the request. It plays Claude Code: it exchanges the code for a token and calls the endpoint, so the call acts
as Jane. By hand, Claude Code does this itself after the approval, and no token is pasted.
The page of connected applications lists "Claude Code".

Screen: `13-connected-applications.png`
On screen: `Aplicaciones conectadas`, `Claude Code`

## Not recorded: the desktop app

The desktop app is the same web app in a Tauri window, with three additions: it asks for its server address the first time, it keeps
its session token in the operating system's keyring when there is one (and in memory for that run when there is not), and it shows
the running timer in the tray menu. Saved files go to the Downloads folder and the app says where they went. The walk does not record
it, because the desktop window runs only inside the nested compositor of `scripts/desktop-smoke.sh`, which proves those features.
`scripts/gate.sh bundle` builds the Linux package.
