"use client";

import { FinishConnection } from "../finish-connection";

const REFUSED: Record<string, string> = {
  authorization_not_found:
    "This connection was already finished, or it is over an hour old. Start again from your organization's page.",
  authorization_refused:
    "The instance refused the approval. Start again from your organization's page.",
  instance_unavailable: "The instance did not answer. Try again from your organization's page.",
};

/** Where a Mastodon instance sends the browser after the operator approves Pipewhere. */
export default function ConnectMastodon() {
  return <FinishConnection provider="mastodon" where="the instance" refused={REFUSED} />;
}
