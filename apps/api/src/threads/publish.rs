//! Publishing to Threads, per 00008 D5 to D7. Threads posts in two calls: one
//! makes a container, which posts nothing, and `threads_publish` posts it. So
//! the container is made in [`Adapter::prepare`], and only `threads_publish`
//! is the commit.

use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::Url;
use serde::Deserialize;
use sqlx::PgPool;

use super::{Threads, readable_text};
use crate::channels::Provider;
use crate::credentials::Credentials;
use crate::runs::{Adapter, Commit, CommitResult, NoAdapter, Preparation, described, shortened};

/// How long a step waits for Threads to finish processing a container. Text
/// takes a second or two. The wait, and each call before it, end within
/// 00003 D19's step of a minute.
const PROCESSING_LIMIT: Duration = Duration::from_secs(10);

// Threads answers this code for a token that expired or was revoked.
const INVALID_TOKEN: i64 = 190;

pub struct ThreadsAdapter {
    pub db: PgPool,
    pub credentials: Arc<Credentials>,
    pub threads: Threads,
    /// How long `threads_publish` may take before its outcome is unknown.
    pub limit: Duration,
}

#[derive(sqlx::FromRow)]
struct Access {
    user_id: String,
    handle: String,
    access_token: Vec<u8>,
    expired: bool,
}

struct Opened {
    user_id: String,
    handle: String,
    token: String,
    expired: bool,
}

#[derive(Deserialize)]
struct Created {
    id: String,
}

#[derive(Deserialize)]
struct Limit {
    data: Vec<Usage>,
}

#[derive(Deserialize)]
struct Usage {
    quota_usage: i64,
    config: Quota,
}

#[derive(Deserialize)]
struct Quota {
    quota_total: i64,
}

#[derive(Deserialize)]
struct Container {
    status: String,
    error_message: Option<String>,
}

#[derive(Deserialize)]
struct Permalink {
    permalink: Option<String>,
}

#[derive(Deserialize)]
struct GraphError {
    error: GraphErrorDetail,
}

#[derive(Deserialize)]
struct GraphErrorDetail {
    message: String,
    code: Option<i64>,
}

/// Why a call before the commit failed. Nothing was posted either way.
enum Failure {
    Revoked,
    Other(String),
}

impl Adapter for ThreadsAdapter {
    async fn prepare(&self, commit: &Commit) -> Preparation {
        if commit.provider != Provider::Threads {
            return Preparation::Ready;
        }
        let access = match self.access(commit).await {
            Ok(access) => access,
            Err(reason) => return Preparation::Refused { reason },
        };
        if access.expired {
            self.revoke(&commit.channel_id).await;
            return Preparation::Refused {
                reason: format!(
                    "Pipewhere's access to {} on Threads expired, so nothing was posted. Connect the account again, then retry.",
                    access.handle
                ),
            };
        }
        match self.prepare_container(commit, &access).await {
            Ok(preparation) => preparation,
            Err(Failure::Revoked) => {
                self.revoke(&commit.channel_id).await;
                Preparation::Refused {
                    reason: revoked_reason(&access.handle),
                }
            }
            Err(Failure::Other(reason)) => Preparation::Refused { reason },
        }
    }

