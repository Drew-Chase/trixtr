//! The people who use Trixtr and what each may do: `/api/users`.
//!
//! Everyone signed in can browse and read. Looking after the library and the
//! downloads are permissions; settings and accounts are for admins.

use std::sync::Arc;
use std::time::{Duration, Instant};

use actix_web::{HttpMessage, HttpRequest, HttpResponse, delete, get, patch, post, web};
use dashmap::DashMap;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::db::Db;
use crate::http_error::{Error, Result};

/// How often "last seen" is written while someone is around.
const SEEN_EVERY: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    /// Scan, match, organize, edit panels.
    LibraryManage,
    /// Follow runs and manage the download queue.
    DownloadsManage,
    /// Search the indexers by hand.
    IndexersSearch,
    /// See what is downloading.
    ActivityView,
    SettingsManage,
    UsersManage,
}

#[derive(Debug, Clone, Serialize)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub admin: bool,
    pub library: bool,
    pub downloads: bool,
    pub last_seen: Option<i64>,
    pub prefs: serde_json::Value,
}

impl User {
    pub fn may(&self, permission: Permission) -> bool {
        use Permission::*;
        self.admin
            || match permission {
                LibraryManage => self.library,
                DownloadsManage | IndexersSearch | ActivityView => self.downloads,
                SettingsManage | UsersManage => false,
            }
    }
}

/// The signed-in user, as the session middleware found them.
pub fn current(req: &HttpRequest) -> Result<User> {
    req.extensions()
        .get::<User>()
        .cloned()
        .ok_or_else(|| Error::Unauthorized("Not signed in".into()))
}

/// The signed-in user, if they may do this.
pub async fn require(req: &HttpRequest, permission: Permission) -> Result<User> {
    let user = current(req)?;
    if user.may(permission) {
        Ok(user)
    } else {
        Err(Error::Forbidden("Ask an admin for access to this".into()))
    }
}

pub fn check_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 40 || name.chars().any(char::is_control) {
        return Err(Error::BadRequest("Use a name of 1 to 40 characters".into()));
    }
    Ok(name.to_string())
}

const COLUMNS: &str = "id, name, admin, permissions, last_seen, prefs";

fn user(r: &rusqlite::Row<'_>) -> rusqlite::Result<User> {
    let permissions: String = r.get(3)?;
    let has = |p| permissions.split(',').any(|x| x == p);
    Ok(User {
        id: r.get(0)?,
        name: r.get(1)?,
        admin: r.get(2)?,
        library: has("library"),
        downloads: has("downloads"),
        last_seen: r.get(4)?,
        prefs: serde_json::from_str(&r.get::<_, String>(5)?).unwrap_or_else(|_| json!({})),
    })
}

fn permissions(library: bool, downloads: bool) -> String {
    [(library, "library"), (downloads, "downloads")]
        .iter()
        .filter(|p| p.0)
        .map(|p| p.1)
        .collect::<Vec<_>>()
        .join(",")
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

pub struct SignIn {
    pub user: User,
    pub hash: String,
    pub epoch: i64,
}

/// The accounts, shared as `web::Data<Users>`.
#[derive(Clone)]
pub struct Users {
    db: Db,
    seen: Arc<DashMap<i64, Instant>>,
}

impl Users {
    pub fn new(db: Db) -> Self {
        Self {
            db,
            seen: Arc::default(),
        }
    }

    pub async fn count(&self) -> Result<i64> {
        self.db
            .read(|c| c.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0)))
            .await
    }

    /// The user a session belongs to, unless it ended.
    pub async fn session(&self, id: i64, epoch: i64) -> Result<Option<User>> {
        let found = self
            .db
            .read(move |c| {
                c.query_row(
                    &format!("SELECT {COLUMNS} FROM users WHERE id = ?1 AND session_epoch = ?2"),
                    [id, epoch],
                    user,
                )
                .optional()
            })
            .await?;
        if found.is_some() && self.seen.get(&id).is_none_or(|s| s.elapsed() > SEEN_EVERY) {
            self.seen.insert(id, Instant::now());
            self.db
                .write(move |c| {
                    c.execute("UPDATE users SET last_seen = ?2 WHERE id = ?1", [id, now()])
                })
                .await?;
        }
        Ok(found)
    }

    pub async fn for_sign_in(&self, name: String) -> Result<Option<SignIn>> {
        self.db
            .read(move |c| {
                c.query_row(
                    &format!(
                        "SELECT {COLUMNS}, password_hash, session_epoch FROM users WHERE name = ?1"
                    ),
                    [name],
                    |r| {
                        Ok(SignIn {
                            user: user(r)?,
                            hash: r.get(6)?,
                            epoch: r.get(7)?,
                        })
                    },
                )
                .optional()
            })
            .await
    }

    /// Make the admin, unless someone else just did.
    pub async fn create_first(&self, name: String, hash: String) -> Result<User> {
        self.db
            .write(move |c| {
                c.query_row(
                    &format!(
                        "INSERT INTO users (name, password_hash, admin, created_at)
                         SELECT ?1, ?2, 1, ?3 WHERE NOT EXISTS (SELECT 1 FROM users)
                         RETURNING {COLUMNS}"
                    ),
                    params![name, hash, now()],
                    user,
                )
                .optional()
            })
            .await?
            .ok_or_else(|| Error::Conflict("Trixtr is set up already".into()))
    }

    /// Store a new password hash and end older sessions. Returns the epoch.
    pub async fn set_password(&self, id: i64, hash: String) -> Result<i64> {
        self.db
            .write(move |c| {
                c.query_row(
                    "UPDATE users SET password_hash = ?2, session_epoch = session_epoch + 1
                     WHERE id = ?1 RETURNING session_epoch",
                    params![id, hash],
                    |r| r.get(0),
                )
                .optional()
            })
            .await?
            .ok_or_else(|| Error::NotFound("No such user".into()))
    }
}

