//! Signed session cookies and the `/api` authentication middleware.
//!
//! The cookie holds `{user_id}:{epoch}`, signed (HMAC) with a per-install
//! secret, so the server only trusts cookies it issued itself. The epoch is
//! the account's `session_epoch`: changing a password raises it, which ends
//! every session made before.

use actix_web::body::{EitherBody, MessageBody};
use actix_web::dev::{ServiceRequest, ServiceResponse};
use actix_web::middleware::Next;
use actix_web::{HttpMessage, HttpRequest, HttpResponse, web};
use cookie::time::Duration;
use cookie::{Cookie, CookieJar, Key, SameSite};

use crate::users::Users;

pub const COOKIE_NAME: &str = "trixtr_session";

/// Minimum secret length accepted by `cookie::Key`.
const SECRET_LEN: usize = 64;

/// Key used to sign session cookies, shared as `web::Data<SessionKey>`.
#[derive(Clone)]
pub struct SessionKey(Key);

impl SessionKey {
    /// Build a key from a hex-encoded secret. Returns None if it is missing,
    /// malformed, or shorter than 64 bytes.
    pub fn from_hex(secret: &str) -> Option<Self> {
        let bytes = decode_hex(secret)?;
        (bytes.len() >= SECRET_LEN).then(|| Self(Key::from(&bytes)))
    }

    /// A new random secret, hex-encoded, for storing in the config file.
    pub fn generate_hex() -> String {
        Key::generate()
            .master()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }
}

fn decode_hex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

fn cookie(value: String, age: Duration) -> Cookie<'static> {
    Cookie::build((COOKIE_NAME, value))
        .path("/")
        .http_only(true)
        .same_site(SameSite::Lax)
        .max_age(age)
        .build()
}

pub fn session_cookie(key: &SessionKey, user_id: i64, epoch: i64) -> Cookie<'static> {
    let mut jar = CookieJar::new();
    jar.signed_mut(&key.0)
        .add(cookie(format!("{user_id}:{epoch}"), Duration::days(365)));
    jar.get(COOKIE_NAME)
        .cloned()
        .expect("cookie was just added")
}

/// A cookie that clears the session.
pub fn removal_cookie() -> Cookie<'static> {
    cookie(String::new(), Duration::ZERO)
}

fn verify(key: &SessionKey, cookie: Cookie<'static>) -> Option<(i64, i64)> {
    let mut jar = CookieJar::new();
    jar.add_original(cookie);
    let verified = jar.signed(&key.0).get(COOKIE_NAME)?;
    let (id, epoch) = verified.value().split_once(':')?;
    Some((id.parse().ok()?, epoch.parse().ok()?))
}

/// The user id and epoch of a request's cookie, when its signature holds.
fn claimed(req: &HttpRequest) -> Option<(i64, i64)> {
    let key = req.app_data::<web::Data<SessionKey>>()?;
    verify(key, req.cookie_0_18(COOKIE_NAME)?.into_owned())
}

/// Routes under `/api` that work without a session.
fn is_public(path: &str) -> bool {
    matches!(
        path,
        "/api/health" | "/api/auth/state" | "/api/auth/login" | "/api/auth/setup"
    )
}

/// Middleware for the `/api` scope: rejects requests without a valid session,
/// except for the public routes above, and notes who is asking.
pub async fn require_session(
    req: ServiceRequest,
    next: Next<impl MessageBody>,
) -> Result<ServiceResponse<EitherBody<impl MessageBody>>, actix_web::Error> {
    let users = req.app_data::<web::Data<Users>>().cloned();
    let mut user = None;
    if let (Some((id, epoch)), Some(users)) = (claimed(req.request()), users) {
        user = users.session(id, epoch).await?;
    }
    if let Some(user) = user {
        req.extensions_mut().insert(user);
    } else if !is_public(req.path()) {
        // Drop any stale or forged cookie so the browser goes back to sign-in.
        let mut resp = HttpResponse::Unauthorized().json(serde_json::json!({
            "error": "unauthorized: Not signed in",
            "status": 401
        }));
        if req.request().cookie_0_18(COOKIE_NAME).is_some() {
            let _ = resp.add_cookie_0_18(&removal_cookie());
        }
        return Ok(req.into_response(resp).map_into_right_body());
    }
    next.call(req)
        .await
        .map(ServiceResponse::map_into_left_body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> SessionKey {
        SessionKey::from_hex(&"ab".repeat(64)).unwrap()
    }

    #[test]
    fn hex_round_trip_and_validation() {
        let secret = SessionKey::generate_hex();
        assert_eq!(secret.len(), 128);
        assert!(SessionKey::from_hex(&secret).is_some());
        assert!(SessionKey::from_hex("").is_none());
        assert!(
            SessionKey::from_hex(&"ab".repeat(10)).is_none(),
            "too short"
        );
        assert!(SessionKey::from_hex(&"zz".repeat(64)).is_none(), "not hex");
    }

    /// A change here would sign everyone out.
    #[test]
    fn cookies_of_earlier_versions_still_count() {
        let old = "Vb4QyrF2nBdZNEwsqGvpS1vvEoSi5NS/A++Tr/kCxfA=42:3";
        let cookie = Cookie::new(COOKIE_NAME, old);
        assert_eq!(verify(&key(), cookie), Some((42, 3)));
        assert_eq!(session_cookie(&key(), 42, 3).value(), old);
    }

    #[test]
    fn signed_cookie_verifies_and_forgeries_do_not() {
        let key = key();
        let cookie = session_cookie(&key, 42, 3);
        assert_eq!(verify(&key, cookie.clone()), Some((42, 3)));
        assert_eq!(verify(&key, Cookie::new(COOKIE_NAME, "1:0")), None);
        let other = SessionKey::from_hex(&"cd".repeat(64)).unwrap();
        assert_eq!(verify(&other, cookie.clone()), None);
        let tampered = cookie.value().replace("42:3", "1:3");
        assert_eq!(verify(&key, Cookie::new(COOKIE_NAME, tampered)), None);
    }

    #[test]
    fn only_sign_in_is_public() {
        assert!(is_public("/api/auth/login"));
        assert!(!is_public("/api/auth/password"));
        assert!(!is_public("/api/users"));
        assert!(!is_public("/api/health/x"));
    }
}
