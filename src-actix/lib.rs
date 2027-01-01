use crate::util::asset_endpoint::AssetsAppConfig;
use actix_web::{App, HttpResponse, HttpServer, middleware, web};
use color_eyre::Result;
use serde_json::json;
use tracing::*;
use vite_actix::start_vite_server;

mod status;
mod util;

pub static DEBUG: bool = cfg!(debug_assertions);
const DEFAULT_PORT: u16 = 3699;
/// Largest JSON body a request may send.
const JSON_LIMIT: usize = 2 * 1024 * 1024;

/// `TRIXTR_PORT` when it is a valid port, else 3699.
fn port() -> u16 {
    std::env::var("TRIXTR_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(DEFAULT_PORT)
}

pub async fn run() -> Result<()> {
    util::logging::setup_logging()?;
    color_eyre::install()?;
    let port = port();

    let server =
        HttpServer::new(move || {
            App::new()
                .wrap(middleware::Logger::default())
                .app_data(web::JsonConfig::default().limit(JSON_LIMIT).error_handler(
                    |err, _req| {
                        let error = json!({ "error": format!("{}", err) });
                        actix_web::error::InternalError::from_response(
                            err,
                            HttpResponse::BadRequest().json(error),
                        )
                        .into()
                    },
                ))
                .service(web::scope("api").configure(status::configure))
                .configure_frontend_routes()
        })
        .workers(4)
        .bind(format!("0.0.0.0:{port}"))?
        .run();

    info!(
        "Starting {} server at http://127.0.0.1:{}...",
        if DEBUG { "development" } else { "production" },
        port
    );
    let vite = DEBUG.then(|| start_vite_server().expect("Failed to start vite server"));

    let stop_result = server.await;
    if let Some(mut vite) = vite {
        let _ = vite.kill();
        let _ = vite.wait();
    }
    debug!("Server stopped");

    Ok(stop_result?)
}
