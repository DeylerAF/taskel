import { type APIRequestContext, type APIResponse, expect } from '@playwright/test';
import type {
  CreatedToken,
  CreateModelConnection,
  CreateUser,
  CreatedUser,
  LoginResponse,
  ModelConnectionDto,
  UserDto,
  UserList,
} from '../../src/types/api';

// Fixtures only: the API calls that set up data the flows do not create themselves, such as an account with a known
// password. The behaviour under test is always driven through the screens.

export function bearer(token: string): Record<string, string> {
  return { Authorization: `Bearer ${token}` };
}

/** Fails the test with the status and the answer when the server did not answer with `status`. */
async function expectStatus(response: APIResponse, status: number, what: string): Promise<void> {
  if (response.status() !== status) {
    const body = await response.text();
    throw new Error(`${what}: expected HTTP ${status}, got ${response.status()}: ${body}`);
  }
  expect(response.status()).toBe(status);
}

/** Signs in through the API and returns the session token of the new session. */
export async function apiSignIn(
  request: APIRequestContext,
  email: string,
  password: string,
): Promise<string> {
  const response = await request.post('/api/v1/auth/login', {
    data: { email, password, client: 'web' },
  });
  await expectStatus(response, 200, `sign in as ${email}`);
  const body = (await response.json()) as LoginResponse;
  return body.token;
}

/** The account with exactly this address, read through the staff user list. */
export async function apiFindUser(
  request: APIRequestContext,
  token: string,
  email: string,
): Promise<UserDto> {
  const response = await request.get(`/api/v1/users?q=${encodeURIComponent(email)}&limit=200`, {
    headers: bearer(token),
  });
  await expectStatus(response, 200, `find ${email}`);
  const list = (await response.json()) as UserList;
  const found = list.items.find((user) => user.email === email);
  if (!found) {
    throw new Error(`no account with the address ${email}`);
  }
  return found;
}

/** Creates an account (`POST /api/v1/users`) and returns its invitation link. */
export async function apiCreateUser(
  request: APIRequestContext,
  token: string,
  body: CreateUser,
): Promise<CreatedUser> {
  const response = await request.post('/api/v1/users', { data: body, headers: bearer(token) });
  await expectStatus(response, 201, `create ${body.email}`);
  return (await response.json()) as CreatedUser;
}

/** The token of an invitation link (`<origin>/invite/#token=…`). It rides in the fragment. */
export function inviteTokenOf(inviteUrl: string): string {
  const token = new URLSearchParams(new URL(inviteUrl).hash.replace(/^#/, '')).get('token');
  if (!token) {
    throw new Error(`the invitation link has no token: ${inviteUrl}`);
  }
  return token;
}

/** Sets the password of an invitation through the API, which also signs the account in. */
export async function apiAcceptInvite(
  request: APIRequestContext,
  inviteUrl: string,
  password: string,
): Promise<void> {
  const response = await request.post('/api/v1/auth/invites/accept', {
    data: { token: inviteTokenOf(inviteUrl), password, client: 'web' },
  });
  await expectStatus(response, 200, 'accept the invitation');
}

/** Creates a personal token of the signed-in staff member through the API and returns its value. */
export async function apiCreateToken(
  request: APIRequestContext,
  sessionToken: string,
  name: string,
  days: number,
): Promise<string> {
  const response = await request.post('/api/v1/auth/tokens', {
    data: { name, expires_in_days: days },
    headers: bearer(sessionToken),
  });
  await expectStatus(response, 201, `create the token ${name}`);
  return ((await response.json()) as CreatedToken).token;
}

/** Adds a model connection through the API (`POST /api/v1/admin/model-connections`) and returns it, without its key. */
export async function apiCreateModelConnection(
  request: APIRequestContext,
  sessionToken: string,
  body: CreateModelConnection,
): Promise<ModelConnectionDto> {
  const response = await request.post('/api/v1/admin/model-connections', {
    data: body,
    headers: bearer(sessionToken),
  });
  await expectStatus(response, 201, `create the connection ${body.label}`);
  return (await response.json()) as ModelConnectionDto;
}
