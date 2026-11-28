import assert from "node:assert/strict";
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import { after, before, beforeEach, test } from "node:test";

import { Client } from "@modelcontextprotocol/sdk/client/index.js";
import { StdioClientTransport } from "@modelcontextprotocol/sdk/client/stdio.js";

interface Seen {
  method: string;
  path: string;
  headers: IncomingMessage["headers"];
  body: string;
}

type Handler = (seen: Seen, response: ServerResponse) => void;

// Plays Auth and API on one port. Each test sets the routes it needs.
let routes: Record<string, Handler> = {};
let seen: Seen[] = [];
let tokensIssued = 0;
let keyRevoked = false;

const fake = createServer((request, response) => {
  let body = "";
  request.on("data", (chunk) => (body += chunk));
  request.on("end", () => {
    const entry = {
      method: request.method ?? "",
      path: request.url ?? "",
      headers: request.headers,
      body,
    };
    seen.push(entry);
    if (entry.method === "POST" && entry.path === "/api-key/token") {
      if (keyRevoked || entry.headers["x-api-key"] !== "the-key") {
        return json(response, 401, { code: "INVALID_API_KEY" });
      }
      tokensIssued += 1;
      return json(response, 200, { token: `token-${tokensIssued}` });
    }
    const handler = routes[`${entry.method} ${entry.path}`];
    if (!handler) return json(response, 404, { code: "not_found" });
    handler(entry, response);
  });
});

function json(response: ServerResponse, status: number, body: unknown) {
  response.writeHead(status, { "content-type": "application/json" });
  response.end(JSON.stringify(body));
}

let client: Client;
const org = "/v1/orgs/org_1";

before(async () => {
  await new Promise<void>((resolve) => fake.listen(0, "127.0.0.1", resolve));
  const url = `http://127.0.0.1:${(fake.address() as AddressInfo).port}`;
  client = new Client({ name: "test", version: "0.0.0" });
  await client.connect(
    new StdioClientTransport({
      command: process.execPath,
      args: ["src/server.ts"],
      env: {
        PIPEWHERE_API_KEY: "the-key",
        PIPEWHERE_ORGANIZATION_ID: "org_1",
        PIPEWHERE_AUTH_URL: url,
        PIPEWHERE_API_URL: url,
      },
    }),
  );
});

after(async () => {
  await client.close();
  await new Promise((resolve) => fake.close(resolve));
});

beforeEach(() => {
  routes = {};
  seen = [];
  keyRevoked = false;
});

async function call(name: string, args: Record<string, unknown> = {}) {
  const result = await client.callTool({ name, arguments: args });
  const [first] = result.content as { type: string; text: string }[];
  return { isError: result.isError === true, text: first.text };
}

function apiRequests() {
  return seen.filter((entry) => entry.path.startsWith("/v1/"));
}

const publication = {
  id: "pub_1",
  organization_id: "org_1",
  channel_id: "chn_1",
  content_id: "cnt_1",
  body: "Hello",
  state: "awaiting_approval",
  planned_at: "2026-12-01T01:00:00Z",
  tolerance_seconds: 1800,
  deadline: "2026-12-01T01:30:00Z",
  remote_id: null,
  remote_url: null,
};

const createArgs = {
  channel_id: "chn_1",
  body: "Hello",
  planned_at: "2026-12-01T09:00:00+08:00",
  idempotency_key: "k".repeat(22),
};

test("lists channels under the configured organization with the issued token", async () => {
  const channels = { channels: [{ id: "chn_1", provider: "mastodon", status: "active" }] };
  routes[`GET ${org}/channels`] = (_, response) => json(response, 200, channels);

  const result = await call("list_channels");

  assert.equal(result.isError, false);
  assert.deepEqual(JSON.parse(result.text), channels);
  const [request] = apiRequests();
  assert.equal(request.headers.authorization, `Bearer token-${tokensIssued}`);
});

test("create sends the agent's idempotency key and returns API's publication as it is", async () => {
  routes[`POST ${org}/publications`] = (_, response) => json(response, 201, publication);

  const first = await call("create_publication", createArgs);
  const repeated = await call("create_publication", createArgs);

  assert.deepEqual(JSON.parse(first.text), publication);
  assert.deepEqual(JSON.parse(repeated.text), publication);
  const requests = apiRequests();
  assert.equal(requests.length, 2);
  for (const request of requests) {
    assert.equal(request.headers["idempotency-key"], createArgs.idempotency_key);
    assert.equal(request.headers["content-type"], "application/json");
    assert.deepEqual(JSON.parse(request.body), {
      channel_id: "chn_1",
      body: "Hello",
      planned_at: "2026-12-01T09:00:00+08:00",
    });
  }
});

