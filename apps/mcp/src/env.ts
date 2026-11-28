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
    authUrl: required(env, "PIPEWHERE_AUTH_URL"),
    apiUrl: required(env, "PIPEWHERE_API_URL"),
  };
}

function required(env: NodeJS.ProcessEnv, name: string): string {
  const value = env[name];
  if (!value) throw new Error(`${name} is not set. See the README's agent section.`);
  return value;
}
