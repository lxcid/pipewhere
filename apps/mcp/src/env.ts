export interface McpEnv {
  apiKey: string;
  organizationId: string;
  authUrl: string;
  apiUrl: string;
}

export function readEnv(env: NodeJS.ProcessEnv = process.env): McpEnv {
  return {
    apiKey: required(env, "PIPEWHERE_API_KEY"),
    organizationId: required(env, "PIPEWHERE_ORGANIZATION_ID"),
    authUrl: httpUrl(env, "PIPEWHERE_AUTH_URL"),
    apiUrl: httpUrl(env, "PIPEWHERE_API_URL"),
  };
}

function required(env: NodeJS.ProcessEnv, name: string): string {
  const value = env[name];
  if (!value) throw new Error(`${name} is not set. See the README's agent section.`);
  return value;
}

// A URL without a scheme builds a request but fails at fetch, so every call
// would read as unconfirmed and tell the agent to retry a setting that cannot work.
function httpUrl(env: NodeJS.ProcessEnv, name: string): string {
  const value = required(env, name);
  if (!/^https?:\/\//.test(value)) {
    throw new Error(`${name} must start with http:// or https://, such as http://localhost:3002.`);
  }
  // A trailing slash would start every path with "//", which Auth and API answer 404.
  return value.replace(/\/+$/, "");
}
