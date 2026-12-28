use std::fmt::Write;

use serde_json::{Map, Value, json};

use super::{first_sni, json_str, url_encode, write_client_tls, xray_stream_security};

pub(crate) const XMUX_FIELDS: [(&str, &str); 5] = [
    ("maxConnections", "max_connections"),
    ("maxConcurrency", "max_concurrency"),
    ("cMaxReuseTimes", "c_max_reuse_times"),
    ("hMaxRequestTimes", "h_max_request_times"),
    ("hMaxReusableSecs", "h_max_reusable_secs"),
];

fn padding(tr: &Value) -> Option<&Value> {
    [tr, &tr["extra"]].into_iter().find_map(|source| {
        source
            .get("xPaddingBytes")
            .or_else(|| source.get("x_padding_bytes"))
            .filter(|value| value.is_string() || value.is_u64())
    })
}

static ADAPTIVE_XMUX: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| {
    json!({
        "maxConcurrency":2,"cMaxReuseTimes":"8-16","hMaxReusableSecs":"60-180"
    })
});

fn xmux_fields(tr: &Value) -> impl Iterator<Item = (&'static str, &'static str, &Value)> {
    let xmux = tr.get("xmux").unwrap_or(&tr["extra"]["xmux"]);
    let xmux = if xmux == "adaptive" {
        &*ADAPTIVE_XMUX
    } else {
        xmux
    };
    XMUX_FIELDS.into_iter().filter_map(move |(camel, snake)| {
        let value = xmux.get(camel).or_else(|| xmux.get(snake))?;
        (value.is_string() || value.is_u64()).then_some((camel, snake, value))
    })
}

pub(super) fn has_tuning(tr: &Value) -> bool {
    padding(tr).is_some() || xmux_fields(tr).next().is_some()
}

pub(crate) fn write_xhttp_tuning(out: &mut String, table: &str, tr: &Value) {
    if let Some(value) = padding(tr) {
        let _ = writeln!(out, "x_padding_bytes = {value}");
    }
    let mut fields = xmux_fields(tr).peekable();
    if fields.peek().is_some() {
        let _ = writeln!(out, "[{table}.xmux]");
        for (_, snake, value) in fields {
            let _ = writeln!(out, "{snake} = {value}");
        }
    }
}

struct Download<'a> {
    tr: &'a Value,
    tls: &'a Value,
    server: &'a str,
    port: u16,
    path: &'a str,
    host: String,
    sni: String,
}

impl<'a> Download<'a> {
    fn resolve(tr: &'a Value, tls: &'a Value, port: u16, primary: &str) -> Option<Self> {
        let dl = &tr["download_settings"];
        let server = json_str(dl, "server")?;
        let independent = tls.get("download").filter(|value| value.is_object());
        let security = independent.unwrap_or(tls);
        let sni =
            json_str(dl, "server_name").map_or_else(|| first_sni(security, primary), str::to_owned);
        let host = json_str(dl, "host")
            .or_else(|| {
                if independent.is_none() {
                    json_str(tr, "host")
                } else {
                    None
                }
            })
            .unwrap_or(&sni)
            .to_owned();
        let port = dl["port"]
            .as_u64()
            .and_then(|p| u16::try_from(p).ok())
            .filter(|p| *p > 0)
            .unwrap_or(port);
        let path = json_str(dl, "path")
            .or_else(|| json_str(tr, "path"))
            .unwrap_or("/");
        Some(Self {
            tr: dl,
            tls: security,
            server,
            port,
            path,
            host,
            sni,
        })
    }

    fn xray_settings(&self) -> Value {
        let mut settings = xray_stream_security("xhttp", self.tls, &self.sni, true);
        settings["address"] = json!(self.server);
        settings["port"] = json!(self.port);
        let mut xhttp = xray_options(self.tr);
        xhttp.insert("path".into(), json!(self.path));
        xhttp.insert("host".into(), json!(self.host));
        settings["xhttpSettings"] = Value::Object(xhttp);
        settings
    }
}

pub(super) fn write_download(out: &mut String, tr: &Value, tls: &Value, port: u16, sni: &str) {
    if let Some(down) = Download::resolve(tr, tls, port, sni) {
        let table = "outbounds.transport.download_settings";
        let _ = writeln!(out, "[{table}]");
        let _ = writeln!(out, "server = {}", json!(down.server));
        let _ = writeln!(out, "server_port = {}", down.port);
        let _ = writeln!(out, "path = {}", json!(down.path));
        let _ = writeln!(out, "host = {}", json!(down.host));
        write_xhttp_tuning(out, table, down.tr);
        write_client_tls(out, table, down.tls, &down.sni, true);
    }
}

