//! A publication's run, per 00003 D6, D7, and D8: the steps Worker takes through
//! Restate, here so that it writes through the same application layer as API.

use std::future::Future;
use std::time::Duration;

use sqlx::{PgConnection, PgPool};

use crate::channels::Provider;
use crate::ids::new_id;
use crate::publications::{AttemptResult, PublicationState, deadline};

const MISSED_ITS_TIME: &str =
    "Missed its time: its provider commit had not started by its deadline.";
/// How long a post may take before its outcome is unknown, per 00003 D19.
/// Restate asks an invocation that stays silent for a minute to suspend, so a
/// call ends well within that and its answer is recorded first.
pub const PUBLISH_LIMIT: Duration = Duration::from_secs(30);

// A provider's error is shown to the operator as part of a reason.
const ERROR_CHARACTERS: usize = 300;

const STOPPED_DURING_COMMIT: &str = "Pipewhere stopped while the commit may have started. A post may exist, so check the provider before resolving this publication.";

/// What a provider is asked to post.
#[derive(sqlx::FromRow)]
pub struct Commit {
    pub provider: Provider,
    pub body: String,
    pub publication_id: String,
    pub channel_id: String,
    /// The running attempt, which a provider's preparation belongs to.
    pub attempt_id: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum CommitResult {
    Published {
        remote_id: String,
        remote_url: Option<String>,
    },
    /// Known to have done nothing, and should not run again.
    Refused { reason: String },
    /// A post may exist.
    Ambiguous { reason: String },
}

/// What a provider's preparation did, per 00008 D5.
#[derive(Debug, PartialEq, Eq)]
pub enum Preparation {
    /// The commit can go ahead in this step.
    Ready,
    /// The preparation made progress, and the commit waits for another step.
    Pending,
    /// Nothing was posted, and the attempt fails.
    Refused { reason: String },
}

pub trait Adapter: Sync {
    /// Work before the commit that posts nothing, such as Threads' container.
    /// A step can repeat it, so it must be safe to run again.
    fn prepare(&self, _commit: &Commit) -> impl Future<Output = Preparation> + Send {
        std::future::ready(Preparation::Ready)
    }

