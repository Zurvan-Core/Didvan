use std::net::IpAddr;

use didvan_shared::UpsertInboundRequest;
use serde_json::Value;

use crate::config_gen::{json_str, parse_csv_or_array};
use crate::error::ApiError;
use crate::share_uri::XMUX_FIELDS;
use crate::sync::{valid_dns_name, validate_managed};

fn invalid() -> ApiError {
    ApiError::BadRequest(
        "Split-IP requires VLESS XHTTP, two distinct IPs, valid paths and TLS or REALITY on each endpoint".into(),
    )
}

fn valid_range(value: &Value, max: u32, zero: bool) -> Option<u32> {
    let (lo, hi) = if let Some(number) = value.as_u64() {
        let n = u32::try_from(number).ok()?;
        (n, n)
    } else {
        let s = value.as_str()?;
        let (a, b) = s.split_once('-').unwrap_or((s, s));
        if ![a, b].iter().all(|n| n.bytes().all(|c| c.is_ascii_digit())) {
            return None;
        }
        (a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)
    };
    (lo <= hi && hi <= max && (lo > 0 || (zero && hi == 0))).then_some(hi)
}

fn valid_xmux(xmux: &Value) -> bool {
    if xmux == "adaptive" {
        return true;
    }
    let Some(fields) = xmux.as_object() else {
        return false;
    };
    let mut connections = false;
    let mut concurrency = false;
    for (field, value) in fields {
        let Some(&(camel, snake)) = XMUX_FIELDS.iter().find(|(c, s)| field == c || field == s)
        else {
            return false;
        };
        if fields.contains_key(camel) && fields.contains_key(snake) {
            return false;
        }
        let Some(max) = valid_range(value, i32::MAX.unsigned_abs(), true) else {
            return false;
        };
        connections |= camel == "maxConnections" && max > 0;
        concurrency |= camel == "maxConcurrency" && max > 0;
    }
    !(connections && concurrency)
}

pub(crate) fn valid_tuning(tr: &Value) -> bool {
    tr.is_object()
        && tr.get("xmux").is_none_or(valid_xmux)
        && !(tr.get("xPaddingBytes").is_some() && tr.get("x_padding_bytes").is_some())
        && tr
            .get("xPaddingBytes")
            .or_else(|| tr.get("x_padding_bytes"))
            .is_none_or(|v| valid_range(v, 4096, false).is_some())
}

fn validate_transport(tr: &Value) -> Result<(), ApiError> {
    if !valid_tuning(tr) || tr.get("extra").is_some_and(|extra| !valid_tuning(extra)) {
        return Err(ApiError::BadRequest(
            "Invalid XHTTP tuning. Padding must be 1–4096 bytes. Choose either maxConnections or maxConcurrency and use ordered integer ranges".into()
        ));
    }
    if tr.get("path").is_some_and(|v| {
        !v.as_str().is_some_and(|s| {
            s.starts_with('/')
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"/_-.".contains(&b))
        })
    }) || tr.get("host").is_some_and(|v| {
        !v.as_str()
            .is_some_and(|s| s.is_empty() || valid_dns_name(s))
    }) {
        return Err(invalid());
    }
    Ok(())
}

fn validate_endpoint(tls: &Value) -> Result<Vec<String>, ApiError> {
    validate_managed("vless", &tls.to_string())?;
    let names = parse_csv_or_array(tls, "server_names", "server_name");
    if !matches!(tls["security"].as_str(), Some("tls" | "reality"))
        || names.is_empty()
        || names
            .iter()
            .any(|v| !valid_dns_name(v) || v.parse::<IpAddr>().is_ok())
    {
        return Err(invalid());
    }
    if tls["security"] == "tls" {
        if ["certificate_path", "key_path"].iter().any(|key| {
            json_str(tls, key)
                .is_none_or(|v| v.trim().is_empty() || v.chars().any(char::is_control))
        }) {
            return Err(ApiError::BadRequest(
                "Split-IP TLS requires explicit certificate and private key paths".into(),
            ));
        }
        let alpn = parse_csv_or_array(tls, "alpn", "alpn");
        if !alpn.is_empty()
            && (alpn[0] != "h2"
                || alpn
                    .iter()
                    .any(|v| !matches!(v.as_str(), "h2" | "http/1.1")))
        {
            return Err(ApiError::BadRequest(
                "Split-IP TLS requires h2 first in ALPN".into(),
            ));
        }
    }
    Ok(names)
}

