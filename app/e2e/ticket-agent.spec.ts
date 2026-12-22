import { expect, test } from './support/test';
import { SEED } from './support/accounts';
import { bearer } from './support/api';
import { seedPassword, uniqueSuffix } from './support/config';
import { acmeBug } from './support/tickets';
import { capture, signIn } from './support/ui';

// Settings → Administration → Agents (docs/agents.md). The agent acts here through the API with its token, as Fragua would; what
// it may assign and publish is tested on the server, every rule allowed and denied. The file sorts after portal.spec.ts, like
// the other specs that file a ticket of Acme, because the portal tests count Acme's seeded tickets.

test('an administrator creates an agent; holding a ticket, it answers the client, who sees it named as an agent', async ({
  page,
  request,
  browser,
}) => {
  const suffix = uniqueSuffix();
  const name = `Agente de tickets ${suffix}`;

  await signIn(page, SEED.admin.email, seedPassword());
  await page.goto('/settings/administration/agents/');
  await page.getByRole('button', { name: 'Crear agente', exact: true }).click();
  const adding = page.getByRole('dialog');
  await adding.getByRole('button', { name: 'Guardar', exact: true }).click();
  await expect(
    adding.getByText('Usa un nombre de 1 a 120 caracteres.', { exact: true }),
  ).toBeVisible();
  await adding.getByLabel('Nombre', { exact: true }).fill(name);
  await adding.getByLabel('Autonomía', { exact: true }).click();
  await page.getByRole('option', { name: 'Toma los tickets libres', exact: true }).click();
  await expect(
    adding.getByText(/^Puede asignarse cualquier ticket sin responsable\./),
  ).toBeVisible();
  await capture(page, '83-admin-agent-form');
  await adding.getByRole('button', { name: 'Guardar', exact: true }).click();
  await expect(page.getByRole('dialog')).toHaveCount(0);

  const tokenField = page.getByLabel('Token del agente', { exact: true });
  await expect(tokenField).toHaveValue(/^qdp_/);
  const token = await tokenField.inputValue();
  const row = page.getByRole('listitem').filter({ hasText: name });
  await expect(row.getByText('Toma los tickets libres', { exact: true })).toBeVisible();
  await capture(page, '84-admin-agents');
  await page.getByRole('button', { name: 'Ya lo he guardado', exact: true }).click();
  await page.reload();
  await expect(row).toBeVisible();
  expect(await page.content()).not.toContain(token);

  // The agent takes a free ticket of Acme, which gave its AI consent, and answers.
  const ticket = await acmeBug(request, `Agente ${suffix}`);
  const me = await request.get('/api/v1/auth/me', { headers: bearer(token) });
  expect(me.status()).toBe(200);
  const agentId = ((await me.json()) as { user: { id: string } }).user.id;
  const taken = await request.patch(`/api/v1/tickets/${ticket.key}`, {
    data: { assignee_id: agentId },
    headers: bearer(token),
  });
  expect(taken.status(), 'the agent takes the ticket').toBe(200);
  const answer = `Ya está corregido ${suffix}.`;
  const posted = await request.post(`/api/v1/tickets/${ticket.key}/messages`, {
    data: { body: answer, visibility: 'public' },
    headers: bearer(token),
  });
  expect(posted.status(), 'the agent publishes').toBe(201);

  await page.goto(`/tickets/view/?id=${ticket.key}`);
  const staffMessage = page.locator('[data-message-kind="reply"]').filter({ hasText: answer });
  await expect(staffMessage.getByText('Agente', { exact: true })).toBeVisible();

  const client = await browser.newPage();
  await signIn(client, SEED.acmeUser.email, seedPassword());
  await client.goto(`/portal/tickets/view/?id=${ticket.key}`);
  const clientMessage = client.getByRole('listitem').filter({ hasText: answer });
  await expect(clientMessage.getByText('Agente IA', { exact: true })).toBeVisible();
  await capture(client, '85-portal-agent-reply');
  await client.close();

  // Revoked, the token stops; turned off, the agent shows so.
  await page.goto('/settings/administration/agents/');
  await row.getByRole('button', { name: 'Revocar token', exact: true }).click();
  await page
    .getByRole('alertdialog')
    .getByRole('button', { name: 'Revocar token', exact: true })
    .click();
  await expect(row.getByText('Sin token: no puede actuar.', { exact: true })).toBeVisible();
  const refused = await request.get('/api/v1/auth/me', { headers: bearer(token) });
  expect(refused.status()).toBe(401);
  await row.getByRole('button', { name: 'Desactivar', exact: true }).click();
  await expect(row.getByText('Inactivo', { exact: true })).toBeVisible();
});

test('a member cannot open the agents', async ({ page }) => {
  await signIn(page, SEED.member.email, seedPassword());
  await page.goto('/settings/administration/agents/');
  await expect(page.getByRole('button', { name: 'Crear agente', exact: true })).toHaveCount(0);
  await expect(page.getByText(/permiso/i).first()).toBeVisible();
});
