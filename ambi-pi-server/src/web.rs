//! Serves the frontend (ambi-pi-frontend's static SPA build) from inside the
//! binary, so the Pi needs nothing but the executable.
//!
//! `scripts/build-pi.sh` builds the frontend and copies it to `web/` before
//! compiling. Release builds embed `web/`; debug builds read it from disk at
//! runtime. If it's missing the server still builds and runs, it just serves
//! a short note instead of the UI (use `pnpm dev` while developing).

use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "web/"]
#[allow_missing = true]
struct Assets;

/// Router fallback: anything that isn't an `/api` route.
pub async fn serve_frontend(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');

    // Unknown API routes stay JSON 404s instead of returning the app.
    if path == "api" || path.starts_with("api/") {
        return (
            StatusCode::NOT_FOUND,
            axum::Json(serde_json::json!({ "error": "not found" })),
        )
            .into_response();
    }

    let path = if path.is_empty() { "index.html" } else { path };
    if let Some(response) = asset_response(path) {
        return response;
    }

    // Client-side routes (/device/abc, ...) load the SPA shell. Missing files
    // that look like assets get a real 404 so broken links are obvious.
    let looks_like_file = path
        .rsplit('/')
        .next()
        .is_some_and(|name| name.contains('.'));
    if !looks_like_file && let Some(response) = asset_response("index.html") {
        return response;
    }

    if Assets::get("index.html").is_none() {
        return (
            StatusCode::NOT_FOUND,
            "Frontend not built into this binary. Build with scripts/build-pi.sh, \
             or run `pnpm dev` in ambi-pi-frontend while developing.",
        )
            .into_response();
    }
    StatusCode::NOT_FOUND.into_response()
}

fn asset_response(path: &str) -> Option<Response> {
    let file = Assets::get(path)?;
    let mime = file.metadata.mimetype();
    // Vite puts content-hashed files under _app/immutable, so they can be
    // cached forever. Everything else (index.html, version.json, ...) must be
    // revalidated so a new build shows up right away.
    let cache = if path.starts_with("_app/immutable/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let mut response = file.data.into_owned().into_response();
    let headers = response.headers_mut();
    if let Ok(value) = HeaderValue::from_str(mime) {
        headers.insert(header::CONTENT_TYPE, value);
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    Some(response)
}
