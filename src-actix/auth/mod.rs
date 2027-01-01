//! Signing in: `/api/auth/...`, the first-run setup and passwords.

pub mod session;

use std::net::IpAddr;
use std::time::{Duration, Instant};

use actix_web::{HttpRequest, HttpResponse, get, post, web};
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Argon2, password_hash::rand_core::OsRng};
use dashmap::DashMap;
use serde::Deserialize;
use serde_json::json;
use tracing::{info, warn};

use crate::http_error::{Error, Result};
use crate::users::{self, Users};
use session::SessionKey;

pub const MIN_PASSWORD: usize = 8;
const MAX_PASSWORD: usize = 256;
/// Wrong passwords allowed from one address before it has to wait.
const MAX_FAILURES: u32 = 6;
const LOCKOUT: Duration = Duration::from_secs(60);

pub fn check_password_rules(password: &str) -> Result<()> {
    if password.chars().count() < MIN_PASSWORD {
        return Err(Error::BadRequest(format!(
            "Use at least {MIN_PASSWORD} characters for the password"
        )));
    }
    if password.len() > MAX_PASSWORD {
        return Err(Error::BadRequest("That password is too long".into()));
    }
    Ok(())
}

/// Hash a password with argon2id. Slow on purpose, so off the async threads.
pub async fn hash_password(password: String) -> Result<String> {
    tokio::task::spawn_blocking(move || {
        Argon2::default()
            .hash_password(password.as_bytes(), &SaltString::generate(&mut OsRng))
            .map(|h| h.to_string())
    })
    .await
    .map_err(|e| color_eyre::eyre::eyre!("{e}"))?
    .map_err(|e| color_eyre::eyre::eyre!("hashing the password failed: {e}").into())
}

/// Check a password. Without a hash (no such user) it still does the work,
/// so answers take as long and don't tell which names exist.
pub async fn verify_password(password: String, hash: Option<String>) -> bool {
    tokio::task::spawn_blocking(move || {
        let Some(hash) = hash else {
            let salt = SaltString::generate(&mut OsRng);
            let _ = Argon2::default().hash_password(password.as_bytes(), &salt);
            return false;
        };
        PasswordHash::new(&hash).is_ok_and(|h| {
            Argon2::default()
                .verify_password(password.as_bytes(), &h)
                .is_ok()
        })
    })
    .await
    .unwrap_or(false)
}

/// Wrong sign-ins by address, shared as `web::Data<Attempts>`.
#[derive(Default)]
pub struct Attempts(DashMap<IpAddr, (u32, Instant)>);

impl Attempts {
    fn check(&self, ip: IpAddr) -> Result<()> {
        self.0.retain(|_, (_, at)| at.elapsed() < LOCKOUT);
        if self.0.get(&ip).is_some_and(|e| e.0 >= MAX_FAILURES) {
            return Err(Error::TooManyRequests(
                "Too many wrong passwords. Wait a minute and try again".into(),
            ));
        }
        Ok(())
    }

    fn failed(&self, ip: IpAddr) {
        let mut e = self.0.entry(ip).or_insert((0, Instant::now()));
        *e = (e.0 + 1, Instant::now());
    }
}

fn peer(req: &HttpRequest) -> IpAddr {
    req.peer_addr()
        .map_or(IpAddr::from([0, 0, 0, 0]), |a| a.ip())
}

/// Who is signed in, and whether the first account still has to be made.
#[get("/auth/state")]
async fn state(req: HttpRequest, users: web::Data<Users>) -> Result<HttpResponse> {
    Ok(HttpResponse::Ok().json(json!({
        "needs_setup": users.count().await? == 0,
        "user": users::current(&req).ok(),
        "version": env!("CARGO_PKG_VERSION"),
    })))
}

#[derive(Deserialize)]
struct Credentials {
    name: String,
    password: String,
}

/// Make the first account, an admin. Works only while there are none.
#[post("/auth/setup")]
async fn setup(
    users: web::Data<Users>,
    key: web::Data<SessionKey>,
    body: web::Json<Credentials>,
) -> Result<HttpResponse> {
    let Credentials { name, password } = body.into_inner();
    let name = users::check_name(&name)?;
    check_password_rules(&password)?;
    if users.count().await? > 0 {
        return Err(Error::Conflict("Trixtr is set up already".into()));
    }
    let hash = hash_password(password).await?;
    let user = users.create_first(name, hash).await?;
    info!("Created the first account, {}", user.name);
    Ok(HttpResponse::Ok()
        .cookie_0_18(session::session_cookie(&key, user.id, 0))
        .json(user))
}

#[post("/auth/login")]
async fn login(
    req: HttpRequest,
    users: web::Data<Users>,
    key: web::Data<SessionKey>,
    attempts: web::Data<Attempts>,
    body: web::Json<Credentials>,
) -> Result<HttpResponse> {
    let ip = peer(&req);
    attempts.check(ip)?;
    let Credentials { name, password } = body.into_inner();
    if password.len() > MAX_PASSWORD {
        return Err(Error::BadRequest("That password is too long".into()));
    }
    let found = users.for_sign_in(name.trim().to_string()).await?;
    let hash = found.as_ref().map(|f| f.hash.clone());
    if !verify_password(password, hash).await {
        attempts.failed(ip);
        warn!("Wrong name or password from {ip}");
        return Err(Error::BadRequest("Wrong name or password".into()));
    }
    let Some(found) = found else {
        return Err(Error::BadRequest("Wrong name or password".into()));
    };
    attempts.0.remove(&ip);
    Ok(HttpResponse::Ok()
        .cookie_0_18(session::session_cookie(&key, found.user.id, found.epoch))
        .json(found.user))
}

#[post("/auth/logout")]
async fn logout() -> HttpResponse {
    HttpResponse::Ok()
        .cookie_0_18(session::removal_cookie())
        .json(json!({ "success": true }))
}

#[derive(Deserialize)]
struct ChangePassword {
    current: String,
    new: String,
}

/// Change one's own password, which signs out every other device.
#[post("/auth/password")]
async fn change_password(
    req: HttpRequest,
    users: web::Data<Users>,
    key: web::Data<SessionKey>,
    attempts: web::Data<Attempts>,
    body: web::Json<ChangePassword>,
) -> Result<HttpResponse> {
    let user = users::current(&req)?;
    let ip = peer(&req);
    attempts.check(ip)?;
    let ChangePassword { current, new } = body.into_inner();
    check_password_rules(&new)?;
    let hash = users.for_sign_in(user.name.clone()).await?.map(|f| f.hash);
    if !verify_password(current, hash).await {
        attempts.failed(ip);
        return Err(Error::BadRequest("The current password isn't right".into()));
    }
    let epoch = users
        .set_password(user.id, hash_password(new).await?)
        .await?;
    Ok(HttpResponse::Ok()
        .cookie_0_18(session::session_cookie(&key, user.id, epoch))
        .json(json!({ "success": true })))
}

pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg.service(state)
        .service(setup)
        .service(login)
        .service(logout)
        .service(change_password);
}
