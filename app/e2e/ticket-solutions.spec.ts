import { SEED } from './support/accounts';
import { apiSignIn, bearer } from './support/api';
import { seedPassword, uniqueSuffix } from './support/config';
import { acmeBug } from './support/tickets';
import { expect, test } from './support/test';
import { capture, signIn } from './support/ui';

// Solutions (docs/solutions.md): the team offers a version, and the client answers with a button. Who may offer and who may answer
// is tested on the server, every rule allowed and denied. The file sorts after portal.spec.ts, which counts Acme's seeded tickets.

test('the team offers a version, the client says it is still wrong, and accepts the next one', async ({
  page,
  request,
  browser,
}) => {
  const suffix = uniqueSuffix();
  const ticket = await acmeBug(request, `Solución ${suffix}`);

  await signIn(page, SEED.member.email, seedPassword());
  await page.goto(`/tickets/view/?id=${ticket.key}`);
  await page.getByLabel('Texto', { exact: true }).fill(`Corregido ${suffix}`);
  await page.getByLabel('Es una solución para probar', { exact: true }).check();
  const publish = page.getByRole('button', { name: 'Publicar respuesta', exact: true });
  await expect(publish, 'a solution names its version').toBeDisabled();
  await page.getByLabel('Versión', { exact: true }).fill('la nueva');
  await publish.click();
  await expect(page.getByText(/^Usa de 1 a 64 letras/)).toBeVisible();
  await page.getByLabel('Versión', { exact: true }).fill('v1.0.1');
  await page
    .getByLabel('Enlace de prueba (opcional)', { exact: true })
    .fill('https://test.example.test/');
  await capture(page, '87-solution-composer');
  await publish.click();
  const offered = page.getByRole('region', { name: 'Solución entregada', exact: true });
  await expect(offered.getByText('Pendiente de respuesta', { exact: true })).toBeVisible();

  const client = await browser.newPage();
  await signIn(client, SEED.acmeUser.email, seedPassword());
  await client.goto(`/portal/tickets/view/?id=${ticket.key}`);
  const ready = client.getByRole('region', {
    name: 'Hay una solución lista para probar',
    exact: true,
  });
  await expect(ready.getByText('v1.0.1', { exact: true })).toBeVisible();
  await expect(
    ready.getByRole('link', { name: 'Abrir la versión de prueba', exact: true }),
  ).toHaveAttribute('href', 'https://test.example.test/');
  await capture(client, '88-portal-solution');
  await ready.getByRole('button', { name: 'Sigue mal', exact: true }).click();
  await ready.getByLabel('Qué sigue mal', { exact: true }).fill(`Falla en Safari ${suffix}`);
  await ready.getByRole('button', { name: 'Enviar', exact: true }).click();
  await expect(
    client.getByRole('region', { name: 'Sigue mal: el equipo lo está corrigiendo', exact: true }),
  ).toBeVisible();
  await expect(client.getByText(`Falla en Safari ${suffix}`, { exact: true })).toBeVisible();

  // The next version comes from the API, as an agent would send it.
  const member = await apiSignIn(request, SEED.member.email, seedPassword());
  const posted = await request.post(`/api/v1/tickets/${ticket.key}/messages`, {
    data: { body: 'Otra versión', visibility: 'public', solution: { version: 'v1.0.2' } },
    headers: bearer(member),
  });
  expect(posted.status()).toBe(201);
  await client.reload();
  await expect(ready.getByText('v1.0.2', { exact: true })).toBeVisible();
  await ready.getByRole('button', { name: 'Funciona', exact: true }).click();
  await client
    .getByRole('alertdialog')
    .getByRole('button', { name: 'Sí, funciona', exact: true })
    .click();
  await expect(
    client.getByRole('region', { name: 'Aceptado, falta publicarlo', exact: true }),
  ).toBeVisible();
  await expect(client.getByRole('button', { name: 'Funciona', exact: true })).toHaveCount(0);
  await capture(client, '89-portal-solution-accepted');
  await client.close();

  await page.reload();
  await expect(offered.getByText('Aceptada', { exact: true })).toBeVisible();
  await expect(offered.getByText(/^El cliente la aceptó\./)).toBeVisible();
  await capture(page, '90-solution-accepted');
});
