//! Connecting and reconnecting a Threads account, per 00008 D3 and D4, against
//! a fake Threads. The tests act as the operator's browser: they send the
//! authorization to Threads, approve it there, and hand back the code as Web's
//! redirect page does.

mod support;

use pipewhere_api::credentials::Credentials;
use reqwest::{Method, StatusCode};
use serde_json::json;
use support::threads::{FakeThreads, LONG_LIVED, Profile, STAN};
use support::{CREDENTIALS_KEY, Instance, WEB_URL, install_tls, ok_json, refusal};

struct Org {
    id: String,
    token: String,
}

async fn start() -> (Instance, FakeThreads) {
    install_tls();
    let fake = FakeThreads::start().await;
    let instance = Instance::start_with_threads(fake.client()).await;
    (instance, fake)
}

async fn organization(instance: &Instance, email: &str, slug: &str) -> Org {
    let owner = instance.sign_up(email).await;
    let id = instance.create_organization(&owner, slug).await;
    let token = instance.session_token(&owner).await;
    Org { id, token }
}

async fn authorize(instance: &Instance, org: &Org) -> reqwest::Response {
    let path = format!("/v1/orgs/{}/channels/threads/authorizations", org.id);
    instance
        .request(Method::POST, &path, Some(&org.token))
        .send()
        .await
        .unwrap()
}

async fn hand_back(
    instance: &Instance,
    org: &Org,
    authorization_id: &str,
    code: &str,
) -> reqwest::Response {
    let path = format!("/v1/orgs/{}/channels/threads", org.id);
    let body = json!({ "authorization_id": authorization_id, "code": code });
    instance.post(&path, Some(&org.token), body).await
}

async fn connect(
    instance: &Instance,
    org: &Org,
    fake: &FakeThreads,
    profile: &Profile,
) -> reqwest::Response {
    let authorization = ok_json(authorize(instance, org).await).await;
    let (code, state) = fake.approve(authorization["authorize_url"].as_str().unwrap(), profile);
    assert_eq!(state, authorization["id"]);
    hand_back(instance, org, &state, &code).await
}

async fn stored_token(instance: &Instance, channel_id: &str) -> (String, f64) {
    let (sealed, lasts): (Vec<u8>, f64) = sqlx::query_as(
        "SELECT access_token, extract(epoch FROM token_expires_at - now())::float8
         FROM pipewhere.threads_channel WHERE channel_id = $1",
    )
    .bind(channel_id)
    .fetch_one(&instance.admin)
    .await
    .unwrap();
    let credentials = Credentials::from_hex(CREDENTIALS_KEY).unwrap();
    (credentials.open(channel_id, &sealed).unwrap(), lasts)
}

#[tokio::test]
async fn connecting_an_account_makes_an_active_channel_with_its_long_lived_token() {
    let (instance, fake) = start().await;
    let org = organization(&instance, "owner@example.com", "personal").await;

    let response = authorize(&instance, &org).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let authorization = ok_json(response).await;
    let id = authorization["id"].as_str().unwrap();
    assert!(id.starts_with("tauth_"), "{id}");
    let url = reqwest::Url::parse(authorization["authorize_url"].as_str().unwrap()).unwrap();
    let query: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(query["redirect_uri"], format!("{WEB_URL}/connect/threads"));
    assert_eq!(query["state"], id);

    let (code, state) = fake.approve(url.as_str(), &STAN);
    let response = hand_back(&instance, &org, &state, &code).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let channel = ok_json(response).await;
    let channel_id = channel["id"].as_str().unwrap().to_owned();
    assert_eq!(
        channel,
        json!({
            "id": channel_id,
            "organization_id": org.id,
            "provider": "threads",
            "handle": "@stan",
            "status": "active",
        })
    );

    let (token, lasts) = stored_token(&instance, &channel_id).await;
    assert_eq!(token, fake.token_for(1));
    assert!((lasts - LONG_LIVED as f64).abs() < 60.0, "{lasts}");
    let user_id: String =
        sqlx::query_scalar("SELECT user_id FROM pipewhere.threads_channel WHERE channel_id = $1")
            .bind(&channel_id)
            .fetch_one(&instance.admin)
            .await
            .unwrap();
    assert_eq!(user_id, STAN.id);
    instance.close().await;
}

