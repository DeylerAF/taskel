import type { APIRequestContext, Page } from '@playwright/test';
import { expect } from '@playwright/test';
import type {
  AssistantSettingsDto,
  ModelConnectionDto,
  ModelConnectionList,
  ModelProvider,
  TicketDetailDto,
  UpdateAssistantSettings,
} from '../../src/types/api';
import { apiCreateModelConnection, bearer } from './api';
import { standInUrl } from './config';

// Helpers of the ticket assistant's flows (docs/milestones/M6-assistant.md, M6-C). The model providers are the stand-in that
// `scripts/e2e.sh` runs: a connection points at its address, and its key says what the stand-in does (a key with `invalid`
// is refused, one with `limited` is rate limited, one with `broken` fails, any other is accepted). No flow calls a provider.

/** A connection of the stand-in, created through the API with the stand-in's address (the server allows it in the gates only). */
export function apiStandInConnection(
  request: APIRequestContext,
  adminToken: string,
  provider: ModelProvider,
  label: string,
  key: string,
): Promise<ModelConnectionDto> {
  return apiCreateModelConnection(request, adminToken, {
    label,
    provider,
    api_key: key,
    base_url: standInUrl(),
  });
}

/** Sets a connection's address through the API. The panel does not set addresses; the gates' operator does it this way. */
export async function apiSetConnectionAddress(
  request: APIRequestContext,
  adminToken: string,
  id: string,
  baseUrl: string,
): Promise<void> {
  const response = await request.patch(`/api/v1/admin/model-connections/${id}`, {
    data: { base_url: baseUrl },
    headers: bearer(adminToken),
  });
  expect(response.status(), 'set the address of the connection').toBe(200);
}

/** The connection with exactly this label, read through the administration list. */
export async function apiFindConnection(
  request: APIRequestContext,
  adminToken: string,
  label: string,
): Promise<ModelConnectionDto> {
  const response = await request.get('/api/v1/admin/model-connections?limit=200', {
    headers: bearer(adminToken),
  });
  expect(response.status(), 'list the connections').toBe(200);
  const list = (await response.json()) as ModelConnectionList;
  const found = list.items.find((connection) => connection.label === label);
  if (!found) {
    throw new Error(`no connection labelled ${label}`);
  }
  return found;
}

/** Removes a connection that the assistant does not use. */
export async function apiRemoveConnection(
  request: APIRequestContext,
  adminToken: string,
  id: string,
): Promise<void> {
  const response = await request.delete(`/api/v1/admin/model-connections/${id}`, {
    headers: bearer(adminToken),
  });
  expect(response.status(), 'remove the connection').toBe(204);
}

/** Saves the assistant's settings (`PUT /admin/assistant`). */
export async function apiSaveAssistant(
  request: APIRequestContext,
  adminToken: string,
  body: UpdateAssistantSettings,
): Promise<AssistantSettingsDto> {
  const response = await request.put('/api/v1/admin/assistant', {
    data: body,
    headers: bearer(adminToken),
  });
  expect(response.status(), 'save the assistant settings').toBe(200);
  return (await response.json()) as AssistantSettingsDto;
}

/** Switches the assistant off: no connection is chosen. Every flow that turns it on ends with this, so the other tests see the plain form. */
export function apiAssistantOff(
  request: APIRequestContext,
  adminToken: string,
): Promise<AssistantSettingsDto> {
  return apiSaveAssistant(request, adminToken, {
    connection_id: null,
    model: '',
    effort: 'low',
    allow_training: false,
  });
}

/** One ticket of the staff screens, with its source (`assistant` when a conversation made it). */
export async function apiStaffTicket(
  request: APIRequestContext,
  staffToken: string,
  key: string,
): Promise<TicketDetailDto> {
  const response = await request.get(`/api/v1/tickets/${key}`, { headers: bearer(staffToken) });
  expect(response.status(), `read the ticket ${key}`).toBe(200);
  return (await response.json()) as TicketDetailDto;
}

/**
 * Everything the browser keeps for a page: its HTML and its web storage. A key must be in none of it, so the check is the same
 * as the one of the AI models suite.
 */
export async function expectNoSecretOnPage(page: Page, secret: string): Promise<void> {
  expect(await page.content(), 'the HTML of the page').not.toContain(secret);
  const stored = await page.evaluate(
    () => JSON.stringify({ ...window.localStorage }) + JSON.stringify({ ...window.sessionStorage }),
  );
  expect(stored, 'the web storage of the page').not.toContain(secret);
}