test("create without planned_at leaves the time to API", async () => {
  routes[`POST ${org}/publications`] = (_, response) => json(response, 201, publication);
  const { planned_at: _, ...now } = createArgs;

  await call("create_publication", now);

  assert.deepEqual(JSON.parse(apiRequests()[0].body), { channel_id: "chn_1", body: "Hello" });
});

test("create without an idempotency key reaches neither Auth nor API", async () => {
  const { idempotency_key: _, ...withoutKey } = createArgs;

  const result = await call("create_publication", withoutKey);

  assert.equal(result.isError, true);
  assert.match(result.text, /idempotency_key/);
  assert.deepEqual(seen, []);
});

test("create refuses an argument it does not know, rather than dropping it", async () => {
  const { planned_at, ...rest } = createArgs;

  const result = await call("create_publication", { ...rest, plannedAt: planned_at });

  assert.equal(result.isError, true);
  assert.match(result.text, /plannedAt/);
  assert.deepEqual(seen, []);
});

test("an idempotency key fetch cannot send is reported as never sent", async () => {
  const result = await call("create_publication", {
    ...createArgs,
    idempotency_key: `clé-€-${"x".repeat(22)}`,
  });

  assert.equal(result.isError, true);
  assert.match(result.text, /Nothing was sent to API\.$/);
  assert.doesNotMatch(result.text, /did not confirm/);
  assert.equal(apiRequests().length, 0);
});

test("a 5xx on create is reported as unconfirmed, with the same key to retry", async () => {
  routes[`POST ${org}/publications`] = (_, response) => json(response, 500, { code: "internal" });

  const result = await call("create_publication", createArgs);

  assert.equal(result.isError, true);
  assert.match(result.text, /API answered internal \(500\)/);
  assert.match(result.text, /did not confirm whether the publication was created/);
  assert.match(result.text, /same idempotency_key/);
});

test("a connection dropped on create is reported as unconfirmed", async () => {
  routes[`POST ${org}/publications`] = (_, response) => response.socket?.destroy();

  const result = await call("create_publication", createArgs);

  assert.equal(result.isError, true);
  assert.match(result.text, /API could not be reached/);
  assert.match(result.text, /did not confirm whether the publication was created/);
});

test("an unreadable success on create is reported as unconfirmed", async () => {
  routes[`POST ${org}/publications`] = (_, response) => {
    response.writeHead(201, { "content-type": "text/plain" });
    response.end("created");
  };

  const result = await call("create_publication", createArgs);

  assert.equal(result.isError, true);
  assert.match(result.text, /could not be read \(201\)/);
  assert.match(result.text, /did not confirm/);
});

test("a refusal names API's code and status", async () => {
  routes[`POST ${org}/publications`] = (_, response) =>
    json(response, 422, { code: "idempotency_key_reused" });

  const result = await call("create_publication", createArgs);

  assert.equal(result.isError, true);
  assert.equal(result.text, "API refused the request: idempotency_key_reused (422).");
});

test("each call exchanges the key again, and stops before API once Auth refuses it", async () => {
  routes[`GET ${org}/channels`] = (_, response) => json(response, 200, { channels: [] });
  const before = tokensIssued;

  await call("list_channels");
  await call("list_channels");
  assert.equal(tokensIssued, before + 2);

  keyRevoked = true;
  const result = await call("create_publication", createArgs);

  assert.equal(result.isError, true);
  assert.equal(
    result.text,
    "Auth did not issue a token for the key: INVALID_API_KEY (401). Nothing was sent to API.",
  );
  assert.equal(apiRequests().length, 2);
});

test("get_publication returns the publication with its attempts", async () => {
  const attempts = [
    {
      id: "att_1",
      publication_id: "pub_1",
      result: "failed",
      reason: "The instance refused the post.",
      started_at: "2026-12-01T01:00:01Z",
      ended_at: "2026-12-01T01:00:02Z",
    },
  ];
  routes[`GET ${org}/publications/pub_1`] = (_, response) => json(response, 200, publication);
  routes[`GET ${org}/publications/pub_1/attempts`] = (_, response) =>
    json(response, 200, { attempts });

  const result = await call("get_publication", { publication_id: "pub_1" });

  assert.deepEqual(JSON.parse(result.text), { publication, attempts });
  assert.equal(new Set(apiRequests().map((r) => r.headers.authorization)).size, 1);
});

test("get_publication reports a missing publication without reading attempts", async () => {
  const result = await call("get_publication", { publication_id: "pub_missing" });

  assert.equal(result.text, "API refused the request: not_found (404).");
  assert.equal(apiRequests().length, 1);
});

test("list_publications passes the cursor on", async () => {
  const page = { publications: [publication], next_cursor: null };
  routes[`GET ${org}/publications?cursor=abc%2B1`] = (_, response) => json(response, 200, page);

  const result = await call("list_publications", { cursor: "abc+1" });

  assert.deepEqual(JSON.parse(result.text), page);
});
