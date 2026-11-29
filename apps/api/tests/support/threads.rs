//! Threads on a local port, answering as Meta's Threads API documents:
//!
//! - `POST /oauth/access_token`: an authorization code works once, for the app
//!   and redirect address it was issued to, and answers an hour-long token.
//! - `GET /access_token`: `th_exchange_token` trades that token, with the app's
//!   secret, for a long-lived one.
//! - `GET /v1.0/me`: the token's profile.
//! - `GET /v1.0/{user-id}/threads_publishing_limit`: the profile's use of its
//!   250 posts a day.
//! - `POST /v1.0/{user-id}/threads`: makes a text container, which posts
//!   nothing.
//! - `GET /v1.0/{id}`: a container's `status`, or a post's `permalink`.
//! - `POST /v1.0/{user-id}/threads_publish`: posts a container.
//!
//! A token Threads does not accept answers 400 with error code 190.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use pipewhere_api::credentials::Credentials;
use pipewhere_api::ids::new_id;
use pipewhere_api::threads::{Threads, ThreadsApp};
use reqwest::Url;
use serde_json::json;
use sqlx::PgPool;

pub const APP_ID: &str = "1234567890";
pub const APP_SECRET: &str = "app-secret";

/// Seconds a long-lived token lasts: 60 days.
pub const LONG_LIVED: i64 = 5_184_000;

#[derive(Clone)]
pub struct Profile {
    pub id: &'static str,
    pub username: &'static str,
}

pub const STAN: Profile = Profile {
    id: "17841400000000001",
    username: "stan",
};

pub struct FakeThreads {
    pub url: Url,
    state: Arc<Mutex<Fake>>,
}

#[derive(Default)]
struct Fake {
    url: String,
    codes: HashMap<String, Issued>,
    issued: usize,
    short_tokens: HashMap<String, Profile>,
    tokens: HashMap<String, Profile>,
    containers: Vec<Container>,
    posts: Vec<Posted>,
    quota_usage: i64,
    /// How many status checks answer `IN_PROGRESS` before `FINISHED`.
    processing_checks: usize,
    container_status: Option<(String, String)>,
    publish: Publish,
    publish_requests: usize,
    /// Answers every container request with this, and makes none.
    refuse_containers: Option<(StatusCode, String)>,
    /// Answers every post's `permalink` with this.
    permalink: Option<String>,
}

struct Issued {
    redirect_uri: String,
    profile: Profile,
}

struct Container {
    id: String,
    user_id: &'static str,
    text: String,
    checks: usize,
}

/// A post Threads published.
#[derive(Clone, Debug)]
pub struct Posted {
    pub id: String,
    pub user_id: &'static str,
    pub container_id: String,
    pub text: String,
}

#[derive(Clone, Default)]
enum Publish {
    #[default]
    Post,
    /// Posts, then holds the answer open, as a call whose answer is lost.
    PostThenHold,
    /// Answers this, and posts nothing.
    Respond(StatusCode, String),
}

impl FakeThreads {
    pub async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let state = Arc::new(Mutex::new(Fake {
            url: url.to_string(),
            ..Fake::default()
        }));
        let app = Router::new()
            .route("/oauth/access_token", post(exchange_code))
            .route("/access_token", get(exchange_token))
            .route("/v1.0/me", get(me))
            .route("/v1.0/{id}", get(read_object))
            .route("/v1.0/{user}/threads", post(create_container))
            .route("/v1.0/{user}/threads_publish", post(publish))
            .route("/v1.0/{user}/threads_publishing_limit", get(limit))
            .with_state(state.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        Self { url, state }
    }

    /// API's client for this fake, with the test's Meta app.
    pub fn client(&self) -> Threads {
        Threads::local(
            &self.url,
            Some(ThreadsApp {
                id: APP_ID.to_owned(),
                secret: APP_SECRET.to_owned(),
            }),
        )
    }

    /// What Threads' approval page does when `profile` approves: checks the
    /// request names the app, then issues a code. Answers the code and the
    /// `state` the redirect hands back.
    pub fn approve(&self, authorize_url: &str, profile: &Profile) -> (String, String) {
        let url = Url::parse(authorize_url).unwrap();
        assert_eq!(url.path(), "/oauth/authorize");
        let query: HashMap<String, String> = url.query_pairs().into_owned().collect();
        assert_eq!(query["client_id"], APP_ID);
        assert_eq!(query["response_type"], "code");
        assert_eq!(query["scope"], "threads_basic,threads_content_publish");
        let mut fake = self.state.lock().unwrap();
        fake.issued += 1;
        let code = format!("code-{}", fake.issued);
        fake.codes.insert(
            code.clone(),
            Issued {
                redirect_uri: query["redirect_uri"].clone(),
                profile: profile.clone(),
            },
        );
        (code, query["state"].clone())
    }

