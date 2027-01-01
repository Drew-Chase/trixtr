use crate::util::http_error::Result;
use actix_web::{HttpResponse, Responder, get, web};
use serde_json::json;

/// Liveness probe. Needs no session and never calls another service.
#[get("/health")]
async fn health() -> Result<impl Responder> {
    Ok(HttpResponse::Ok().json(json!({ "status": "ok", "version": env!("CARGO_PKG_VERSION") })))
}

pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg.service(health);
}
