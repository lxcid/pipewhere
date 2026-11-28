import type { McpEnv } from "./env.ts";

/**
 * How API answered a request. `unconfirmed` means no answer says whether it
 * took effect: the connection failed, the answer could not be read, or API
 * answered 5xx.
 */
export type Answer =
  | { kind: "answered"; body: Record<string, unknown> }
  | { kind: "refused"; status: number; code: string }
  | { kind: "unconfirmed"; reason: string };

/** Auth issued no token, so nothing reached API. */
export class TokenRefused extends Error {}

/**
 * Exchanges the organization's key for an access token. A fresh token for
 * each tool call means a revoked key stops the agent at its next call,
 * rather than when a cached token expires.
 */
export async function issueToken(env: McpEnv): Promise<string> {
  let response: Response;
  try {
    response = await fetch(`${env.authUrl}/api-key/token`, {
      method: "POST",
      headers: { "x-api-key": env.apiKey },
    });
  } catch (caught) {
    throw new TokenRefused(`Auth could not be reached: ${describe(caught)}.`);
  }
  const body = await readObject(response);
  if (!response.ok || typeof body?.token !== "string") {
    const code = typeof body?.code === "string" ? body.code : "unknown";
    throw new TokenRefused(`Auth did not issue a token for the key: ${code} (${response.status}).`);
  }
  return body.token;
}

export interface ApiRequest {
  method?: string;
  body?: unknown;
  headers?: Record<string, string>;
}

/** Calls API under the configured organization, so `path` starts after it. */
export async function callApi(
  env: McpEnv,
  token: string,
  path: string,
  request: ApiRequest = {},
): Promise<Answer> {
  const headers: Record<string, string> = {
    ...request.headers,
    authorization: `Bearer ${token}`,
  };
  if (request.body !== undefined) headers["content-type"] = "application/json";
  let response: Response;
  try {
    response = await fetch(
      `${env.apiUrl}/v1/orgs/${encodeURIComponent(env.organizationId)}${path}`,
      {
        method: request.method ?? "GET",
        headers,
        body: request.body === undefined ? undefined : JSON.stringify(request.body),
      },
    );
  } catch (caught) {
    return { kind: "unconfirmed", reason: `API could not be reached: ${describe(caught)}` };
  }
  const body = await readObject(response);
  const code = typeof body?.code === "string" ? body.code : "unknown";
  if (response.status >= 500) {
    return { kind: "unconfirmed", reason: `API answered ${code} (${response.status})` };
  }
  if (!response.ok) return { kind: "refused", status: response.status, code };
  if (!body) {
    return { kind: "unconfirmed", reason: `API's answer could not be read (${response.status})` };
  }
  return { kind: "answered", body };
}

async function readObject(response: Response): Promise<Record<string, unknown> | null> {
  const body: unknown = await response.json().catch(() => null);
  return typeof body === "object" && body !== null && !Array.isArray(body)
    ? (body as Record<string, unknown>)
    : null;
}

function describe(caught: unknown): string {
  return caught instanceof Error ? caught.message : String(caught);
}
