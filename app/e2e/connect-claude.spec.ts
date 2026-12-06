import { expect, test } from './support/test';
import { SEED } from './support/accounts';
import { baseUrl, seedPassword, uniqueSuffix } from './support/config';
import { callTool } from './support/mcp';
import { capture, mainNavigation, signIn } from './support/ui';

// "Connect Claude" on the token page (docs/milestones/M2-work-and-mcp.md, App and Tests): the address, the Claude Code command
// and the `.mcp.json` snippet are on the screen, the token fills them once it is created, and the address of the command is
// the endpoint that answers the token.

/** The User-Agent of the check call, which the endpoint logs as the client label. */
const CHECK_AGENT = 'taskel-e2e-claude/1.0';

test('the Connect Claude section shows the command, and the token fills it once it is created', async ({
  page,
  context,
  request,
}) => {
  const address = `${baseUrl()}/mcp`;
  const commandWith = (secret: string) =>
    `claude mcp add --transport http taskel ${address} --header "Authorization: Bearer ${secret}"`;
  await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin: baseUrl() });

  await signIn(page, SEED.admin.email, seedPassword());
  await mainNavigation(page).getByRole('link', { name: 'Ajustes', exact: true }).click();
  await page.getByRole('link', { name: 'Tokens personales', exact: true }).click();
  await expect(page).toHaveURL(/\/settings\/tokens\/$/);

  // Before a token exists: the address and the command show the placeholder.
  await expect(page.getByText('Conectar Claude', { exact: true })).toBeVisible();
  await expect(page.locator('#claude-mcp-address')).toHaveValue(address);
  const command = page.locator('pre').filter({ hasText: 'claude mcp add' }).locator('code');
  const snippet = page.locator('pre').filter({ hasText: '"mcpServers"' }).locator('code');
  await expect(command).toHaveText(commandWith('<token>'));
  await expect(snippet).toContainText(`"url": "${address}"`);
  await expect(snippet).toContainText('"Authorization": "Bearer <token>"');

  // The copy button puts the command on the clipboard as it is shown.
  await page.getByRole('button', { name: 'Copiar comando', exact: true }).click();
  await expect(page.getByText('Copiado al portapapeles.', { exact: true })).toBeVisible();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(commandWith('<token>'));

  // A token created here fills the command and the snippet, and the page says so.
  const name = `Claude ${uniqueSuffix()}`;
  await page.getByLabel('Nombre', { exact: true }).fill(name);
  await page.getByLabel('Caduca en (días)').fill('30');
  await page.getByRole('button', { name: 'Crear token', exact: true }).click();
  const shown = page.getByLabel('Copia tu token ahora', { exact: true });
  await expect(shown).toBeVisible();
  const token = await shown.inputValue();
  expect(token.startsWith('qdp_')).toBe(true);
  await expect(command).toHaveText(commandWith(token));
  await expect(snippet).toContainText(`"Authorization": "Bearer ${token}"`);
  await expect(page.getByText('Los comandos llevan el token que acabas de crear.')).toBeVisible();
  await capture(page, '26-connect-claude');

  // The address of the command is the MCP endpoint: the token answers there, as Claude would ask it.
  const me = await callTool(request, address, token, 'get_me', {}, CHECK_AGENT);
  expect(JSON.stringify(me)).toContain(SEED.admin.email);

  // Once the token is saved, the placeholder comes back.
  await page.getByRole('button', { name: 'Ya lo he guardado', exact: true }).click();
  await expect(shown).toHaveCount(0);
  await expect(command).toHaveText(commandWith('<token>'));
  await expect(snippet).toContainText('"Authorization": "Bearer <token>"');
});
