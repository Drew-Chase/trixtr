//! `/api/settings`: the library, comic databases, reader and following. The
//! downloader and the indexers have settings of their own.

use actix_web::{HttpRequest, HttpResponse, get, post, put, web};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config::models::{
    AppConfig, FollowConfig, LibraryConfig, MetadataConfig, ReaderConfig, UpdatesConfig,
};
use crate::config::{SharedConfig, save_config};
use crate::http_error::{Error, Result};
use crate::metadata::lane::For;
use crate::metadata::{Metadata, Source};
use crate::users::{self, Permission};

/// Secrets are never sent, only whether there are any.
fn redacted(c: &AppConfig) -> Value {
    json!({
        "library": c.library,
        "metadata": {
            "has_comicvine_key": !c.metadata.comicvine_key.is_empty(),
            "metron_username": c.metadata.metron_username,
            "has_metron_password": !c.metadata.metron_password.is_empty(),
        },
        "reader": c.reader,
        "follow": c.follow,
        "updates": c.updates,
    })
}

#[get("/settings")]
async fn get_settings(req: HttpRequest, config: web::Data<SharedConfig>) -> Result<HttpResponse> {
    users::require(&req, Permission::SettingsManage).await?;
    let c = config.read().map_err(|e| color_eyre::eyre::eyre!("{e}"))?;
    Ok(HttpResponse::Ok().json(redacted(&c)))
}

/// Every part is optional; a secret left out or empty stays as it is.
#[derive(Debug, Serialize, Deserialize)]
struct Update {
    library: Option<LibraryConfig>,
    metadata: Option<MetadataUpdate>,
    reader: Option<ReaderConfig>,
    follow: Option<FollowConfig>,
    updates: Option<UpdatesConfig>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct MetadataUpdate {
    comicvine_key: String,
    metron_username: Option<String>,
    metron_password: String,
    /// Forget the Comic Vine key, or the Metron account.
    forget_comicvine: bool,
    forget_metron: bool,
}

fn merge(now: &MetadataConfig, new: MetadataUpdate) -> MetadataConfig {
    let keep = |new: String, old: &str, forget: bool| match new.trim() {
        _ if forget => String::new(),
        "" => old.to_string(),
        n => n.to_string(),
    };
    MetadataConfig {
        comicvine_key: keep(new.comicvine_key, &now.comicvine_key, new.forget_comicvine),
        metron_username: if new.forget_metron {
            String::new()
        } else {
            new.metron_username
                .map_or(now.metron_username.clone(), |n| n.trim().into())
        },
        metron_password: keep(new.metron_password, &now.metron_password, new.forget_metron),
    }
}

#[put("/settings")]
async fn put_settings(
    req: HttpRequest,
    config: web::Data<SharedConfig>,
    meta: web::Data<Metadata>,
    body: web::Json<Update>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::SettingsManage).await?;
    let b = body.into_inner();
    let out = {
        let mut c = config.write().map_err(|e| color_eyre::eyre::eyre!("{e}"))?;
        let mut new = c.clone();
        if let Some(mut l) = b.library {
            l.scan_hours = l.scan_hours.min(24 * 30);
            l.cache_mb = l.cache_mb.clamp(256, 1024 * 1024);
            new.library = l;
        }
        if let Some(m) = b.metadata {
            new.metadata = merge(&new.metadata, m);
        }
        if let Some(r) = b.reader {
            new.reader = r;
        }
        if let Some(mut f) = b.follow {
            f.feed_minutes = f.feed_minutes.clamp(5, 1440);
            f.daily_searches = f.daily_searches.min(1000);
            f.auto_score = f.auto_score.clamp(50, 100);
            new.follow = f;
        }
        if let Some(u) = b.updates {
            new.updates = u;
        }
        save_config(&new)?;
        *c = new;
        redacted(&c)
    };
    // A new key may be able to match what is waiting
    meta.library.scanned.send_modify(|n| *n += 1);
    Ok(HttpResponse::Ok().json(out))
}

/// Ask a comic database something, to see whether the sign-in works.
#[post("/settings/metadata/test/{source}")]
async fn test_metadata(
    req: HttpRequest,
    meta: web::Data<Metadata>,
    source: web::Path<String>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::SettingsManage).await?;
    let source = match source.as_str() {
        "comicvine" => Source::ComicVine,
        "metron" => Source::Metron,
        _ => return Err(Error::NotFound("No such comic database".into())),
    };
    let found = meta.check(source, For::Person).await?;
    Ok(HttpResponse::Ok().json(json!({ "found": found })))
}

pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg.service(get_settings)
        .service(put_settings)
        .service(test_metadata);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_stay_unless_replaced_and_are_never_sent() {
        let now = MetadataConfig {
            comicvine_key: "secret-a".into(),
            metron_username: "pat".into(),
            metron_password: "secret-b".into(),
        };
        let same = merge(&now, MetadataUpdate::default());
        assert_eq!(
            (same.comicvine_key.as_str(), same.metron_password.as_str()),
            ("secret-a", "secret-b")
        );
        let gone = merge(
            &now,
            MetadataUpdate {
                forget_metron: true,
                comicvine_key: " new ".into(),
                ..Default::default()
            },
        );
        assert_eq!(
            (
                gone.comicvine_key.as_str(),
                gone.metron_username.as_str(),
                gone.metron_password.as_str()
            ),
            ("new", "", "")
        );
        let sent = redacted(&AppConfig {
            metadata: now,
            ..Default::default()
        })
        .to_string();
        assert!(!sent.contains("secret"), "{sent}");
    }
}
