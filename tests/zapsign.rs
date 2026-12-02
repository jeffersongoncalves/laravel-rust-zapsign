use laravel::Application;
use laravel::config::Env;
use laravel::http::client;
use laravel_rust_zapsign::{Status, WebhookEvent, ZapSign, ZapSignConfig, ZapSignError};
use serde_json::{Value, json};

fn zapsign() -> ZapSign {
    ZapSign::new(ZapSignConfig {
        token: "tok".into(),
        webhook_secret: Some("shh".into()),
        ..ZapSignConfig::default()
    })
}

fn app() -> Application {
    Application::configure()
        .replace_env(Env::default())
        .create()
}

#[tokio::test]
async fn endpoints_and_bodies() {
    app()
        .scope(async || {
            let http = client::fake().with("*", json!({ "token": "doc1" }));
            let z = zapsign();

            z.create_document(json!({ "name": "Contract" }), true)
                .await
                .unwrap();
            z.documents(2, json!({ "folder_path": "/x" }))
                .await
                .unwrap();
            z.cancel_document("doc1", "typo", true).await.unwrap();
            z.delete_signer("s1").await.unwrap();

            let sent = http.sent();
            assert_eq!(
                sent[0].url(),
                "https://api.zapsign.com.br/api/v1/docs/async/"
            );
            assert_eq!(sent[0].header("authorization"), Some("Bearer tok"));
            assert!(sent[1].url().contains("page=2"));
            assert!(sent[1].url().contains("folder_path="));
            let cancel: Value = sent[2].json().unwrap();
            assert_eq!(
                cancel,
                json!({ "doc_token": "doc1", "rejected_reason": "typo", "notify_signer": true })
            );
            assert_eq!(sent[3].method().as_str(), "DELETE");
            assert!(sent[3].url().ends_with("/signer/s1/remove/"));
        })
        .await;
}

#[tokio::test]
async fn errors() {
    app()
        .scope(async || {
            let _http = client::fake()
                .with("*/docs/bad/", client::response().status(400).json(json!({ "detail": "Not found" })))
                .with("*/docs/busy/", client::response().status(429).header("Retry-After", "5"));
            let z = zapsign();
            assert!(matches!(z.document("bad").await, Err(ZapSignError::Api { status: 400, message, .. }) if message == "Not found"));
            assert!(matches!(z.document("busy").await, Err(ZapSignError::RateLimit { retry_after: 5 })));
            assert!(matches!(ZapSign::default().document("x").await, Err(ZapSignError::Config(_))));
        })
        .await;
}

#[test]
fn webhook_secret_and_event() {
    let z = zapsign();
    assert!(z.verify_webhook("shh"));
    assert!(!z.verify_webhook("nope"));
    assert!(!ZapSign::default().verify_webhook(""));
    assert_eq!(z.webhook_header(), "X-ZapSign-Secret");

    let event =
        WebhookEvent::parse(br#"{"event_type":"doc_signed","token":"doc1","status":"assinado"}"#)
            .unwrap();
    assert_eq!(event.kind(), "doc_signed");
    assert_eq!(event.document_token(), Some("doc1"));
    assert_eq!(event.status(), Some(Status::Signed));
    assert!(WebhookEvent::parse(b"{}").is_none());
    assert_eq!(Status::normalize("recusado"), Status::Refused);
}