    async fn commit(&self, commit: &Commit) -> CommitResult {
        if commit.provider != Provider::Threads {
            return NoAdapter.commit(commit).await;
        }
        let access = match self.access(commit).await {
            Ok(access) => access,
            Err(reason) => return refused(reason),
        };
        let container: Result<Option<String>, sqlx::Error> = sqlx::query_scalar(
            "SELECT container_id FROM pipewhere.threads_container WHERE attempt_id = $1 AND ready",
        )
        .bind(&commit.attempt_id)
        .fetch_optional(&self.db)
        .await;
        let container_id = match container {
            Ok(Some(container_id)) => container_id,
            Ok(None) => {
                return refused(
                    "Pipewhere holds no prepared post for this attempt, so nothing was posted.",
                );
            }
            Err(error) => {
                return refused(format!(
                    "Pipewhere could not read the prepared post, so nothing was posted: {error}"
                ));
            }
        };

        let handle = &access.handle;
        let check =
            format!("A post may exist, so check {handle} before resolving this publication.");
        // 00008 D2: Threads does not say what a second publish of one container
        // does, so nothing publishes it again.
        let response = self
            .threads
            .http
            .post(
                self.threads
                    .graph(&format!("v1.0/{}/threads_publish", access.user_id)),
            )
            .bearer_auth(&access.token)
            .form(&[("creation_id", &container_id)])
            .timeout(self.limit)
            .send()
            .await;
        let response = match response {
            Ok(response) => response,
            Err(error) if error.is_connect() => {
                return refused(format!(
                    "Pipewhere could not reach Threads, so nothing was posted: {}",
                    described(&error)
                ));
            }
            Err(error) if error.is_timeout() => {
                return ambiguous(format!(
                    "Threads did not answer within {:?}. {check}",
                    self.limit
                ));
            }
            Err(error) => {
                return ambiguous(format!(
                    "Threads did not answer: {}. {check}",
                    described(&error)
                ));
            }
        };

        let status = response.status();
        // 00002 D4: a server error does not show that nothing was posted.
        if status.is_server_error() {
            return ambiguous(format!("Threads answered {status}. {check}"));
        }
        let body = match response.bytes().await {
            Ok(body) => body,
            Err(error) if error.is_timeout() && status.is_success() => {
                return ambiguous(format!(
                    "Threads did not answer within {:?}. {check}",
                    self.limit
                ));
            }
            Err(error) if status.is_success() => {
                return ambiguous(format!(
                    "Threads did not answer: {}. {check}",
                    described(&error)
                ));
            }
            Err(_) => Default::default(),
        };
        if !status.is_success() {
            return match serde_json::from_slice::<GraphError>(&body) {
                Ok(GraphError { error }) if error.code == Some(INVALID_TOKEN) => {
                    self.revoke(&commit.channel_id).await;
                    refused(revoked_reason(handle))
                }
                Ok(GraphError { error }) => refused(format!(
                    "Threads refused the post with {status}: {}",
                    shortened(&error.message)
                )),
                Err(_) => refused(format!("Threads refused the post with {status}.")),
            };
        }
        // 00003 D18: a post keeps its id, and only drops an unsafe address.
        let posted = match serde_json::from_slice::<Created>(&body) {
            Ok(posted) if !posted.id.trim().is_empty() && !posted.id.contains('\0') => posted,
            _ => {
                return ambiguous(format!(
                    "Threads answered {status} without the post's id. {check}"
                ));
            }
        };
        let remote_url = self.permalink(commit, &access, &posted.id).await;
        CommitResult::Published {
            remote_id: posted.id,
            remote_url,
        }
    }
}

impl ThreadsAdapter {
    async fn access(&self, commit: &Commit) -> Result<Opened, String> {
        let access = sqlx::query_as::<_, Access>(
            "SELECT t.user_id, COALESCE(c.handle, 'the account') AS handle, t.access_token,
                 t.token_expires_at <= now() AS expired
             FROM pipewhere.threads_channel t
             JOIN pipewhere.channel c ON c.id = t.channel_id
             WHERE t.channel_id = $1",
        )
        .bind(&commit.channel_id)
        .fetch_optional(&self.db)
        .await;
        let access = match access {
            Ok(Some(access)) => access,
            Ok(None) => {
                return Err(
                    "Pipewhere holds no access to this channel's account, so nothing was posted."
                        .to_owned(),
                );
            }
            Err(error) => {
                return Err(format!(
                    "Pipewhere could not read this channel's access, so nothing was posted: {error}"
                ));
            }
        };
        let Ok(token) = self
            .credentials
            .open(&commit.channel_id, &access.access_token)
        else {
            tracing::error!(
                channel_id = commit.channel_id,
                "a channel's token does not open under CREDENTIALS_KEY"
            );
            return Err("Pipewhere cannot read this channel's access under CREDENTIALS_KEY, so nothing was posted. Restore the key it was sealed under, or connect the account again.".to_owned());
        };
        Ok(Opened {
            user_id: access.user_id,
            handle: access.handle,
            token,
            expired: access.expired,
        })
    }

