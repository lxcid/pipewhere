//! Publishing to Threads, per 00008 D2 and D5 to D7, against a fake Threads.
//! The tests take the steps Worker takes, so the container is made in a
//! preparing step and published in the commit step after it.

mod support;

use std::sync::Arc;
use std::time::Duration;

use pipewhere_api::credentials::Credentials;
use pipewhere_api::ids::new_id;
use pipewhere_api::mastodon::PUBLISH_LIMIT;
use pipewhere_api::publications::PublicationState::{
    self, Failed, OutcomeUnknown, Preparing, Published,
};
use pipewhere_api::runs::step;
use pipewhere_api::threads::ThreadsAdapter;
use reqwest::StatusCode;
use support::threads::{FakeThreads, STAN, link};
use support::{CREDENTIALS_KEY, Instance};

struct Linked {
    instance: Instance,
    fake: FakeThreads,
    organization_id: String,
    channel_id: String,
    token: String,
}

impl Linked {
    async fn start() -> Self {
        let instance = Instance::start().await;
        let fake = FakeThreads::start().await;
        let owner = instance.sign_up("owner@example.com").await;
        let organization_id = instance.create_organization(&owner, "acme").await;
        let (channel_id, token) = link(&instance.api_db, &organization_id, &fake, &STAN).await;
        Self {
            instance,
            fake,
            organization_id,
            channel_id,
            token,
        }
    }

    fn adapter(&self, limit: Duration) -> ThreadsAdapter {
        ThreadsAdapter {
            db: self.instance.api_db.clone(),
            credentials: Arc::new(Credentials::from_hex(CREDENTIALS_KEY).unwrap()),
            threads: self.fake.client(),
            limit,
        }
    }

    /// A due publication on the channel, claimed, as the claim step leaves it.
    async fn publication(&self) -> String {
        let db = &self.instance.api_db;
        let content_id = new_id("content");
        let id = new_id("publication");
        sqlx::query(
            "INSERT INTO pipewhere.content (id, organization_id, body) VALUES ($1, $2, 'Source')",
        )
        .bind(&content_id)
        .bind(&self.organization_id)
        .execute(db)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO pipewhere.publication
                 (id, organization_id, channel_id, content_id, body, state, planned_at, tolerance_seconds)
             VALUES ($1, $2, $3, $4, 'Hello from Pipewhere', 'preparing', now(), 600)",
        )
        .bind(&id)
        .bind(&self.organization_id)
        .bind(&self.channel_id)
        .bind(&content_id)
        .execute(db)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO pipewhere.publication_attempt (id, publication_id, started_at)
             VALUES ($1, $2, now())",
        )
        .bind(new_id("publication_attempt"))
        .bind(&id)
        .execute(db)
        .await
        .unwrap();
        id
    }

    async fn step(&self, id: &str) -> PublicationState {
        step(&self.instance.api_db, &self.adapter(PUBLISH_LIMIT), id)
            .await
            .unwrap()
    }

    /// The attempt's result and reason, and the publication's remote id and
    /// address.
    async fn outcome(
        &self,
        id: &str,
    ) -> (
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    ) {
        sqlx::query_as(
            "SELECT a.result::text, a.reason, p.remote_id, p.remote_url
             FROM pipewhere.publication p
             JOIN pipewhere.publication_attempt a ON a.publication_id = p.id
             WHERE p.id = $1",
        )
        .bind(id)
        .fetch_one(&self.instance.admin)
        .await
        .unwrap()
    }

    async fn reason(&self, id: &str) -> String {
        self.outcome(id).await.1.unwrap()
    }

    async fn channel_status(&self) -> String {
        sqlx::query_scalar("SELECT status FROM pipewhere.channel WHERE id = $1")
            .bind(&self.channel_id)
            .fetch_one(&self.instance.admin)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn a_publication_is_prepared_in_one_step_and_published_in_the_next() {
    let linked = Linked::start().await;
    let id = linked.publication().await;

    assert_eq!(linked.step(&id).await, Preparing);
    assert_eq!(linked.fake.containers(), 1);
    assert_eq!(linked.fake.publish_requests(), 0);

    assert_eq!(linked.step(&id).await, Published);
    let posts = linked.fake.posts();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].user_id, STAN.id);
    assert_eq!(posts[0].text, "Hello from Pipewhere");
    assert_eq!(
        linked.outcome(&id).await,
        (
            Some("published".to_owned()),
            None,
            Some(posts[0].id.clone()),
            Some(format!("{}@stan/post/{}", linked.fake.url, posts[0].id)),
        )
    );
    assert_eq!(linked.fake.containers(), 1);
    assert_eq!(linked.channel_status().await, "active");
    linked.instance.close().await;
}

#[tokio::test]
async fn the_preparing_step_waits_while_threads_processes_the_container() {
    let linked = Linked::start().await;
    linked.fake.process_for(2);
    let id = linked.publication().await;

    assert_eq!(linked.step(&id).await, Preparing);
    assert_eq!(linked.step(&id).await, Published);
    assert_eq!(linked.fake.containers(), 1);
    linked.instance.close().await;
}