    fn commit(&self, commit: &Commit) -> impl Future<Output = CommitResult> + Send;
}

/// Refuses every commit, for a provider Pipewhere cannot publish to yet, per
/// 00003 D8.
pub struct NoAdapter;

impl Adapter for NoAdapter {
    async fn commit(&self, commit: &Commit) -> CommitResult {
        let provider = match commit.provider {
            Provider::Mastodon => "Mastodon",
            Provider::Threads => "Threads",
        };
        CommitResult::Refused {
            reason: format!("Pipewhere cannot publish to {provider} yet."),
        }
    }
}

/// Takes the next step of a publication's run. The run takes another step only
/// when this answers `preparing`.
pub async fn step(
    db: &PgPool,
    adapter: &impl Adapter,
    publication_id: &str,
) -> Result<PublicationState, sqlx::Error> {
    match read_state(db, publication_id).await? {
        PublicationState::Scheduled => claim(db, publication_id).await,
        PublicationState::Preparing => prepare(db, adapter, publication_id).await,
        state => settle(db, publication_id, state).await,
    }
}

// Each step's work ends within a minute, per PUBLISH_LIMIT, so a preparation
// that answers `Pending` leaves the commit to a step of its own.
//
// A publication past its deadline reads as unprepared, so the commit step fails
// it without preparing anything.
async fn prepare(
    db: &PgPool,
    adapter: &impl Adapter,
    publication_id: &str,
) -> Result<PublicationState, sqlx::Error> {
    let unprepared: Option<Commit> = sqlx::query_as(concat!(
        "SELECT c.provider, p.body, p.id AS publication_id, c.id AS channel_id,
             a.id AS attempt_id
         FROM pipewhere.publication p
         JOIN pipewhere.channel c ON c.id = p.channel_id
         JOIN pipewhere.publication_attempt a ON a.publication_id = p.id AND a.result IS NULL
         WHERE p.id = $1 AND p.state = 'preparing' AND clock_timestamp() <= ",
        deadline!()
    ))
    .bind(publication_id)
    .fetch_optional(db)
    .await?;
    let Some(unprepared) = unprepared else {
        return commit(db, adapter, publication_id).await;
    };
    match adapter.prepare(&unprepared).await {
        Preparation::Ready => commit(db, adapter, publication_id).await,
        Preparation::Pending => Ok(PublicationState::Preparing),
        Preparation::Refused { reason } => {
            let ending = Ending::failed(reason);
            let only_attempt = Some(unprepared.attempt_id.as_str());
            let from = PublicationState::Preparing;
            if end_run(db, publication_id, from, only_attempt, &ending).await? {
                return Ok(ending.state);
            }
            let state = read_state(db, publication_id).await?;
            settle(db, publication_id, state).await
        }
    }
}

async fn read_state(db: &PgPool, publication_id: &str) -> Result<PublicationState, sqlx::Error> {
    sqlx::query_scalar("SELECT state FROM pipewhere.publication WHERE id = $1")
        .bind(publication_id)
        .fetch_one(db)
        .await
}

// A run can outlive the time it was sent for, when the operator moves the
// planned time later or a retry sets a later one, so the claim checks that time.
//
// A claim that changes no row lost to another run, a cancel, or such an edit,
// so it answers the state it found, which stops the run.
async fn claim(db: &PgPool, publication_id: &str) -> Result<PublicationState, sqlx::Error> {
    let mut tx = db.begin().await?;
    let claimed: Option<PublicationState> = sqlx::query_scalar(concat!(
        "UPDATE pipewhere.publication
         SET state = CASE WHEN now() <= ",
        deadline!(),
        " THEN 'preparing' ELSE 'failed' END
         WHERE id = $1 AND state = 'scheduled' AND planned_at <= now()
         RETURNING state"
    ))
    .bind(publication_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(state) = claimed else {
        return Ok(PublicationState::Scheduled);
    };
    let (result, reason) = match state {
        PublicationState::Failed => (Some(AttemptResult::Failed), Some(MISSED_ITS_TIME)),
        _ => (None, None),
    };
    sqlx::query(
        "INSERT INTO pipewhere.publication_attempt
             (id, publication_id, result, reason, started_at, ended_at)
         VALUES ($1, $2, $3, $4, now(), CASE WHEN $3 IS NOT NULL THEN now() END)",
    )
    .bind(new_id("publication_attempt"))
    .bind(publication_id)
    .bind(result)
    .bind(reason)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(state)
}

enum CommitClaim {
    Claimed(Commit),
    NotClaimed(PublicationState),
}

async fn commit(
    db: &PgPool,
    adapter: &impl Adapter,
    publication_id: &str,
) -> Result<PublicationState, sqlx::Error> {
    let claimed = match claim_commit(db, publication_id).await? {
        CommitClaim::Claimed(claimed) => claimed,
        CommitClaim::NotClaimed(state) => return settle(db, publication_id, state).await,
    };
    let ending = match adapter.commit(&claimed).await {
        CommitResult::Published {
            remote_id,
            remote_url,
        } => Ending {
            state: PublicationState::Published,
            result: AttemptResult::Published,
            reason: None,
            remote_id: Some(remote_id),
            remote_url,
        },
        CommitResult::Refused { reason } => Ending::failed(reason),
        CommitResult::Ambiguous { reason } => Ending::outcome_unknown(reason),
    };
    let recorded = end_run(
        db,
        publication_id,
        PublicationState::Publishing,
        Some(&claimed.attempt_id),
        &ending,
    )
    .await;
    // The publication holds no record of this answer, so the log is the only
    // one, and a post it names may exist.
    if !matches!(recorded, Ok(true)) {
        tracing::error!(
            publication_id,
            result = ?ending.result,
            reason = ending.reason,
            remote_id = ending.remote_id,
            remote_url = ending.remote_url,
            "a provider commit's result was not recorded"
        );
    }
    if recorded? {
        return Ok(ending.state);
    }
    // Another execution ended this attempt, and what the publication holds now
    // may be a later run's. Answering the state this step left stops the run.
    Ok(PublicationState::Publishing)
}

// This commits before the provider is called, so a cancel racing it either
// cancels first or answers 409, per 00002 D16.
//
// A row lock's owner can roll back, and PostgreSQL then does not check a waiting
// update's conditions again. So the lock comes first, and the deadline is read
// from the clock once it is held. Holding it also keeps a missed deadline this
// run's: nothing can retry and claim the publication before it fails.
async fn claim_commit(db: &PgPool, publication_id: &str) -> Result<CommitClaim, sqlx::Error> {
    let mut tx = db.begin().await?;
    let state: PublicationState =
        sqlx::query_scalar("SELECT state FROM pipewhere.publication WHERE id = $1 FOR UPDATE")
            .bind(publication_id)
            .fetch_one(&mut *tx)
            .await?;
    if state != PublicationState::Preparing {
        tx.commit().await?;
        return Ok(CommitClaim::NotClaimed(state));
    }
    let claimed: Option<Commit> = sqlx::query_as(concat!(
        "UPDATE pipewhere.publication p SET state = 'publishing'
         FROM pipewhere.channel c, pipewhere.publication_attempt a
         WHERE p.id = $1 AND c.id = p.channel_id
             AND a.publication_id = p.id AND a.result IS NULL
             AND clock_timestamp() <= ",
        deadline!(),
        " RETURNING c.provider, p.body, p.id AS publication_id, c.id AS channel_id,
             a.id AS attempt_id"
    ))
    .bind(publication_id)
    .fetch_optional(&mut *tx)
    .await?;
    let claim = match claimed {
        Some(claimed) => CommitClaim::Claimed(claimed),
        // With no running attempt, this fails rather than call a provider whose
        // answer nothing could record.
        None => {
            let ending = Ending::failed(MISSED_ITS_TIME);
            end_attempt_and_move(&mut tx, publication_id, state, None, &ending).await?;
            CommitClaim::NotClaimed(ending.state)
        }
    };
    tx.commit().await?;
    Ok(claim)
}

struct Ending {
    state: PublicationState,
    result: AttemptResult,
    reason: Option<String>,
    remote_id: Option<String>,
    remote_url: Option<String>,
}

impl Ending {
    fn failed(reason: impl Into<String>) -> Self {
        Self {
            state: PublicationState::Failed,
            result: AttemptResult::Failed,
            reason: Some(reason.into()),
            remote_id: None,
            remote_url: None,
        }
    }

    fn outcome_unknown(reason: impl Into<String>) -> Self {
        Self {
            state: PublicationState::OutcomeUnknown,
            result: AttemptResult::OutcomeUnknown,
            reason: Some(reason.into()),
            remote_id: None,
            remote_url: None,
        }
    }
}

/// Ends the run from the state it found, without calling the adapter. A race
/// can change that state before the ending applies, so it then reads it again.
async fn settle(
    db: &PgPool,
    publication_id: &str,
    mut state: PublicationState,
) -> Result<PublicationState, sqlx::Error> {
    loop {
        let ending = match state {
            // 00003 D6 runs one invocation per publication at a time, so this
            // is an earlier execution's claim, and that execution was
            // interrupted.
            PublicationState::Publishing => Ending::outcome_unknown(STOPPED_DURING_COMMIT),
            PublicationState::Cancelled => {
                // A publication cancelled while `scheduled` never had an attempt.
                sqlx::query(
                    "UPDATE pipewhere.publication_attempt
                     SET result = $2, ended_at = now()
                     WHERE publication_id = $1 AND result IS NULL",
                )
                .bind(publication_id)
                .bind(AttemptResult::Cancelled)
                .execute(db)
                .await?;
                return Ok(PublicationState::Cancelled);
            }
            state => return Ok(state),
        };
        if end_run(db, publication_id, state, None, &ending).await? {
            return Ok(ending.state);
        }
        state = read_state(db, publication_id).await?;
    }
}

async fn end_run(
    db: &PgPool,
    publication_id: &str,
    from: PublicationState,
    only_attempt: Option<&str>,
    ending: &Ending,
) -> Result<bool, sqlx::Error> {
    let mut tx = db.begin().await?;
    let moved = end_attempt_and_move(&mut tx, publication_id, from, only_attempt, ending).await?;
    tx.commit().await?;
    Ok(moved)
}

/// Moves the publication and ends its attempt, for one transaction per 00002
/// D19. Answers false when the publication had left `from`, or when
/// `only_attempt` names an attempt that has already ended.
async fn end_attempt_and_move(
    tx: &mut PgConnection,
    publication_id: &str,
    from: PublicationState,
    only_attempt: Option<&str>,
    ending: &Ending,
) -> Result<bool, sqlx::Error> {
    let moved = sqlx::query(
        "UPDATE pipewhere.publication SET state = $3, remote_id = $4, remote_url = $5
         WHERE id = $1 AND state = $2 AND ($6::text IS NULL OR EXISTS (
             SELECT 1 FROM pipewhere.publication_attempt WHERE id = $6 AND result IS NULL
         ))",
    )
    .bind(publication_id)
    .bind(from)
    .bind(ending.state)
    .bind(&ending.remote_id)
    .bind(&ending.remote_url)
    .bind(only_attempt)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    if !moved {
        return Ok(false);
    }
    // `fetch_one` fails on a publication with no running attempt, which rolls
    // the move back rather than leave a failure with no reason.
    sqlx::query(
        "UPDATE pipewhere.publication_attempt
         SET result = $2, reason = $3, ended_at = now()
         WHERE publication_id = $1 AND result IS NULL
         RETURNING id",
    )
    .bind(publication_id)
    .bind(ending.result)
    .bind(&ending.reason)
    .fetch_one(&mut *tx)
    .await?;
    Ok(true)
}

/// A failed request with its causes. reqwest's own text names the request,
/// not why it failed, such as a refused connection or a bad certificate.
pub(crate) fn described(error: &reqwest::Error) -> String {
    let mut text = error.to_string();
    let mut cause = std::error::Error::source(error);
    while let Some(error) = cause {
        text.push_str(": ");
        text.push_str(&error.to_string());
        cause = error.source();
    }
    text
}

/// A provider's error, as a reason can hold it. PostgreSQL text cannot hold
/// U+0000, and a reason that cannot be stored leaves the post's outcome
/// unrecorded.
pub(crate) fn shortened(error: &str) -> String {
    let error: String = error.chars().filter(|&c| c != '\0').collect();
    if error.chars().count() <= ERROR_CHARACTERS {
        return error;
    }
    let mut short: String = error.chars().take(ERROR_CHARACTERS).collect();
    short.push('…');
    short
}
