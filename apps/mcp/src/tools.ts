import { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import type { CallToolResult } from "@modelcontextprotocol/sdk/types.js";
import { z } from "zod";

import { type Answer, callApi, issueToken, NotSent } from "./api.ts";
import type { McpEnv } from "./env.ts";

const readAgain = "Reading changes nothing, so call again.";

const createAgain = [
  "API did not confirm whether the publication was created.",
  "Call create_publication again with the same idempotency_key and the same arguments:",
  "API returns the publication if the first call created it, and creates it once if not.",
  "Do not report the publication as created until a call returns it.",
].join(" ");

export function createServer(env: McpEnv): McpServer {
  const server = new McpServer({ name: "pipewhere", version: "0.0.0" });

  server.registerTool(
    "list_channels",
    {
      description: [
        "Lists the organization's channels, oldest first.",
        "Only a channel whose `status` is `active` can publish.",
        "`disconnected` and `access_revoked` need a member to connect the account again in Pipewhere's web UI.",
      ].join(" "),
      inputSchema: z.strictObject({}),
      annotations: { readOnlyHint: true },
    },
    () => run(env, readAgain, (token) => callApi(env, token, "/channels")),
  );

  server.registerTool(
    "create_publication",
    {
      description: [
        "Creates a publication: one post of `body` to one channel at `planned_at`.",
        "It waits as `awaiting_approval` until a member of the organization approves it in Pipewhere's web UI, and nothing is posted before then.",
        "One approved after its `deadline` fails instead of posting late.",
        "Generate a new idempotency_key once for each publication you intend,",
        "and send the same key whenever you repeat the call for that publication, such as after a timeout or an unconfirmed outcome.",
        "A repeated call returns the first publication instead of creating a second one.",
        "Sending a key again with different arguments is refused with `idempotency_key_reused`.",
        "That refusal means an earlier call with the key created a publication, so check list_publications before sending the text again with a new key.",
      ].join(" "),
      inputSchema: z.strictObject({
        channel_id: z.string().describe("A channel's `id` from list_channels."),
        body: z.string().describe("The post's text."),
        planned_at: z
          .string()
          .optional()
          .describe(
            "When to publish, as an RFC 3339 time such as 2026-12-01T09:00:00+08:00. Defaults to the time of the call, so a member must approve it before its `deadline`.",
          ),
        idempotency_key: z
          .string()
          .describe(
            "At least 128 random bits, such as 16 random bytes in base64url: 22 to 255 visible ASCII characters. The same key for every call meant to create this one publication.",
          ),
      }),
      annotations: { readOnlyHint: false, destructiveHint: false, idempotentHint: true },
    },
    ({ channel_id, body, planned_at, idempotency_key }) =>
      run(env, createAgain, (token) =>
        callApi(env, token, "/publications", {
          method: "POST",
          headers: { "idempotency-key": idempotency_key },
          body: { channel_id, body, planned_at },
        }),
      ),
  );

  server.registerTool(
    "list_publications",
    {
      description:
        "Lists the organization's publications, newest first, 100 to a page. Pass `next_cursor` from the answer as `cursor` for the next page; it is null on the last page.",
      inputSchema: z.strictObject({
        cursor: z.string().optional().describe("The previous page's `next_cursor`."),
      }),
      annotations: { readOnlyHint: true },
    },
    ({ cursor }) =>
      run(env, readAgain, (token) =>
        callApi(
          env,
          token,
          cursor === undefined
            ? "/publications"
            : `/publications?${new URLSearchParams({ cursor })}`,
        ),
      ),
  );

  server.registerTool(
    "get_publication",
    {
      description: [
        "Reads one publication's state and its attempts, newest attempt first.",
        "`published` carries the post's `remote_url`.",
        "`failed` and `outcome_unknown` carry the reason in the newest attempt.",
        "`outcome_unknown` means the post may or may not exist: Pipewhere never sends it again by itself, and a member settles it in the web UI.",
      ].join(" "),
      inputSchema: z.strictObject({
        publication_id: z.string().describe("A publication's `id`."),
      }),
      annotations: { readOnlyHint: true },
    },
    ({ publication_id }) =>
      run(env, readAgain, async (token) => {
        const path = `/publications/${encodeURIComponent(publication_id)}`;
        const publication = await callApi(env, token, path);
        if (publication.kind !== "answered") return publication;
        const attempts = await callApi(env, token, `${path}/attempts`);
        if (attempts.kind !== "answered") return attempts;
        return {
          kind: "answered",
          body: { publication: publication.body, attempts: attempts.body.attempts },
        };
      }),
  );

  return server;
}

async function run(
  env: McpEnv,
  unconfirmed: string,
  call: (token: string) => Promise<Answer>,
): Promise<CallToolResult> {
  let answer: Answer;
  try {
    answer = await call(await issueToken(env));
  } catch (caught) {
    if (caught instanceof NotSent) return failure(`${caught.message} Nothing was sent to API.`);
    throw caught;
  }
  switch (answer.kind) {
    case "answered":
      return { content: [{ type: "text", text: JSON.stringify(answer.body) }] };
    case "refused":
      return failure(`API refused the request: ${answer.code} (${answer.status}).`);
    case "unconfirmed":
      return failure(`${answer.reason}. ${unconfirmed}`);
  }
}

function failure(text: string): CallToolResult {
  return { content: [{ type: "text", text }], isError: true };
}
