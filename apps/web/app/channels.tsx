"use client";

import { useCallback, useEffect, useState, type FormEvent } from "react";

import { ApiError, useApi } from "./api-client";
import { ErrorText, useAction } from "./ui";

export interface Channel {
  id: string;
  provider: "mastodon" | "threads";
  handle: string | null;
  status: "active" | "disconnected" | "access_revoked";
}

export const PROVIDER: Record<Channel["provider"], string> = {
  mastodon: "Mastodon",
  threads: "Threads",
};

/** The account a channel posts to, as a reason names it. */
export function accountOf(channel: Channel) {
  return `${channel.handle ?? "the account"} on ${PROVIDER[channel.provider]}`;
}

const STATUS: Record<Channel["status"], string> = {
  active: "Can publish",
  disconnected: "Not connected",
  access_revoked: "Access revoked. Connect the account again.",
};

/** Where the organization is kept while the browser is at the provider. */
export function pendingConnection(provider: Channel["provider"], authorizationId: string) {
  return `pipewhere:${provider}:${authorizationId}`;
}

export function Channels({
  organizationId,
  canConnect,
}: {
  organizationId: string;
  canConnect: boolean;
}) {
  const api = useApi();
  const [channels, setChannels] = useState<Channel[] | null>(null);
  const [instance, setInstance] = useState("");
  const { pending, error, run } = useAction();

  const load = useCallback(async () => {
    const list = await api<{ channels: Channel[] }>(`/v1/orgs/${organizationId}/channels`);
    setChannels(list.channels);
  }, [api, organizationId]);

  useEffect(() => {
    run(load);
  }, [load]);

  function connect(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    run(async () => {
      try {
        const authorization = await api<{ id: string; authorize_url: string }>(
          `/v1/orgs/${organizationId}/channels/mastodon/authorizations`,
          { method: "POST", body: { instance } },
        );
        sessionStorage.setItem(pendingConnection("mastodon", authorization.id), organizationId);
        window.location.assign(authorization.authorize_url);
      } catch (caught) {
        if (caught instanceof ApiError && caught.code === "invalid_body") {
          throw new Error("Enter the instance's address, such as mastodon.social.");
        }
        if (caught instanceof ApiError && caught.code === "instance_unavailable") {
          throw new Error(`${instance} did not answer as a Mastodon instance does.`);
        }
        throw caught;
      }
    });
  }

  function connectThreads() {
    run(async () => {
      try {
        const authorization = await api<{ id: string; authorize_url: string }>(
          `/v1/orgs/${organizationId}/channels/threads/authorizations`,
          { method: "POST" },
        );
        sessionStorage.setItem(pendingConnection("threads", authorization.id), organizationId);
        window.location.assign(authorization.authorize_url);
      } catch (caught) {
        if (caught instanceof ApiError && caught.code === "threads_not_configured") {
          throw new Error(
            'This Pipewhere has no Meta app for Threads. Its operator sets one up as the README\'s "Connect a Threads account" describes.',
          );
        }
        throw caught;
      }
    });
  }

  return (
    <section className="card">
      <h2>Channels</h2>
      {channels?.length ? (
        <ul className="list">
          {channels.map((channel) => (
            <li key={channel.id}>
              <span>
                {channel.handle ?? "Never connected"}{" "}
                <span className="muted">{channel.provider}</span>
              </span>
              <span className={channel.status === "active" ? "muted" : "error"}>
                {STATUS[channel.status]}
              </span>
            </li>
          ))}
        </ul>
      ) : (
        channels && <p>No channels yet.</p>
      )}
      {canConnect ? (
        <>
          <form onSubmit={connect} className="row">
            <input
              placeholder="Mastodon instance, such as mastodon.social"
              value={instance}
              required
              onChange={(event) => setInstance(event.target.value)}
            />
            <button type="submit" disabled={pending}>
              Connect Mastodon
            </button>
          </form>
          <div className="row">
            <span className="muted grow">Threads, through Meta</span>
            <button type="button" onClick={connectThreads} disabled={pending}>
              Connect Threads
            </button>
          </div>
          <p className="muted">
            Connecting an account the organization already has reconnects its channel.
          </p>
        </>
      ) : (
        <p className="muted">Only an owner or admin connects or reconnects a channel.</p>
      )}
      <ErrorText error={error} />
    </section>
  );
}