    /// Makes the attempt's container, or finds the one an earlier step made,
    /// and waits for Threads to finish processing it. A finished container
    /// answers `Pending`, so the commit gets a step of its own.
    async fn prepare_container(
        &self,
        commit: &Commit,
        access: &Opened,
    ) -> Result<Preparation, Failure> {
        let stored: Option<(String, bool)> = sqlx::query_as(
            "SELECT container_id, ready FROM pipewhere.threads_container WHERE attempt_id = $1",
        )
        .bind(&commit.attempt_id)
        .fetch_optional(&self.db)
        .await
        .map_err(|error| {
            Failure::Other(format!(
                "Pipewhere could not read the prepared post, so nothing was posted: {error}"
            ))
        })?;
        let container_id = match stored {
            Some((_, true)) => return Ok(Preparation::Ready),
            Some((container_id, false)) => container_id,
            None => {
                self.check_cap(access).await?;
                let created: Created = self
                    .call(
                        "make the post",
                        self.threads
                            .http
                            .post(
                                self.threads
                                    .graph(&format!("v1.0/{}/threads", access.user_id)),
                            )
                            .bearer_auth(&access.token)
                            .form(&[("media_type", "TEXT"), ("text", &commit.body)]),
                    )
                    .await?;
                if !readable_text(&created.id) {
                    return Err(Failure::Other(
                        "Threads made the post's container without an id, so nothing was posted."
                            .to_owned(),
                    ));
                }
                sqlx::query(
                    "INSERT INTO pipewhere.threads_container (attempt_id, container_id) VALUES ($1, $2)",
                )
                .bind(&commit.attempt_id)
                .bind(&created.id)
                .execute(&self.db)
                .await
                .map_err(|error| Failure::Other(format!("Pipewhere could not record the prepared post, so nothing was posted: {error}")))?;
                created.id
            }
        };

        let until = Instant::now() + PROCESSING_LIMIT;
        loop {
            let container: Container = self
                .call(
                    "check the post",
                    self.threads
                        .http
                        .get(self.threads.graph(&format!("v1.0/{container_id}")))
                        .query(&[("fields", "status,error_message")])
                        .bearer_auth(&access.token),
                )
                .await?;
            match container.status.as_str() {
                "FINISHED" => break,
                "IN_PROGRESS" if Instant::now() < until => {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                "IN_PROGRESS" => {
                    return Err(Failure::Other(format!(
                        "Threads had not finished processing the post after {PROCESSING_LIMIT:?}, so nothing was posted. Retry it."
                    )));
                }
                "ERROR" | "EXPIRED" => {
                    let detail = container
                        .error_message
                        .filter(|message| !message.trim().is_empty())
                        .map(|message| format!(": {}", shortened(&message)))
                        .unwrap_or_default();
                    return Err(Failure::Other(format!(
                        "Threads could not process the post, so nothing was posted. It reported {}{detail}",
                        container.status
                    )));
                }
                other => {
                    return Err(Failure::Other(format!(
                        "Threads reported the post's container as {}. Check {} before retrying.",
                        shortened(other),
                        access.handle
                    )));
                }
            }
        }
        sqlx::query("UPDATE pipewhere.threads_container SET ready = true WHERE attempt_id = $1")
            .bind(&commit.attempt_id)
            .execute(&self.db)
            .await
            .map_err(|error| {
                Failure::Other(format!(
                    "Pipewhere could not record the prepared post, so nothing was posted: {error}"
                ))
            })?;
        Ok(Preparation::Pending)
    }

    /// Refuses a post past Threads' cap, so its reason names the cap.
    async fn check_cap(&self, access: &Opened) -> Result<(), Failure> {
        let limit: Limit = self
            .call(
                "read the daily cap",
                self.threads
                    .http
                    .get(
                        self.threads
                            .graph(&format!("v1.0/{}/threads_publishing_limit", access.user_id)),
                    )
                    .query(&[("fields", "quota_usage,config")])
                    .bearer_auth(&access.token),
            )
            .await?;
        match limit.data.first() {
            Some(usage) if usage.quota_usage >= usage.config.quota_total => {
                Err(Failure::Other(format!(
                    "{} reached Threads' cap of {} posts in 24 hours, so nothing was posted. Retry once the oldest of those posts is a day old.",
                    access.handle, usage.config.quota_total
                )))
            }
            _ => Ok(()),
        }
    }

    /// A call before the commit. Nothing it does posts, so any failure refuses.
    async fn call<T: serde::de::DeserializeOwned>(
        &self,
        doing: &str,
        request: reqwest::RequestBuilder,
    ) -> Result<T, Failure> {
        let response = request.send().await.map_err(|error| {
            Failure::Other(format!(
                "Pipewhere could not {doing} on Threads, so nothing was posted: {}",
                described(&error)
            ))
        })?;
        let status = response.status();
        let body = response.bytes().await.unwrap_or_default();
        if !status.is_success() {
            return Err(match serde_json::from_slice::<GraphError>(&body) {
                Ok(GraphError { error }) if error.code == Some(INVALID_TOKEN) => Failure::Revoked,
                Ok(GraphError { error }) => Failure::Other(format!(
                    "Threads refused to {doing} with {status}, so nothing was posted: {}",
                    shortened(&error.message)
                )),
                Err(_) => Failure::Other(format!(
                    "Threads refused to {doing} with {status}, so nothing was posted."
                )),
            });
        }
        serde_json::from_slice(&body).map_err(|_| {
            Failure::Other(format!(
                "Threads answered {status} to {doing} with a body Pipewhere cannot read, so nothing was posted."
            ))
        })
    }

    /// The post's address, if Threads gives one. The post exists either way,
    /// so a failure only leaves it without one.
    async fn permalink(&self, commit: &Commit, access: &Opened, media_id: &str) -> Option<String> {
        let read = async {
            let response = self
                .threads
                .http
                .get(self.threads.graph(&format!("v1.0/{media_id}")))
                .query(&[("fields", "permalink")])
                .bearer_auth(&access.token)
                .send()
                .await?
                .error_for_status()?;
            response.json::<Permalink>().await
        };
        let text = match read.await {
            Ok(Permalink {
                permalink: Some(text),
            }) => text,
            Ok(Permalink { permalink: None }) => return None,
            Err(error) => {
                tracing::warn!(
                    channel_id = commit.channel_id,
                    remote_id = media_id,
                    "the post's address could not be read: {}",
                    described(&error)
                );
                return None;
            }
        };
        match Url::parse(&text) {
            Ok(url) if matches!(url.scheme(), "http" | "https") => Some(String::from(url)),
            _ => {
                tracing::warn!(
                    channel_id = commit.channel_id,
                    remote_id = media_id,
                    "Threads answered a post address that is not http or https, so it is dropped"
                );
                None
            }
        }
    }

    /// Shows that the channel cannot publish, per 00004 D9. Failing to record
    /// it leaves the publication's reason as the only sign, so it is logged.
    async fn revoke(&self, channel_id: &str) {
        let revoked =
            sqlx::query("UPDATE pipewhere.channel SET status = 'access_revoked' WHERE id = $1")
                .bind(channel_id)
                .execute(&self.db)
                .await;
        if let Err(error) = revoked {
            tracing::error!(
                channel_id,
                "a revoked channel's status was not recorded: {error}"
            );
        }
    }
}

fn revoked_reason(handle: &str) -> String {
    format!(
        "Threads no longer accepts Pipewhere's access to {handle}, so nothing was posted. Connect the account again, then retry."
    )
}

fn refused(reason: impl Into<String>) -> CommitResult {
    CommitResult::Refused {
        reason: reason.into(),
    }
}

fn ambiguous(reason: impl Into<String>) -> CommitResult {
    CommitResult::Ambiguous {
        reason: reason.into(),
    }
}