fn contains_server_settings(value: &Value) -> bool {
    match value {
        Value::Object(fields) => fields.iter().any(|(key, field)| {
            matches!(
                key.as_str(),
                "privateKey" | "private_key" | "key_path" | "certificate_path"
            ) || contains_server_settings(field)
        }),
        Value::Array(items) => items.iter().any(contains_server_settings),
        _ => false,
    }
}

fn xray_options(tr: &Value) -> Map<String, Value> {
    let mut options = tr["extra"].as_object().cloned().unwrap_or_default();
    options.retain(|key, value| {
        !matches!(
            key.as_str(),
            "extra" | "privateKey" | "private_key" | "key_path" | "certificate_path"
        ) && !contains_server_settings(value)
    });
    for key in [
        "downloadSettings",
        "download_settings",
        "xmux",
        "x_padding_bytes",
        "xPaddingBytes",
        "mode",
        "path",
        "host",
    ] {
        options.remove(key);
    }
    if let Some(value) = padding(tr) {
        options.insert("xPaddingBytes".into(), value.clone());
    }
    let xmux: Map<_, _> = xmux_fields(tr)
        .map(|(key, _, value)| (key.to_owned(), value.clone()))
        .collect();
    if !xmux.is_empty() {
        options.insert("xmux".into(), Value::Object(xmux));
    }
    if let Some(size) = tr["sc_max_each_post_bytes"].as_u64() {
        options.insert("scMaxEachPostBytes".into(), json!(size));
    }
    options
}

pub(super) fn xray_settings(tr: &Value, tls: &Value, port: u16, sni: &str) -> Map<String, Value> {
    let mut settings = xray_options(tr);
    settings.insert("path".into(), json!(json_str(tr, "path").unwrap_or("/")));
    settings.insert("host".into(), json!(json_str(tr, "host").unwrap_or(sni)));
    if let Some(mode) = json_str(tr, "mode") {
        settings.insert("mode".into(), json!(mode));
    }
    if let Some(down) = Download::resolve(tr, tls, port, sni) {
        settings.insert("downloadSettings".into(), down.xray_settings());
    }
    settings
}

pub(super) fn push_uri_params(
    params: &mut Vec<String>,
    tr: &Value,
    tls: &Value,
    port: u16,
    host: &str,
) {
    let mut settings = xray_settings(tr, tls, port, &first_sni(tls, host));
    params.push("type=xhttp".to_owned());
    for key in ["path", "host", "mode"] {
        if let Some(Value::String(value)) = settings.remove(key) {
            params.push(format!("{key}={}", url_encode(&value)));
        }
    }
    if let Some(fragment) = tr.get("fragment").filter(|value| value.is_object()) {
        settings.insert("fragment".into(), fragment.clone());
    }
    if !settings.is_empty() {
        params.push(format!(
            "extra={}",
            url_encode(&Value::Object(settings).to_string())
        ));
    }
}

#[cfg(test)]
mod tests {
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use didvan_shared::InboundRecord;
    use serde_json::{Value, json};

    use crate::share_uri::tests::{base_inbound, sample_sub};
    use crate::share_uri::{
        build_single_share_uri, derive_x25519_public_b64url, render_subscription,
    };

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn profile(format: &str, ib: &InboundRecord) -> String {
        render_subscription(
            format,
            "panel.example",
            None,
            &sample_sub(),
            std::slice::from_ref(ib),
            std::iter::empty(),
            &[],
        )
        .1
    }