pub(crate) fn validate_split(req: &UpsertInboundRequest, tr: &Value) -> Result<(), ApiError> {
    let tls: Value = serde_json::from_str(&req.tls_json).map_err(|_| invalid())?;
    let settings: Value = serde_json::from_str(&req.settings_json).map_err(|_| invalid())?;
    let dl = &tr["download_settings"];
    let paired = tr.get("node_pair").is_some();
    let up: IpAddr = req
        .share_host_override
        .as_deref()
        .and_then(|v| v.parse().ok())
        .ok_or_else(invalid)?;
    let down: IpAddr = json_str(dl, "server")
        .and_then(|v| v.parse().ok())
        .ok_or_else(invalid)?;
    if req.protocol != "vless"
        || req.share_address_strategy != "custom"
        || tr["type"] != "xhttp"
        || !matches!(tr["mode"].as_str(), Some("stream-up" | "packet-up"))
        || !settings.is_object()
        || up == down
        || up.is_ipv4() != down.is_ipv4()
        || [up, down]
            .iter()
            .any(|ip| ip.is_unspecified() || ip.is_multicast())
        || !(req.listen == if up.is_ipv4() { "0.0.0.0" } else { "::" }
            || (paired && req.listen.parse::<IpAddr>() == Ok(up)))
        || ["flow", "encryption", "decryption"]
            .iter()
            .any(|k| json_str(&settings, k).is_some_and(|v| v != "none"))
        || json_str(tr, "path").is_none()
        || tr
            .get("sc_max_each_post_bytes")
            .is_some_and(|v| !v.as_u64().is_some_and(|n| (1..=4_194_304).contains(&n)))
        || !dl.as_object().is_some_and(|o| {
            o.keys().all(|k| {
                matches!(
                    k.as_str(),
                    "server"
                        | "server_name"
                        | "port"
                        | "path"
                        | "host"
                        | "xmux"
                        | "xPaddingBytes"
                        | "x_padding_bytes"
                )
            })
        })
        || dl
            .get("port")
            .is_some_and(|v| !v.as_u64().is_some_and(|p| (1..=65535).contains(&p)))
    {
        return Err(invalid());
    }
    if !paired
        && (tls.get("download").is_some()
            || dl.get("port").is_some_and(|p| p != req.port)
            || dl.get("path").is_some_and(|p| p != &tr["path"]))
    {
        return Err(ApiError::BadRequest(
            "Separate download TLS, port or path requires two managed nodes".into(),
        ));
    }
    validate_transport(tr)?;
    validate_transport(dl)?;
    let names = validate_endpoint(&tls)?;
    let (security, names) = if let Some(other) = tls.get("download") {
        if other.get("download").is_some() {
            return Err(invalid());
        }
        (other, validate_endpoint(other)?)
    } else {
        (&tls, names)
    };
    if let Some(value) = dl.get("server_name") {
        let name = value.as_str().ok_or_else(invalid)?;
        if !valid_dns_name(name)
            || name.parse::<IpAddr>().is_ok()
            || (security["security"] == "reality" && !names.iter().any(|v| v == name))
        {
            return Err(ApiError::BadRequest(
                "Invalid download SNI for the selected security settings".into(),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod split_tests {
    use super::{UpsertInboundRequest, validate_split};
    use serde_json::{Value, json};

    fn fixture() -> (UpsertInboundRequest, Value, Value) {
        let tls = json!({"enabled":true, "security":"tls", "server_name":"up.test",
            "certificate_path":"up.crt", "key_path":"up.key", "alpn":["h2"]});
        let tr = json!({"type":"xhttp","mode":"stream-up","path":"/a",
            "download_settings":{"server":"192.0.2.2"}});
        let req = UpsertInboundRequest {
            share_address_strategy: "custom".into(),
            share_host_override: Some("192.0.2.1".into()),
            tls_json: tls.to_string(),
            ..Default::default()
        };
        (req, tr, tls)
    }

    #[test]
    fn split_independent_settings_require_two_nodes_and_valid_download_tls() {
        let (mut req, mut tr, mut tls) = fixture();
        assert!(validate_split(&req, &tr).is_ok());
        tr["download_settings"] = json!({"server":"192.0.2.2","server_name":"down.test",
            "host":"edge.test","port":8443,"path":"/b","xPaddingBytes":"200-500",
            "xmux":{"maxConcurrency":"4-8","cMaxReuseTimes":"32-64"}});
        tls["download"] = json!({"security":"tls","enabled":true,"server_name":"down.test",
            "certificate_path":"down.crt","key_path":"down.key","alpn":["h2","http/1.1"]});
        req.tls_json = tls.to_string();
        assert!(validate_split(&req, &tr).is_err());
        tr["node_pair"] = json!({"upload":uuid::Uuid::new_v4(),"download":uuid::Uuid::new_v4()});
        assert!(validate_split(&req, &tr).is_ok());
        for (field, value) in [
            ("port", json!(0)),
            ("port", json!(65536)),
            ("port", json!("444")),
            ("host", json!("invalid/host")),
            ("path", json!("no-slash")),
            ("private_key", json!("bad")),
            ("xmux", json!({"maxConnections":1,"maxConcurrency":"1-3"})),
            ("xPaddingBytes", json!("900-150")),
        ] {
            let mut bad = tr.clone();
            bad["download_settings"][field] = value;
            assert!(validate_split(&req, &bad).is_err(), "{field}");
        }
        for (field, value) in [
            ("key_path", json!("")),
            ("alpn", json!(["http/1.1"])),
            ("enabled", json!(false)),
            ("allow_insecure", json!(true)),
            ("security", json!("none")),
            ("private_key", json!("oops")),
        ] {
            let mut bad = tls.clone();
            bad["download"][field] = value;
            req.tls_json = bad.to_string();
            assert!(validate_split(&req, &tr).is_err(), "{field}");
        }
    }

    #[test]
    fn split_tuning_is_validated_even_on_a_shared_listener() {
        let (req, mut tr, _) = fixture();
        tr["xmux"] = json!({"maxConnections":1,"hMaxRequestTimes":"600-900"});
        tr["extra"] = json!({"xPaddingBytes":"150-900"});
        assert!(validate_split(&req, &tr).is_ok());
        for (key, value) in [
            ("xmux", json!("unknown")),
            ("xmux", json!({"max_concurrency":"0-2"})),
            ("xmux", json!({"maxConnections":1,"max_concurrency":4})),
            ("xmux", json!({"maxConnections":"one"})),
            ("xmux", json!({"maxConnections":-1})),
            ("xmux", json!({"maxConnections":4_294_967_296_u64})),
            ("xmux", json!({"maxConnectons":"1"})),
            ("extra", json!({"xPaddingBytes":"1-4097"})),
            ("xPaddingBytes", json!("0")),
        ] {
            let mut bad = tr.clone();
            bad[key] = value;
            assert!(validate_split(&req, &bad).is_err(), "{key}");
        }
        tr["download_settings"]["xmux"] = json!({"maxConcurrency":"4-8"});
        tr["download_settings"]["xPaddingBytes"] = json!("200-500");
        assert!(validate_split(&req, &tr).is_ok());
    }
}
