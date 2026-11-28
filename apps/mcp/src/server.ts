import { StdioServerTransport } from "@modelcontextprotocol/sdk/server/stdio.js";

import { readEnv } from "./env.ts";
import { createServer } from "./tools.ts";

await createServer(readEnv()).connect(new StdioServerTransport());