    fn split_inbound() -> InboundRecord {
        let mut ib = base_inbound("vless", 18443);
        ib.share_host_override = Some("192.0.2.1".to_owned());
        ib.tls_json = json!({
            "security": "reality", "enabled": true, "server_names": ["a.example"],
            "private_key": URL_SAFE_NO_PAD.encode([11; 32]), "public_key": "stale-a",
            "short_ids": ["aa11"], "fingerprint": "chrome", "spider_x": "/a",
            "download": {
                "security": "reality", "enabled": true, "server_names": ["b.example"],
                "private_key": URL_SAFE_NO_PAD.encode([22; 32]), "public_key": "stale-b",
                "short_ids": ["bb22"], "fingerprint": "firefox", "spider_x": "/b"
            }
        })
        .to_string();
        ib.transport_json = json!({
            "type": "xhttp", "mode": "stream-up", "host": "upload.example", "path": "/send",
            "sc_max_each_post_bytes": 65536,
            "extra": {"xPaddingBytes": "5-20", "noGRPCHeader": true},
            "xPaddingBytes": "150-900",
            "xmux": {"maxConnections": 1, "cMaxReuseTimes": "64-128",
                     "hMaxRequestTimes": "600-900", "hMaxReusableSecs": "1200-2400"},
            "fragment": {"packets":"tlshello", "length":"15-30", "interval":"1-2"},
            "download_settings": {
                "server": "192.0.2.2", "server_name": "edge.example", "port": 24443,
                "host": "download.example", "path": "/receive", "x_padding_bytes": "120-600",
                "xmux": {"max_concurrency": "4-8", "c_max_reuse_times": 32,
                         "h_max_request_times": "400-700", "h_max_reusable_secs": "900-1800"}
            }
        })
        .to_string();
        ib
    }

    #[test]
    fn adaptive_xmux_is_portable_on_either_leg() -> TestResult {
        for (upload, download) in [(true, false), (false, true), (true, true)] {
            let mut ib = split_inbound();
            let mut tr: Value = serde_json::from_str(&ib.transport_json)?;
            if upload {
                tr["xmux"] = json!("adaptive");
            }
            if download {
                tr["download_settings"]["xmux"] = json!("adaptive");
            }
            assert!(crate::split_pair::valid_tuning(&tr));
            assert!(crate::split_pair::valid_tuning(&tr["download_settings"]));
            ib.transport_json = tr.to_string();
            let x: Value = serde_json::from_str(&profile("xray", &ib))?;
            let n: Value = toml::from_str(&profile("zurvan", &ib))?;
            let native = &n["outbounds"][0]["transport"];
            let uri = build_single_share_uri("192.0.2.1", &sample_sub(), &ib).uri;
            let url = reqwest::Url::parse(&uri)?;
            let params = url
                .query_pairs()
                .collect::<std::collections::HashMap<_, _>>();
            let extra: Value = serde_json::from_str(&params["extra"])?;
            let xr = &x["outbounds"][0]["streamSettings"]["xhttpSettings"];
            assert_eq!(extra["xmux"], xr["xmux"]);
            assert_eq!(extra["downloadSettings"], xr["downloadSettings"]);
            for (enabled, leg, toml) in [
                (upload, xr, native),
                (
                    download,
                    &xr["downloadSettings"]["xhttpSettings"],
                    &native["download_settings"],
                ),
            ] {
                if enabled {
                    assert_eq!(
                        leg["xmux"],
                        json!({"maxConcurrency":2,"cMaxReuseTimes":"8-16","hMaxReusableSecs":"60-180"})
                    );
                    assert_eq!(
                        toml["xmux"],
                        json!({"max_concurrency":2,"c_max_reuse_times":"8-16","h_max_reusable_secs":"60-180"})
                    );
                } else {
                    assert!(leg["xmux"].get("hMaxRequestTimes").is_some());
                }
            }
        }
        Ok(())
    }

