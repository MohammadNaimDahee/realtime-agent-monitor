//! Serves the React dashboard embedded at compile time from `ui/dist`.

use axum::http::{header, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use fleetperch_core::brand;
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
// Set by build.rs: `ui-dist/` inside the crate when packaged for crates.io,
// otherwise the workspace `ui/dist`.
#[folder = "$FLEETPERCH_UI_DIST"]
struct Assets;

pub async fn serve(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    if !path.is_empty() && !path.starts_with("api/") {
        if let Some(file) = Assets::get(path) {
            let mime = mime_guess::from_path(path).first_or_octet_stream();
            let cache = if path.starts_with("assets/") {
                "public, max-age=31536000, immutable"
            } else {
                "no-cache"
            };
            return (
                [
                    (header::CONTENT_TYPE, mime.as_ref()),
                    (header::CACHE_CONTROL, cache),
                ],
                file.data,
            )
                .into_response();
        }
    }
    if path.starts_with("api/") {
        return StatusCode::NOT_FOUND.into_response();
    }
    // SPA fallback: index.html as built. It holds no secret: the page's API calls are
    // authorized by the HttpOnly cookie that `/auth` sets (see `auth.rs`).
    let html = Assets::get("index.html")
        .map(|f| String::from_utf8_lossy(&f.data).into_owned())
        .unwrap_or_else(|| {
            format!(
                "<!doctype html><html><head><title>{}</title></head><body><p>The dashboard has not been built. Run <code>pnpm -C ui build</code> and rebuild.</p>",
                brand::NAME
            )
        });
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_FRAME_OPTIONS, "DENY"),
        ],
        html,
    )
        .into_response()
}
