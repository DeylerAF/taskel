import type { APIRequestContext } from '@playwright/test';
import { expect } from '@playwright/test';
import type { ClientTicketDetailDto } from '../../src/types/api';
import { SEED } from './accounts';
import { apiSignIn, bearer } from './api';
import { seedPassword } from './config';

// Fixtures of the ticket screens: a ticket that a client files, and the replies that staff write, both through the API, so a
// test starts from data of its own (docs/milestones/M4-dashboard.md, Carried over from M3).

/** A bug that a client of Acme files through the API, as the client makes it (`POST /api/v1/tickets`, 201). */
export async function acmeBug(
  request: APIRequestContext,
  title: string,
): Promise<ClientTicketDetailDto> {
  const acme = await apiSignIn(request, SEED.acmeUser.email, seedPassword());
  const response = await request.post('/api/v1/tickets', {
    data: { kind: 'bug', title, description: `Filed for the staff screens: ${title}.` },
    headers: bearer(acme),
  });
  expect(response.status(), `file the ticket ${title}`).toBe(201);
  return (await response.json()) as ClientTicketDetailDto;
}

/** Public replies of the staff member, written through the API: `Respuesta 1 …` up to `Respuesta <count> …`. */
export async function staffReplies(
  request: APIRequestContext,
  key: string,
  count: number,
  suffix: string,
): Promise<void> {
  const member = await apiSignIn(request, SEED.member.email, seedPassword());
  for (let index = 1; index <= count; index += 1) {
    const posted = await request.post(`/api/v1/tickets/${key}/messages`, {
      data: { body: `Respuesta ${index} ${suffix}`, visibility: 'public' },
      headers: bearer(member),
    });
    expect(posted.status(), `reply ${index}`).toBe(201);
  }
}