    #[test]
    fn xray_and_raw_share_independent_download_settings() -> TestResult {
        let ib = split_inbound();
        let a = URL_SAFE_NO_PAD.encode([11; 32]);
        let b = URL_SAFE_NO_PAD.encode([22; 32]);
        let xray = profile("xray", &ib);
        let doc: Value = serde_json::from_str(&xray)?;
        assert_eq!(doc["inbounds"][0]["settings"]["udp"], true);
        assert_eq!(doc["inbounds"][0]["listen"], "127.0.0.1");
        let uri = build_single_share_uri("192.0.2.1", &sample_sub(), &ib).uri;
        let url = reqwest::Url::parse(&uri)?;
        let params = url
            .query_pairs()
            .collect::<std::collections::HashMap<_, _>>();
        let extra: Value = serde_json::from_str(&params["extra"])?;
        let stream = &doc["outbounds"][0]["streamSettings"];
        let up = &stream["xhttpSettings"];
        let down = &up["downloadSettings"];
        assert_eq!(extra["downloadSettings"], *down);
        assert_eq!(
            params["pbk"],
            derive_x25519_public_b64url(&a).ok_or("key A")?
        );
        assert_eq!(params["spx"], "/a");
        assert_eq!(params["path"], "/send");
        assert_eq!(params["mode"], "stream-up");
        assert_eq!(
            stream["realitySettings"]["publicKey"],
            params["pbk"].as_ref()
        );
        assert_eq!(stream["realitySettings"]["spiderX"], "/a");
        assert_eq!(down["address"], "192.0.2.2");
        assert_eq!(down["port"], 24443);
        assert_eq!(down["realitySettings"]["serverName"], "edge.example");
        assert_eq!(down["realitySettings"]["fingerprint"], "firefox");
        assert_eq!(down["realitySettings"]["shortId"], "bb22");
        assert_eq!(
            down["realitySettings"]["publicKey"],
            derive_x25519_public_b64url(&b).ok_or("key B")?
        );
        assert_eq!(down["realitySettings"]["spiderX"], "/b");
        assert_eq!(down["xhttpSettings"]["path"], "/receive");
        assert_eq!(down["xhttpSettings"]["host"], "download.example");
        assert_eq!(down["xhttpSettings"]["xPaddingBytes"], "120-600");
        assert_eq!(down["xhttpSettings"]["xmux"]["maxConcurrency"], "4-8");
        assert_eq!(down["xhttpSettings"]["xmux"]["cMaxReuseTimes"], 32);
        assert_eq!(up["xPaddingBytes"], "150-900");
        assert_eq!(up["xmux"]["maxConnections"], 1);
        assert_eq!(up["xmux"]["hMaxRequestTimes"], "600-900");
        assert_eq!(up["scMaxEachPostBytes"], 65536);
        assert_eq!(up["noGRPCHeader"], true);
        assert_eq!(stream["sockopt"]["dialerProxy"], "fragment");
        for key in [
            "xPaddingBytes",
            "xmux",
            "scMaxEachPostBytes",
            "noGRPCHeader",
        ] {
            assert_eq!(extra[key], up[key]);
        }
        assert_eq!(extra["fragment"]["length"], "15-30");
        for output in [&xray, &uri] {
            assert!(!output.contains(&a) && !output.contains(&b) && !output.contains("stale-"));
        }
        Ok(())
    }

    #[test]
    fn native_toml_preserves_each_legs_identity_and_tuning() -> TestResult {
        let native = profile("zurvan", &split_inbound());
        let doc: Value = toml::from_str(&native)?;
        let outbound = &doc["outbounds"][0];
        let up = &outbound["transport"];
        let down = &up["download_settings"];
        assert_eq!(outbound["server_port"], 18443);
        assert_eq!(down["server_port"], 24443);
        assert_eq!(up["host"], "upload.example");
        assert_eq!(down["host"], "download.example");
        assert_eq!(down["path"], "/receive");
        assert_eq!(down["tls"]["server_name"], "edge.example");
        assert_eq!(down["tls"]["fingerprint"], "firefox");
        assert_eq!(down["tls"]["reality"]["short_id"], "bb22");
        for (tls, key) in [(&outbound["tls"], 11), (&down["tls"], 22)] {
            let private = URL_SAFE_NO_PAD.encode([key; 32]);
            assert!(!native.contains(&private));
            assert_eq!(
                tls["reality"]["public_key"],
                derive_x25519_public_b64url(&private).ok_or("key")?
            );
        }
        assert_eq!(up["x_padding_bytes"], "150-900");
        assert_eq!(up["xmux"]["max_connections"], 1);
        assert_eq!(up["xmux"]["h_max_reusable_secs"], "1200-2400");
        assert_eq!(down["x_padding_bytes"], "120-600");
        assert_eq!(down["xmux"]["max_concurrency"], "4-8");
        assert_eq!(down["xmux"]["h_max_request_times"], "400-700");
        Ok(())
    }

