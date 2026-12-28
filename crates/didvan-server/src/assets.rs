use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use rust_embed::Embed;

use crate::state::AppState;

#[derive(Clone, Debug)]
pub(crate) struct TunnelInstaller {
    pub(crate) digest: String,
    bytes: Bytes,
}

impl AppState {
    pub fn load_tunnel_installer(
        &mut self,
        path: &std::path::Path,
        expected: &str,
    ) -> std::io::Result<()> {
        use sha2::{Digest, Sha256};
        use std::io::{Error, ErrorKind, Read};

        self.tunnel_installer = None;
        const MAX_SIZE: u64 = 32 * 1024 * 1024;
        let file = std::fs::File::open(path)?;
        if !file.metadata()?.is_file() {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "expected a regular installer file",
            ));
        }
        let mut bytes = Vec::new();
        file.take(MAX_SIZE + 1).read_to_end(&mut bytes)?;
        let digest = format!("{:x}", Sha256::digest(&bytes));
        if bytes.is_empty() || bytes.len() as u64 > MAX_SIZE || digest != expected {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "invalid tunnel installer size or digest",
            ));
        }
        self.tunnel_installer = Some(TunnelInstaller {
            digest,
            bytes: bytes.into(),
        });
        Ok(())
    }
}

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

    if candidate == "tht-install.sh" {
        return match state.tunnel_installer {
            Some(installer) => (
                [
                    (header::CONTENT_TYPE, "application/octet-stream"),
                    (header::CACHE_CONTROL, "no-store"),
                ],
                installer.bytes,
            )
                .into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        };
    }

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
    let bytes = render_html("", index.data.as_ref(), true);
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
    render_html(prefix.trim_end_matches('/'), raw, false)
}

fn render_html(prefix: &str, raw: &[u8], public: bool) -> Vec<u8> {
    let Ok(html) = std::str::from_utf8(raw) else {
        return raw.to_vec();
    };

    let bootstrap = if public {
        "window.__DIDVAN_PUBLIC_SUB__=true;".to_owned()
    } else {
        let prefix_json = serde_json::to_string(prefix).unwrap_or_default();
        format!("window.__DIDVAN_BASE_PATH__={prefix_json};")
    };
    let head_injection =
        format!("<head>\n    <base href=\"{prefix}/\" />\n    <script>{bootstrap}</script>");

    html.replacen("<head>", &head_injection, 1)
        .replace("src=\"./assets/", &format!("src=\"{prefix}/assets/"))
        .replace("href=\"./assets/", &format!("href=\"{prefix}/assets/"))
        .replace("src=\"/assets/", &format!("src=\"{prefix}/assets/"))
        .replace("href=\"/assets/", &format!("href=\"{prefix}/assets/"))
        .replace(
            "href=\"./logo.svg\"",
            &format!("href=\"{prefix}/logo.svg\""),
        )
        .replace("href=\"/logo.svg\"", &format!("href=\"{prefix}/logo.svg\""))
        .replace(
            "href=\"./logo.png\"",
            &format!("href=\"{prefix}/logo.png\""),
        )
        .replace("href=\"/logo.png\"", &format!("href=\"{prefix}/logo.png\""))
        .replace(
            "href=\"./logo-192.png\"",
            &format!("href=\"{prefix}/logo-192.png\""),
        )
        .replace(
            "href=\"/logo-192.png\"",
            &format!("href=\"{prefix}/logo-192.png\""),
        )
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

#[cfg(test)]
mod tests {
    use super::render_index_html;

    #[test]
    fn nested_routes_keep_the_installation_asset_base() {
        let html =
            br#"<head><link href="./assets/app.css"><script src="./assets/app.js"></script>"#;
        for (prefix, base) in [("", "/"), ("/", "/"), ("/admin/", "/admin/")] {
            let bytes = render_index_html(prefix, html);
            let page = String::from_utf8_lossy(&bytes);
            assert!(page.contains(&format!(r#"<base href="{base}" />"#)));
            assert!(page.contains(&format!(r#"src="{base}assets/app.js""#)));
            assert!(page.contains(&format!(r#"href="{base}assets/app.css""#)));
        }
    }
}