    /// The long-lived token the `n`th code was traded for.
    pub fn token_for(&self, code_number: usize) -> String {
        format!("long-{code_number}")
    }

    /// A long-lived token for `profile`, as if it had approved Pipewhere earlier.
    pub fn grant(&self, profile: &Profile) -> String {
        let mut fake = self.state.lock().unwrap();
        let token = format!("granted-{}", fake.tokens.len());
        fake.tokens.insert(token.clone(), profile.clone());
        token
    }

    pub fn revoke(&self, token: &str) {
        self.state.lock().unwrap().tokens.remove(token);
    }

    pub fn posts(&self) -> Vec<Posted> {
        self.state.lock().unwrap().posts.clone()
    }

    pub fn containers(&self) -> usize {
        self.state.lock().unwrap().containers.len()
    }

    pub fn publish_requests(&self) -> usize {
        self.state.lock().unwrap().publish_requests
    }

    pub fn use_quota(&self, used: i64) {
        self.state.lock().unwrap().quota_usage = used;
    }

    pub fn process_for(&self, checks: usize) {
        self.state.lock().unwrap().processing_checks = checks;
    }

    /// Answers every status check with `status` and `error_message`.
    pub fn container_status(&self, status: &str, error_message: &str) {
        self.state.lock().unwrap().container_status =
            Some((status.to_owned(), error_message.to_owned()));
    }

    pub fn post_then_hold(&self) {
        self.state.lock().unwrap().publish = Publish::PostThenHold;
    }

    /// Answers every container request with `status` and `body`, and makes
    /// none.
    pub fn refuse_containers(&self, status: StatusCode, body: &str) {
        self.state.lock().unwrap().refuse_containers = Some((status, body.to_owned()));
    }

    /// Answers every permalink request with `permalink`.
    pub fn answer_permalink(&self, permalink: &str) {
        self.state.lock().unwrap().permalink = Some(permalink.to_owned());
    }

    /// Answers every `threads_publish` with `status` and `body`, and posts
    /// nothing.
    pub fn respond(&self, status: StatusCode, body: &str) {
        self.state.lock().unwrap().publish = Publish::Respond(status, body.to_owned());
    }
}

/// Links `profile` to the organization as an active Threads channel, as
/// connecting it would, and answers the channel's id and its token.
pub async fn link(
    db: &PgPool,
    organization_id: &str,
    fake: &FakeThreads,
    profile: &Profile,
) -> (String, String) {
    let credentials = Credentials::from_hex(super::CREDENTIALS_KEY).unwrap();
    let token = fake.grant(profile);
    let channel_id = new_id("channel");
    sqlx::query(
        "INSERT INTO pipewhere.channel (id, organization_id, provider, handle, status)
         VALUES ($1, $2, 'threads', $3, 'active')",
    )
    .bind(&channel_id)
    .bind(organization_id)
    .bind(format!("@{}", profile.username))
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO pipewhere.threads_channel (channel_id, user_id, access_token, token_expires_at)
         VALUES ($1, $2, $3, now() + interval '60 days')",
    )
    .bind(&channel_id)
    .bind(profile.id)
    .bind(credentials.seal(&channel_id, &token))
    .execute(db)
    .await
    .unwrap();
    (channel_id, token)
}

fn invalid_token() -> Response {
    graph_error(
        StatusCode::BAD_REQUEST,
        190,
        "Error validating access token",
    )
}

fn graph_error(status: StatusCode, code: i64, message: &str) -> Response {
    (
        status,
        Json(json!({ "error": { "message": message, "type": "OAuthException", "code": code, "fbtrace_id": "A1" } })),
    )
        .into_response()
}

fn bearer(fake: &Fake, headers: &HeaderMap) -> Option<Profile> {
    headers
        .get("authorization")
        .and_then(|value| value.to_str().ok()?.strip_prefix("Bearer "))
        .and_then(|token| fake.tokens.get(token))
        .cloned()
}

async fn exchange_code(
    State(state): State<Arc<Mutex<Fake>>>,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let mut fake = state.lock().unwrap();
    let issued = fake.codes.get(&form["code"]).filter(|issued| {
        form["grant_type"] == "authorization_code"
            && form["client_id"] == APP_ID
            && form["client_secret"] == APP_SECRET
            && issued.redirect_uri == form["redirect_uri"]
    });
    let Some(issued) = issued else {
        return graph_error(
            StatusCode::BAD_REQUEST,
            100,
            "Invalid verification code format.",
        );
    };
    let profile = issued.profile.clone();
    let number = form["code"].trim_start_matches("code-").to_owned();
    fake.codes.remove(&form["code"]);
    let token = format!("short-{number}");
    fake.short_tokens.insert(token.clone(), profile.clone());
    Json(json!({ "access_token": token, "user_id": profile.id })).into_response()
}