/// A step can repeat after a crash, so it checks the container it made
/// rather than make another.
#[tokio::test]
async fn a_repeated_preparing_step_checks_the_container_it_made() {
    let linked = Linked::start().await;
    let id = linked.publication().await;

    assert_eq!(linked.step(&id).await, Preparing);
    sqlx::query("UPDATE pipewhere.threads_container SET ready = false")
        .execute(&linked.instance.admin)
        .await
        .unwrap();
    assert_eq!(linked.step(&id).await, Preparing);
    assert_eq!(linked.step(&id).await, Published);
    assert_eq!(linked.fake.containers(), 1);
    assert_eq!(linked.fake.posts().len(), 1);
    linked.instance.close().await;
}

#[tokio::test]
async fn a_profile_at_its_daily_cap_fails_with_a_reason_that_names_it() {
    let linked = Linked::start().await;
    linked.fake.use_quota(250);
    let id = linked.publication().await;

    assert_eq!(linked.step(&id).await, Failed);
    assert_eq!(
        linked.reason(&id).await,
        "@stan reached Threads' cap of 250 posts in 24 hours, so nothing was posted. Retry once the oldest of those posts is a day old."
    );
    assert_eq!(linked.fake.containers(), 0);
    linked.instance.close().await;
}

#[tokio::test]
async fn a_container_threads_cannot_process_fails_before_the_commit() {
    let linked = Linked::start().await;
    linked
        .fake
        .container_status("ERROR", "The text is too long.");
    let id = linked.publication().await;

    assert_eq!(linked.step(&id).await, Failed);
    assert_eq!(
        linked.reason(&id).await,
        "Threads could not process the post, so nothing was posted. It reported ERROR: The text is too long."
    );
    assert_eq!(linked.fake.publish_requests(), 0);
    linked.instance.close().await;
}

#[tokio::test]
async fn an_expired_token_fails_the_publication_and_revokes_the_channel() {
    let linked = Linked::start().await;
    sqlx::query(
        "UPDATE pipewhere.threads_channel SET token_expires_at = now() - interval '1 minute'",
    )
    .execute(&linked.instance.admin)
    .await
    .unwrap();
    let id = linked.publication().await;

    assert_eq!(linked.step(&id).await, Failed);
    assert_eq!(
        linked.reason(&id).await,
        "Pipewhere's access to @stan on Threads expired, so nothing was posted. Connect the account again, then retry."
    );
    assert_eq!(linked.fake.containers(), 0);
    assert_eq!(linked.channel_status().await, "access_revoked");
    linked.instance.close().await;
}

#[tokio::test]
async fn a_token_threads_stops_accepting_revokes_the_channel() {
    let linked = Linked::start().await;
    let id = linked.publication().await;

    assert_eq!(linked.step(&id).await, Preparing);
    linked.fake.revoke(&linked.token);
    assert_eq!(linked.step(&id).await, Failed);
    assert_eq!(
        linked.reason(&id).await,
        "Threads no longer accepts Pipewhere's access to @stan, so nothing was posted. Connect the account again, then retry."
    );
    assert_eq!(linked.channel_status().await, "access_revoked");

    // Revoked before preparing, the publication fails the same way.
    sqlx::query("UPDATE pipewhere.channel SET status = 'active'")
        .execute(&linked.instance.admin)
        .await
        .unwrap();
    let id = linked.publication().await;
    assert_eq!(linked.step(&id).await, Failed);
    assert_eq!(linked.channel_status().await, "access_revoked");
    linked.instance.close().await;
}

#[tokio::test]
async fn a_refused_publish_fails_with_threads_message() {
    let linked = Linked::start().await;
    linked.fake.respond(
        StatusCode::BAD_REQUEST,
        r#"{"error":{"message":"The user has reached the publishing limit.","type":"OAuthException","code":4}}"#,
    );
    let id = linked.publication().await;

    assert_eq!(linked.step(&id).await, Preparing);
    assert_eq!(linked.step(&id).await, Failed);
    assert_eq!(
        linked.reason(&id).await,
        "Threads refused the post with 400 Bad Request: The user has reached the publishing limit."
    );
    linked.instance.close().await;
}

/// 00008 D2: a publish whose answer is unknown is never sent again.
#[tokio::test]
async fn a_server_error_on_publish_leaves_the_outcome_unknown_and_never_publishes_again() {
    let linked = Linked::start().await;
    linked.fake.respond(StatusCode::INTERNAL_SERVER_ERROR, "");
    let id = linked.publication().await;

    assert_eq!(linked.step(&id).await, Preparing);
    assert_eq!(linked.step(&id).await, OutcomeUnknown);
    assert_eq!(
        linked.reason(&id).await,
        "Threads answered 500 Internal Server Error. A post may exist, so check @stan before resolving this publication."
    );
    assert_eq!(linked.step(&id).await, OutcomeUnknown);
    assert_eq!(linked.fake.publish_requests(), 1);
    linked.instance.close().await;
}

#[tokio::test]
async fn a_publish_with_no_answer_in_time_leaves_the_outcome_unknown() {
    let linked = Linked::start().await;
    linked.fake.post_then_hold();
    let id = linked.publication().await;
    let adapter = linked.adapter(Duration::from_millis(500));

    let db = &linked.instance.api_db;
    assert_eq!(step(db, &adapter, &id).await.unwrap(), Preparing);
    assert_eq!(step(db, &adapter, &id).await.unwrap(), OutcomeUnknown);
    assert_eq!(
        linked.reason(&id).await,
        "Threads did not answer within 500ms. A post may exist, so check @stan before resolving this publication."
    );
    assert_eq!(linked.fake.posts().len(), 1);
    linked.instance.close().await;
}
