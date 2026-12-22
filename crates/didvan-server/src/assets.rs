use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use rust_embed::Embed;

use crate::state::AppState;

#[derive(Embed)]
#[folder = "../../web/dist"]
struct FrontendAssets;

pub async fn serve_spa(State(state): State<AppState>, uri: Uri) -> impl IntoResponse {
    let raw_path = uri.path();
    let prefix = state.panel_path.trim_end_matches('/');

    if !prefix.is_empty()
        && prefix != "/"
        && raw_path != prefix
        && !raw_path.starts_with(&format!("{prefix}/"))
    {
        return (StatusCode::NOT_FOUND, "404 Not Found").into_response();
    }

    let stripped = if !prefix.is_empty() && prefix != "/" {
        raw_path
            .strip_prefix(prefix)
            .unwrap_or(raw_path)
            .trim_start_matches('/')
    } else {
        raw_path.trim_start_matches('/')
    };

    let candidate = if stripped.is_empty() {
        "index.html"
    } else {
        stripped
    };

    if let Some(file) = FrontendAssets::get(candidate) {
        if candidate == "index.html" {
            return asset_response("index.html", render_index_html(prefix, file.data.as_ref()));
        }
        return asset_response(candidate, file.data.into_owned());
    }

    if candidate.starts_with("assets/") {
        return (StatusCode::NOT_FOUND, "Asset not found").into_response();
    }

    if let Some(index) = FrontendAssets::get("index.html") {
        return asset_response("index.html", render_index_html(prefix, index.data.as_ref()));
    }

    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Didvan frontend bundle not built; run `pnpm --dir web build`",
    )
        .into_response()
}

pub fn serve_public_sub_html() -> Response {
    let Some(index) = FrontendAssets::get("index.html") else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "Didvan frontend bundle not built; run `pnpm --dir web build`",
        )
            .into_response();
    };
    let raw = index.data.as_ref();
    let bytes = match std::str::from_utf8(raw) {
        Ok(html) => html
            .replacen(
                "<head>",
                "<head>\n    <base href=\"/\" />\n    <script>window.__DIDVAN_PUBLIC_SUB__=true;</script>",
                1,
            )
            .replace("src=\"./assets/", "src=\"/assets/")
            .replace("href=\"./assets/", "href=\"/assets/")
            .replace("href=\"./logo.png\"", "href=\"/logo.png\"")
            .replace("href=\"./manifest.webmanifest\"", "href=\"/manifest.webmanifest\"")
            .into_bytes(),
        Err(_) => raw.to_vec(),
    };
    asset_response("index.html", bytes)
}

pub async fn serve_public_asset(uri: Uri) -> Response {
    let candidate = uri.path().trim_start_matches('/');
    if candidate.is_empty() || candidate == "index.html" {
        return (StatusCode::NOT_FOUND, "Asset not found").into_response();
    }
    if let Some(file) = FrontendAssets::get(candidate) {
        return asset_response(candidate, file.data.into_owned());
    }
    (StatusCode::NOT_FOUND, "Asset not found").into_response()
}

fn render_index_html(prefix: &str, raw: &[u8]) -> Vec<u8> {
    if prefix.is_empty() || prefix == "/" {
        let Ok(html) = std::str::from_utf8(raw) else {
            return raw.to_vec();
        };
        return html
            .replacen("<head>", "<head>\n    <base href=\"/\" />", 1)
            .replace("src=\"./assets/", "src=\"/assets/")
            .replace("href=\"./assets/", "href=\"/assets/")
            .replace("href=\"./logo.png\"", "href=\"/logo.png\"")
            .replace("href=\"./manifest.webmanifest\"", "href=\"/manifest.webmanifest\"")
            .into_bytes();
    }

    let Ok(html) = std::str::from_utf8(raw) else {
        return raw.to_vec();
    };

    let prefix_json = serde_json::to_string(prefix).unwrap_or_else(|_| "\"\"".to_owned());
    let head_injection = format!(
        "<head>\n    <base href=\"{prefix}/\" />\n    <script>window.__DIDVAN_BASE_PATH__={prefix_json};</script>"
    );

    html.replacen("<head>", &head_injection, 1)
        .replace("src=\"./assets/", &format!("src=\"{prefix}/assets/"))
        .replace("href=\"./assets/", &format!("href=\"{prefix}/assets/"))
        .replace("src=\"/assets/", &format!("src=\"{prefix}/assets/"))
        .replace("href=\"/assets/", &format!("href=\"{prefix}/assets/"))
        .replace("href=\"./logo.png\"", &format!("href=\"{prefix}/logo.png\""))
        .replace("href=\"/logo.png\"", &format!("href=\"{prefix}/logo.png\""))
        .replace(
            "href=\"./manifest.webmanifest\"",
            &format!("href=\"{prefix}/manifest.webmanifest\""),
        )
        .replace(
            "href=\"/manifest.webmanifest\"",
            &format!("href=\"{prefix}/manifest.webmanifest\""),
        )
        .into_bytes()
}

fn asset_response(path: &str, bytes: Vec<u8>) -> Response {
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let cache = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-store, no-cache, must-revalidate"
    };

    let mut resp = Response::new(Body::from(bytes));
    if let Ok(ct) = HeaderValue::from_str(mime.as_ref()) {
        resp.headers_mut().insert(header::CONTENT_TYPE, ct);
    }
    if let Ok(cc) = HeaderValue::from_str(cache) {
        resp.headers_mut().insert(header::CACHE_CONTROL, cc);
    }
    resp
}
