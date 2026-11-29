"use client";

import { FinishConnection } from "../finish-connection";

const REFUSED: Record<string, string> = {
  authorization_not_found:
    "This connection was already finished, or it is over an hour old. Start again from your organization's page.",
  authorization_refused: "Threads refused the approval. Start again from your organization's page.",
  instance_unavailable: "Threads did not answer. Try again from your organization's page.",
  threads_not_configured:
    'This Pipewhere has no Meta app, so it cannot connect Threads accounts. Its operator sets one up as the README\'s "Connect a Threads account" describes.',
};

/** Where Threads sends the browser after the operator approves Pipewhere. */
export default function ConnectThreads() {
  return <FinishConnection provider="threads" where="Threads" refused={REFUSED} />;
}
