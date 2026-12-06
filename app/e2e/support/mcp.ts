import type { APIRequestContext } from '@playwright/test';
import { expect } from '@playwright/test';
import { bearer } from './api';

// What Claude sends to the MCP endpoint (docs/milestones/M2-work-and-mcp.md, MCP server): JSON-RPC messages POSTed to `/mcp`
// with a personal token. The endpoint is stateless and answers each request with one JSON document. The flows use it to
// act as Claude does, so that the screens show what a call through Claude writes.

/** The protocol version the requests name in `MCP-Protocol-Version` (the one the server tests use). */
export const MCP_PROTOCOL = '2025-11-25';

/** The answer of a tool call: `isError` is set when the tool refused the call, with the error envelope as content. */
export interface ToolResult {
  isError?: boolean;
  structuredContent?: unknown;
}

/**
 * Calls one tool of the endpoint at `url` with a personal token. `agent` is the User-Agent, which the endpoint logs as the
 * client label of the call. A protocol error fails the test; a refused tool call comes back with `isError`, as a client gets it.
 */
export async function callTool(
  request: APIRequestContext,
  url: string,
  token: string,
  name: string,
  args: Record<string, unknown>,
  agent: string,
): Promise<ToolResult> {
  const response = await request.post(url, {
    headers: {
      ...bearer(token),
      Accept: 'application/json, text/event-stream',
      'MCP-Protocol-Version': MCP_PROTOCOL,
      'User-Agent': agent,
    },
    data: { jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } },
  });
  expect(response.status(), `tools/call ${name}`).toBe(200);
  const body = (await response.json()) as { result?: ToolResult; error?: unknown };
  expect(
    body.error,
    `tools/call ${name} answers a tool result, not a protocol error`,
  ).toBeUndefined();
  return body.result ?? {};
}
