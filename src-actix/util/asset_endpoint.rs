//! The built interface, embedded in the executable. Debug builds pass
//! everything on to Vite instead.

use crate::DEBUG;
use actix_files::file_extension_to_mime;
use actix_web::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use actix_web::{App, Error, HttpRequest, HttpResponse, web};
use include_dir::{Dir, include_dir};
use vite_actix::vite_app_factory::ViteAppFactory;

static WWWROOT: Dir = include_dir!("target/wwwroot");

/// A file of the interface, or the page itself, which knows its own addresses
/// such as `/series/3`.
async fn frontend(req: HttpRequest) -> HttpResponse {
    let path = req.path().trim_start_matches('/');
    let file = WWWROOT.get_file(path).filter(|_| path != "index.html");
    if let Some(file) = file {
        let extension = file.path().extension().and_then(|e| e.to_str());
        // Vite puts a hash of the contents in the names under assets
        let cache = if path.starts_with("assets/") {
            "public, max-age=31536000, immutable"
        } else {
            "public, max-age=3600"
        };
        return HttpResponse::Ok()
            .insert_header((CACHE_CONTROL, cache))
            .insert_header((
                CONTENT_TYPE,
                file_extension_to_mime(extension.unwrap_or_default()),
            ))
            .body(file.contents());
    }
    // A script of an older version, asked for by a page that is still open
    if path.starts_with("assets/") {
        return HttpResponse::NotFound().finish();
    }
    match WWWROOT.get_file("index.html") {
        Some(page) => HttpResponse::Ok()
            .insert_header((CACHE_CONTROL, "no-cache"))
            .content_type("text/html; charset=utf-8")
            .body(page.contents()),
        None => HttpResponse::InternalServerError().body("This build has no interface in it"),
    }
}

pub trait AssetsAppConfig {
    fn configure_frontend_routes(self) -> Self;
}

impl<T> AssetsAppConfig for App<T>
where
    T: actix_web::dev::ServiceFactory<
            actix_web::dev::ServiceRequest,
            Config = (),
            Error = Error,
            InitError = (),
        >,
{
    fn configure_frontend_routes(self) -> Self {
        if DEBUG {
            self.configure_vite()
        } else {
            self.default_service(web::route().to(frontend))
        }
    }
}
