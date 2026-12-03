![Laravel Rust ZapSign](banners/laravel-rust-zapsign.png)

# Laravel Rust ZapSign

[![Release](https://img.shields.io/github/v/release/jeffersongoncalves/laravel-rust-zapsign?style=flat-square)](https://github.com/jeffersongoncalves/laravel-rust-zapsign/releases)
[![Tests](https://img.shields.io/github/actions/workflow/status/jeffersongoncalves/laravel-rust-zapsign/tests.yml?branch=main&label=tests&style=flat-square)](https://github.com/jeffersongoncalves/laravel-rust-zapsign/actions/workflows/tests.yml)
[![License](https://img.shields.io/github/license/jeffersongoncalves/laravel-rust-zapsign?style=flat-square)](LICENSE.md)

[ZapSign](https://zapsign.com.br) (Brazilian e-signature) REST client for [Laravel for Rust](https://laravel.com/rust): documents (direct or from templates, sync or async), extra documents, signers, signature placement, batch signing and cancellation, plus webhook secret verification. Built on the framework's HTTP client — `laravel::http::client::fake()` works in your tests.

Rust port of [jeffersongoncalves/laravel-zapsign](https://github.com/jeffersongoncalves/laravel-zapsign). The PHP package's database models and queued jobs aren't part of this crate. Store what you need from the webhook events yourself.

> Laravel for Rust is in beta (0.x). This crate follows it and may break with it until 1.0.

## Installation

```toml
[dependencies]
laravel-rust-zapsign = { git = "https://github.com/jeffersongoncalves/laravel-rust-zapsign" }
```

```rust
Application::configure()
    .with_providers(|providers| {
        providers.add(laravel_rust_zapsign::ZapSignServiceProvider);
    })
```

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `ZAPSIGN_TOKEN` | — | API token |
| `ZAPSIGN_URL` | `https://api.zapsign.com.br` | `https://sandbox.api.zapsign.com.br` for the sandbox |
| `ZAPSIGN_WEBHOOK_SECRET` | — | Value ZapSign sends in the webhook header |
| `ZAPSIGN_WEBHOOK_HEADER` | `X-ZapSign-Secret` | |

## Usage

```rust
use laravel::container::Inject;
use laravel_rust_zapsign::{ZapSign, ZapSignError};
use serde_json::json;

async fn example(zapsign: Inject<ZapSign>) -> Result<(), ZapSignError> {
    let doc = zapsign
        .create_document(json!({
            "name": "Service contract",
            "url_pdf": "https://example.com/contract.pdf", // or base64_pdf / base64_docx
            "signers": [{ "name": "Ada", "email": "ada@acme.com" }],
        }), false)
        .await?;
    let token = doc["token"].as_str().unwrap_or_default();

    zapsign.add_signer(token, json!({ "name": "Bob", "email": "bob@acme.com" })).await?;
    zapsign.document(token).await?;
    zapsign.documents(1, json!({})).await?;
    zapsign.create_document_from_template(json!({ "template_id": "tpl", "data": [] }), true).await?;
    zapsign.cancel_document(token, "Wrong amount", true).await?;
    Ok(())
}
```

Errors:

- `Config`: no token is set.
- `Api { status, message, body }`: the API answered with an error (`message` comes from `detail`, `message` or `error`).
- `RateLimit { retry_after }`: HTTP 429. The API allows 500 requests per minute.
- `Http`: the request itself failed.

## Webhooks

```rust
use laravel_rust_zapsign::{Status, WebhookEvent};

// in your POST route handler:
if !zapsign.verify_webhook(header_value /* of zapsign.webhook_header() */) {
    return 403;
}
let Some(event) = WebhookEvent::parse(&body) else { return 400 };
if event.status() == Some(Status::Signed) {
    // event.document_token()
}
```

`Status::normalize` maps ZapSign's English and Portuguese statuses (`signed`/`assinado`, `refused`/`recusado`/`rejected`) to `Signed`, `Refused` or `Pending`.

## Testing

```bash
cargo test
```

## License

The MIT License (MIT). See [LICENSE](LICENSE.md).