    #[test]
    fn independent_tls_and_legacy_shared_identity_use_their_own_defaults() -> TestResult {
        let mut ib = split_inbound();
        ib.transport_json = json!({
            "type":"xhttp", "mode":"packet-up", "path":"/shared", "host":"upload.example",
            "download_settings":{"server":"192.0.2.2"}
        })
        .to_string();
        let mut tls: Value = serde_json::from_str(&ib.tls_json)?;
        tls["download"] = json!({
            "security":"tls", "enabled":true, "server_names":["b.example"],
            "alpn":["h2","http/1.1"], "fingerprint":"safari", "key_path":"secret.pem"
        });
        ib.tls_json = tls.to_string();
        let doc: Value = serde_json::from_str(&profile("xray", &ib))?;
        let down = &doc["outbounds"][0]["streamSettings"]["xhttpSettings"]["downloadSettings"];
        assert_eq!(down["security"], "tls");
        assert_eq!(down["tlsSettings"]["serverName"], "b.example");
        assert_eq!(down["tlsSettings"]["alpn"], json!(["h2", "http/1.1"]));
        assert_eq!(down["xhttpSettings"]["host"], "b.example");
        assert_eq!(down["xhttpSettings"]["path"], "/shared");
        assert!(down.get("realitySettings").is_none());
        let native = profile("zurvan", &ib);
        assert!(!native.contains("secret.pem"));
        let doc: Value = toml::from_str(&native)?;
        let down = &doc["outbounds"][0]["transport"]["download_settings"];
        assert_eq!(down["tls"]["server_name"], "b.example");
        assert_eq!(down["tls"]["fingerprint"], "safari");
        assert!(down["tls"].get("reality").is_none());
        tls["download"] = Value::Null;
        ib.tls_json = tls.to_string();
        let doc: Value = serde_json::from_str(&profile("xray", &ib))?;
        let stream = &doc["outbounds"][0]["streamSettings"];
        let down = &stream["xhttpSettings"]["downloadSettings"];
        assert_eq!(down["port"], 18443);
        assert_eq!(down["xhttpSettings"]["host"], "upload.example");
        assert_eq!(down["realitySettings"], stream["realitySettings"]);
        Ok(())
    }

    #[test]
    fn standalone_xhttp_supports_legacy_extra_and_preserves_explicit_xmux() -> TestResult {
        let mut ib = base_inbound("vless", 443);
        ib.transport_json = json!({
            "type":"xhttp", "path":"/single",
            "extra":{"xPaddingBytes":"200-500", "xmux":{"max_connections":2}}
        })
        .to_string();
        let doc: Value = serde_json::from_str(&profile("xray", &ib))?;
        let settings = &doc["outbounds"][0]["streamSettings"]["xhttpSettings"];
        assert_eq!(settings["xPaddingBytes"], "200-500");
        assert_eq!(settings["xmux"], json!({"maxConnections":2}));
        let mut tr: Value = serde_json::from_str(&ib.transport_json)?;
        tr["mux"] = json!({"enabled":true, "concurrency":8});
        ib.transport_json = tr.to_string();
        let uri = build_single_share_uri("192.0.2.1", &sample_sub(), &ib).uri;
        let url = reqwest::Url::parse(&uri)?;
        let params = url
            .query_pairs()
            .collect::<std::collections::HashMap<_, _>>();
        let extra: Value = serde_json::from_str(&params["extra"])?;
        assert_eq!(extra["xmux"], settings["xmux"]);
        let doc: Value = toml::from_str(&profile("zurvan", &ib))?;
        let up = &doc["outbounds"][0]["transport"];
        assert_eq!(up["x_padding_bytes"], "200-500");
        assert_eq!(up["xmux"]["max_connections"], 2);
        Ok(())
    }

    #[test]
    fn legacy_extra_cannot_override_split_or_publish_private_fields() -> TestResult {
        let mut ib = split_inbound();
        let mut tr: Value = serde_json::from_str(&ib.transport_json)?;
        tr["mux"] = json!({"enabled":true,"concurrency":8});
        tr["extra"] = json!({
            "private_key":"secret-a","extra":{"downloadSettings":{"address":"bad"}},
            "tls":{"privateKey":"secret-b"}, "noGRPCHeader":true
        });
        ib.transport_json = tr.to_string();
        let doc: Value = serde_json::from_str(&profile("xray", &ib))?;
        let proxy = &doc["outbounds"][0];
        assert!(proxy.get("mux").is_none());
        let settings = &proxy["streamSettings"]["xhttpSettings"];
        assert!(settings.get("extra").is_none());
        assert_eq!(settings["noGRPCHeader"], true);
        assert_eq!(settings["xmux"]["maxConnections"], 1);
        assert!(!settings.to_string().contains("secret-"));
        assert!(!profile("raw", &ib).contains("secret-"));
        Ok(())
    }
}