async fn exchange_token(
    State(state): State<Arc<Mutex<Fake>>>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let mut fake = state.lock().unwrap();
    let short = &query["access_token"];
    let profile = fake.short_tokens.get(short).cloned().filter(|_| {
        query["grant_type"] == "th_exchange_token" && query["client_secret"] == APP_SECRET
    });
    let Some(profile) = profile else {
        return invalid_token();
    };
    let token = short.replace("short-", "long-");
    fake.tokens.insert(token.clone(), profile);
    Json(json!({ "access_token": token, "token_type": "bearer", "expires_in": LONG_LIVED }))
        .into_response()
}

async fn me(State(state): State<Arc<Mutex<Fake>>>, headers: HeaderMap) -> Response {
    let fake = state.lock().unwrap();
    match bearer(&fake, &headers) {
        Some(profile) => {
            Json(json!({ "id": profile.id, "username": profile.username })).into_response()
        }
        None => invalid_token(),
    }
}

async fn limit(
    State(state): State<Arc<Mutex<Fake>>>,
    Path(user): Path<String>,
    headers: HeaderMap,
) -> Response {
    let fake = state.lock().unwrap();
    match bearer(&fake, &headers) {
        Some(profile) if profile.id == user => Json(json!({
            "data": [{ "quota_usage": fake.quota_usage, "config": { "quota_total": 250, "quota_duration": 86400 } }]
        }))
        .into_response(),
        _ => invalid_token(),
    }
}

async fn create_container(
    State(state): State<Arc<Mutex<Fake>>>,
    Path(user): Path<String>,
    headers: HeaderMap,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let mut fake = state.lock().unwrap();
    let Some(profile) = bearer(&fake, &headers).filter(|profile| profile.id == user) else {
        return invalid_token();
    };
    if let Some((status, body)) = &fake.refuse_containers {
        return (*status, body.clone()).into_response();
    }
    assert_eq!(form["media_type"], "TEXT");
    let id = format!("container-{}", fake.containers.len());
    fake.containers.push(Container {
        id: id.clone(),
        user_id: profile.id,
        text: form["text"].clone(),
        checks: 0,
    });
    Json(json!({ "id": id })).into_response()
}

async fn read_object(
    State(state): State<Arc<Mutex<Fake>>>,
    Path(id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let mut fake = state.lock().unwrap();
    if bearer(&fake, &headers).is_none() {
        return invalid_token();
    }
    if let Some(post) = fake.posts.iter().find(|post| post.id == id) {
        assert_eq!(query["fields"], "permalink");
        let permalink = fake
            .permalink
            .clone()
            .unwrap_or_else(|| format!("{}@stan/post/{}", fake.url, post.id));
        return Json(json!({ "id": id, "permalink": permalink })).into_response();
    }
    assert_eq!(query["fields"], "status,error_message");
    let processing = fake.processing_checks;
    let forced = fake.container_status.clone();
    let published = fake.posts.iter().any(|post| post.container_id == id);
    let Some(container) = fake.containers.iter_mut().find(|c| c.id == id) else {
        return graph_error(StatusCode::BAD_REQUEST, 100, "Unsupported get request.");
    };
    container.checks += 1;
    let (status, error_message) = match forced {
        Some(forced) => forced,
        None if published => ("PUBLISHED".to_owned(), String::new()),
        None if container.checks <= processing => ("IN_PROGRESS".to_owned(), String::new()),
        None => ("FINISHED".to_owned(), String::new()),
    };
    Json(json!({ "id": id, "status": status, "error_message": error_message })).into_response()
}

async fn publish(
    State(state): State<Arc<Mutex<Fake>>>,
    Path(user): Path<String>,
    headers: HeaderMap,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let (answer, hold) = {
        let mut fake = state.lock().unwrap();
        fake.publish_requests += 1;
        let Some(profile) = bearer(&fake, &headers).filter(|profile| profile.id == user) else {
            return invalid_token();
        };
        if let Publish::Respond(status, body) = &fake.publish {
            return (*status, body.clone()).into_response();
        }
        let Some(container) = fake
            .containers
            .iter()
            .find(|c| c.id == form["creation_id"] && c.user_id == profile.id)
        else {
            return graph_error(
                StatusCode::BAD_REQUEST,
                24,
                "The requested resource does not exist",
            );
        };
        let posted = Posted {
            id: format!("1800{}", fake.posts.len()),
            user_id: profile.id,
            container_id: container.id.clone(),
            text: container.text.clone(),
        };
        let answer = json!({ "id": posted.id });
        fake.posts.push(posted);
        (answer, matches!(fake.publish, Publish::PostThenHold))
    };
    if hold {
        std::future::pending::<()>().await;
    }
    Json(answer).into_response()
}
