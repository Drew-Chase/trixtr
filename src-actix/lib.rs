use std::time::Duration;

use crate::util::asset_endpoint::AssetsAppConfig;
use actix_web::{App, HttpResponse, HttpServer, middleware, web};
use color_eyre::Result;
use serde_json::json;
use tracing::*;
use vite_actix::start_vite_server;

mod acquire;
mod auth;
mod comics;
mod config;
mod db;
mod indexers;
mod library;
mod metadata;
mod panels;
mod settings;
mod status;
mod tasks;
mod update;
mod usenet;
mod users;
mod util;

pub(crate) use util::http_error;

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

/// Whether Trixtr already answers on this port.
async fn is_running(port: u16) -> bool {
    #[derive(serde::Deserialize)]
    struct Health {
        status: String,
        version: String,
    }
    let Ok(http) = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(2))
        .build()
    else {
        return false;
    };
    let answer = http
        .get(format!("http://127.0.0.1:{port}/api/health"))
        .send();
    match answer.await {
        Ok(r) => r
            .json::<Health>()
            .await
            .is_ok_and(|h| h.status == "ok" && !h.version.is_empty()),
        Err(_) => false,
    }
}

/// Show Trixtr in the browser of whoever sits at this computer.
fn open_browser(port: u16) {
    let program = if cfg!(windows) {
        "explorer.exe"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(program)
        .arg(format!("http://localhost:{port}"))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

pub async fn run() -> Result<()> {
    update::init();
    let open = match std::env::args().nth(1).as_deref() {
        None => false,
        Some("--open") => true,
        Some("--version" | "-V") => {
            println!("trixtr {}", update::CURRENT);
            return Ok(());
        }
        Some(other) => {
            let known = matches!(other, "--help" | "-h");
            if !known {
                eprintln!("Trixtr doesn't know {other}.");
            }
            println!(
                "trixtr             start the server\ntrixtr --open      also show it in the browser\n\
                 trixtr --version   show the version"
            );
            std::process::exit(if known { 0 } else { 2 });
        }
    };
    let port = port();
    // A second copy would work on the same database and logs
    if is_running(port).await {
        println!("Trixtr is already running at http://localhost:{port}");
        if open {
            open_browser(port);
        }
        return Ok(());
    }
    util::logging::setup_logging()?;
    color_eyre::install()?;

    let config = config::init_shared_config();
    let session_key = config
        .read()
        .ok()
        .and_then(|c| auth::session::SessionKey::from_hex(&c.security.session_secret))
        .ok_or_else(|| color_eyre::eyre::eyre!("the session key could not be read"))?;
    let db = db::Db::open(&db::database_path())?;
    let users = users::Users::new(db.clone());
    let attempts = web::Data::new(auth::Attempts::default());
    let usenet = usenet::Usenet::new(config.clone(), db.clone());
    let indexers = indexers::Indexers::new(config.clone(), db.clone());
    let library = library::Library::new(
        config.clone(),
        db.clone(),
        util::paths::config_dir().join("cache"),
    );
    actix_web::rt::spawn(library.clone().run_scans());
    actix_web::rt::spawn(library.clone().run_cache_cleanup());
    let metadata = metadata::Metadata::new(config.clone(), db.clone(), library.clone());
    actix_web::rt::spawn(metadata.clone().run_matching());
    actix_web::rt::spawn(metadata.clone().run_discover());
    let panels = panels::Panels::new(
        db.clone(),
        library.clone(),
        util::paths::config_dir().join("models"),
    );
    actix_web::rt::spawn(panels.clone().run_prepare());
    usenet.start().await?;
    let acquire = acquire::Acquire::new(
        config.clone(),
        db.clone(),
        library.clone(),
        indexers.clone(),
        usenet.clone(),
    );
    actix_web::rt::spawn(acquire.clone().run_feed());
    actix_web::rt::spawn(acquire.clone().run_backlog());
    actix_web::rt::spawn(acquire.clone().run_imports());
    actix_web::rt::spawn(tasks::run_db_maintenance(db.clone()));
    let updates = update::Updates::new(
        config.clone(),
        db.clone(),
        library.clone(),
        util::paths::config_dir().join("updates"),
    );
    actix_web::rt::spawn(updates.clone().run());

    let server = HttpServer::new(move || {
        App::new()
            .wrap(middleware::Logger::default())
            .app_data(
                web::JsonConfig::default()
                    .limit(JSON_LIMIT)
                    .error_handler(|err, _req| {
                        let error = json!({ "error": format!("{}", err) });
                        actix_web::error::InternalError::from_response(
                            err,
                            HttpResponse::BadRequest().json(error),
                        )
                        .into()
                    }),
            )
            .app_data(web::Data::new(config.clone()))
            .app_data(web::Data::new(db.clone()))
            .app_data(web::Data::new(session_key.clone()))
            .app_data(web::Data::new(users.clone()))
            .app_data(attempts.clone())
            .app_data(web::Data::new(usenet.clone()))
            .app_data(web::Data::new(indexers.clone()))
            .app_data(web::Data::new(library.clone()))
            .app_data(web::Data::new(metadata.clone()))
            .app_data(web::Data::new(panels.clone()))
            .app_data(web::Data::new(acquire.clone()))
            .app_data(web::Data::new(updates.clone()))
            .service(
                web::scope("api")
                    .wrap(middleware::from_fn(auth::session::require_session))
                    .configure(status::configure)
                    .configure(settings::configure)
                    .configure(auth::configure)
                    .configure(users::configure)
                    .configure(tasks::configure)
                    .configure(update::configure)
                    .configure(library::catalog::configure)
                    .configure(library::manage::configure)
                    .configure(library::organize::configure)
                    .configure(metadata::endpoints::configure)
                    .configure(panels::configure)
                    .configure(acquire::endpoints::configure)
                    .configure(usenet::configure)
                    .configure(indexers::configure)
                    .default_service(web::route().to(|| async {
                        HttpResponse::NotFound()
                            .json(json!({ "error": "not found: No such address", "status": 404 }))
                    })),
            )
            .configure_frontend_routes()
    })
    .workers(4)
    // Open streams would otherwise hold up a restart
    .shutdown_timeout(5)
    .keep_alive(Duration::from_secs(30))
    .bind(format!("0.0.0.0:{port}"))?
    .run();

    info!(
        "Starting {} server at http://127.0.0.1:{}...",
        if DEBUG { "development" } else { "production" },
        port
    );
    let vite = DEBUG.then(|| start_vite_server().expect("Failed to start vite server"));

    if open {
        open_browser(port);
    }
    let handle = server.handle();
    actix_web::rt::spawn(async move {
        update::stopped().await;
        handle.stop(true).await;
    });

    let stop_result = server.await;
    if let Some(mut vite) = vite {
        let _ = vite.kill();
        let _ = vite.wait();
    }
    debug!("Server stopped");
    if stop_result.is_ok() && update::restart_requested() {
        return Err(update::restart().into());
    }

    Ok(stop_result?)
}