#[get("/users")]
async fn list(req: HttpRequest, users: web::Data<Users>) -> Result<HttpResponse> {
    require(&req, Permission::UsersManage).await?;
    let all = users
        .db
        .read(|c| {
            c.prepare(&format!(
                "SELECT {COLUMNS} FROM users ORDER BY name COLLATE NOCASE"
            ))?
            .query_map([], user)?
            .collect::<rusqlite::Result<Vec<_>>>()
        })
        .await?;
    Ok(HttpResponse::Ok().json(all))
}

#[derive(Deserialize)]
struct NewUser {
    name: String,
    password: String,
    #[serde(default)]
    admin: bool,
    #[serde(default)]
    library: bool,
    #[serde(default)]
    downloads: bool,
}

#[post("/users")]
async fn create(
    req: HttpRequest,
    users: web::Data<Users>,
    body: web::Json<NewUser>,
) -> Result<HttpResponse> {
    require(&req, Permission::UsersManage).await?;
    let new = body.into_inner();
    let name = check_name(&new.name)?;
    crate::auth::check_password_rules(&new.password)?;
    let hash = crate::auth::hash_password(new.password).await?;
    let perms = permissions(new.library, new.downloads);
    let admin = new.admin;
    let made = users
        .db
        .write(move |c| {
            c.query_row(
                &format!(
                    "INSERT INTO users (name, password_hash, admin, permissions, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (name) DO NOTHING RETURNING {COLUMNS}"
                ),
                params![name, hash, admin, perms, now()],
                user,
            )
            .optional()
        })
        .await?
        .ok_or_else(|| Error::Conflict("Someone has that name already".into()))?;
    Ok(HttpResponse::Ok().json(made))
}

#[derive(Deserialize)]
struct Change {
    admin: bool,
    library: bool,
    downloads: bool,
    /// Set to give them a new password.
    password: Option<String>,
}

/// An admin can't take away the last admin's role, or delete them.
const LAST_ADMIN: &str = "There has to be at least one admin";

#[patch("/users/{id}")]
async fn update(
    req: HttpRequest,
    users: web::Data<Users>,
    id: web::Path<i64>,
    body: web::Json<Change>,
) -> Result<HttpResponse> {
    require(&req, Permission::UsersManage).await?;
    let (id, body) = (id.into_inner(), body.into_inner());
    let hash = match body.password.filter(|p| !p.is_empty()) {
        Some(p) => {
            crate::auth::check_password_rules(&p)?;
            Some(crate::auth::hash_password(p).await?)
        }
        None => None,
    };
    let (admin, perms) = (body.admin, permissions(body.library, body.downloads));
    let changed = users
        .db
        .write(move |c| {
            c.execute(
                "UPDATE users SET admin = ?2, permissions = ?3 WHERE id = ?1
                 AND (?2 OR EXISTS (SELECT 1 FROM users WHERE admin AND id <> ?1))",
                params![id, admin, perms],
            )
        })
        .await?;
    if changed == 0 {
        return Err(Error::BadRequest(LAST_ADMIN.into()));
    }
    if let Some(hash) = hash {
        users.set_password(id, hash).await?;
    }
    Ok(HttpResponse::Ok().json(json!({ "success": true })))
}

#[delete("/users/{id}")]
async fn remove(
    req: HttpRequest,
    users: web::Data<Users>,
    id: web::Path<i64>,
) -> Result<HttpResponse> {
    let me = require(&req, Permission::UsersManage).await?;
    let id = id.into_inner();
    if me.id == id {
        return Err(Error::BadRequest(
            "You can't delete your own account".into(),
        ));
    }
    users
        .db
        .write(move |c| c.execute("DELETE FROM users WHERE id = ?1", [id]))
        .await?;
    Ok(HttpResponse::Ok().json(json!({ "success": true })))
}

/// Save how the signed-in person likes to read.
#[post("/users/me/prefs")]
async fn save_prefs(
    req: HttpRequest,
    users: web::Data<Users>,
    body: web::Json<serde_json::Map<String, serde_json::Value>>,
) -> Result<HttpResponse> {
    let me = current(&req)?;
    let text = serde_json::to_string(&body.into_inner()).unwrap_or_else(|_| "{}".into());
    if text.len() > 4096 {
        return Err(Error::BadRequest("Too many preferences".into()));
    }
    users
        .db
        .write(move |c| {
            c.execute(
                "UPDATE users SET prefs = ?2 WHERE id = ?1",
                params![me.id, text],
            )
        })
        .await?;
    Ok(HttpResponse::Ok().json(json!({ "success": true })))
}

pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg.service(list)
        .service(create)
        .service(save_prefs)
        .service(update)
        .service(remove);
}