#[tokio::test]
async fn connecting_an_account_again_reconnects_its_channel() {
    let (instance, fake) = start().await;
    let org = organization(&instance, "owner@example.com", "personal").await;
    let first = ok_json(connect(&instance, &org, &fake, &STAN).await).await;
    let channel_id = first["id"].as_str().unwrap();
    sqlx::query("UPDATE pipewhere.channel SET status = 'access_revoked' WHERE id = $1")
        .bind(channel_id)
        .execute(&instance.admin)
        .await
        .unwrap();

    let response = connect(&instance, &org, &fake, &STAN).await;
    assert_eq!(response.status(), StatusCode::OK);
    let again = ok_json(response).await;
    assert_eq!(again["id"], channel_id);
    assert_eq!(again["status"], "active");
    assert_eq!(
        stored_token(&instance, channel_id).await.0,
        fake.token_for(2)
    );

    // Another organization linking the same account gets its own channel.
    let other = organization(&instance, "other@example.com", "other").await;
    let response = connect(&instance, &other, &fake, &STAN).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    assert_ne!(ok_json(response).await["id"], channel_id);
    instance.close().await;
}

#[tokio::test]
async fn an_authorization_works_once_and_only_in_its_organization() {
    let (instance, fake) = start().await;
    let org = organization(&instance, "owner@example.com", "personal").await;
    let other = organization(&instance, "other@example.com", "other").await;

    let authorization = ok_json(authorize(&instance, &org).await).await;
    let (code, state) = fake.approve(authorization["authorize_url"].as_str().unwrap(), &STAN);
    assert_eq!(
        refusal(hand_back(&instance, &other, &state, &code).await).await,
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "authorization_not_found".to_owned()
        )
    );
    let response = hand_back(&instance, &org, &state, &code).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    assert_eq!(
        refusal(hand_back(&instance, &org, &state, &code).await).await,
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "authorization_not_found".to_owned()
        )
    );
    instance.close().await;
}

#[tokio::test]
async fn a_code_threads_refuses_connects_nothing() {
    let (instance, _fake) = start().await;
    let org = organization(&instance, "owner@example.com", "personal").await;

    let authorization = ok_json(authorize(&instance, &org).await).await;
    let id = authorization["id"].as_str().unwrap();
    assert_eq!(
        refusal(hand_back(&instance, &org, id, "not-a-code").await).await,
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "authorization_refused".to_owned()
        )
    );
    let channels = ok_json(
        instance
            .get(&format!("/v1/orgs/{}/channels", org.id), Some(&org.token))
            .await,
    )
    .await;
    assert_eq!(channels, json!({ "channels": [] }));
    instance.close().await;
}

#[tokio::test]
async fn a_code_with_threads_suffix_still_connects() {
    let (instance, fake) = start().await;
    let org = organization(&instance, "owner@example.com", "personal").await;

    let authorization = ok_json(authorize(&instance, &org).await).await;
    let (code, state) = fake.approve(authorization["authorize_url"].as_str().unwrap(), &STAN);
    let response = hand_back(&instance, &org, &state, &format!("{code}#_")).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    instance.close().await;
}

#[tokio::test]
async fn without_a_meta_app_threads_cannot_be_connected() {
    let instance = Instance::start().await;
    let org = organization(&instance, "owner@example.com", "personal").await;

    assert_eq!(
        refusal(authorize(&instance, &org).await).await,
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "threads_not_configured".to_owned()
        )
    );
    assert_eq!(
        refusal(hand_back(&instance, &org, "tauth_x", "code").await).await,
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "threads_not_configured".to_owned()
        )
    );
    instance.close().await;
}
