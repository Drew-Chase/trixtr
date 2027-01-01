//! The interface while working on it: debug builds start Vite, which reloads
//! the page after each change, and pass requests on to it.

use std::process::{Child, Command};
use std::sync::LazyLock;

use actix_web::http::StatusCode;
use actix_web::{HttpRequest, HttpResponse};

/// As `vite.config.ts` says.
const VITE: &str = "http://localhost:3000";

static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .no_proxy()
        .no_gzip()
        .no_brotli()
        .no_deflate()
        .build()
        .unwrap_or_default()
});

pub fn start() -> std::io::Result<Child> {
    Command::new("node")
        .arg("node_modules/vite/bin/vite.js")
        .spawn()
}

/// What Vite answers to this request. It only ever gets reads.
pub async fn pass_on(req: HttpRequest) -> HttpResponse {
    let mut ask = HTTP.get(format!("{VITE}{}", req.uri()));
    // Vite answers a script's request for a style sheet differently than a page's
    for name in ["accept", "if-none-match", "sec-fetch-dest"] {
        if let Some(value) = req.headers().get(name) {
            ask = ask.header(name, value.as_bytes());
        }
    }
    let answer = match ask.send().await {
        Ok(answer) => answer,
        Err(_) => {
            return HttpResponse::BadGateway()
                .insert_header(("refresh", "1"))
                .body("Waiting for Vite…");
        }
    };
    let status = StatusCode::from_u16(answer.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut response = HttpResponse::build(status);
    for name in ["content-type", "cache-control", "etag", "location"] {
        if let Some(value) = answer.headers().get(name) {
            response.insert_header((name, value.as_bytes()));
        }
    }
    response.streaming(answer.bytes_stream())
}
