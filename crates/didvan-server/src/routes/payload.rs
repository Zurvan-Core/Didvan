use base64::{Engine, engine::general_purpose::STANDARD};
use didvan_shared::InboundRecord;
use serde_json::Value;

pub(super) fn supports(ib: &InboundRecord, format: &str) -> bool {
    let split = crate::share_uri::is_split(&ib.transport_json);
    let proto = crate::config_gen::normalize_zurvan_protocol(&ib.protocol);
    match format {
        "xray" => {
            (split || crate::share_uri::has_xray_overrides(&ib.transport_json)) && proto == "vless"
        }
        "clash" | "singbox" => {
            if split {
                return false;
            }
            match proto {
                "vless" | "vmess" | "trojan" => {
                    let tr = serde_json::from_str(&ib.transport_json).unwrap_or(Value::Null);
                    let net = crate::share_uri::normalized_uri_network(&tr);
                    matches!(net, "tcp" | "ws" | "grpc")
                        || (format == "singbox" && net == "httpupgrade")
                }
                "shadowsocks" | "tuic" | "hysteria2" => true,
                "any-tls" => format == "singbox",
                _ => false,
            }
        }
        "raw" | "base64" | "zurvan" => true,
        _ => false,
    }
}

fn valid_routes(doc: &Value, count: usize) -> bool {
    let Some(rows) = doc["outbounds"].as_array() else {
        return false;
    };
    let mut tags = std::collections::HashSet::new();
    if !rows.iter().all(|row| {
        row["tag"]
            .as_str()
            .is_some_and(|s| !s.trim().is_empty() && tags.insert(s))
    }) {
        return false;
    }
    let final_tag = &doc["route"]["final"];
    final_tag == "proxy"
        && tags.contains("proxy")
        && rows
            .iter()
            .filter(|row| row["server"].is_string() || row["type"] == "dns-tunnel")
            .count()
            == count
        && rows
            .iter()
            .filter(|r| {
                matches!(
                    r["type"].as_str(),
                    Some("selector" | "urltest" | "url-test" | "fallback")
                )
            })
            .all(|row| {
                row["outbounds"].as_array().is_some_and(|list| {
                    !list.is_empty()
                        && list.iter().all(|t| {
                            t.as_str().is_some_and(|tag| {
                                tag != "direct" && tag != "proxy" && tags.contains(tag)
                            })
                        })
                })
            })
}

fn valid_clash(doc: &Value, count: usize) -> bool {
    let (Some(proxies), Some(groups)) = (doc["proxies"].as_array(), doc["proxy-groups"].as_array())
    else {
        return false;
    };
    let names: std::collections::HashSet<_> = proxies
        .iter()
        .filter_map(|row| row["name"].as_str())
        .collect();
    if names.len() != count
        || proxies.len() != count
        || groups.len() != 1 + usize::from(count > 1)
        || groups[0]["name"] != "Didvan"
        || doc["rules"][0] != "MATCH,Didvan"
    {
        return false;
    }
    if count > 1 && (groups[1]["name"] != "Auto" || groups[1]["type"] != "fallback") {
        return false;
    }
    groups.iter().enumerate().all(|(index, group)| {
        group["proxies"].as_array().is_some_and(|members| {
            let mut list = members.as_slice();
            if index == 0 && count > 1 {
                if list.first().and_then(Value::as_str) != Some("Auto") {
                    return false;
                }
                list = &list[1..];
            }
            list.len() == count
                && list
                    .iter()
                    .zip(proxies)
                    .all(|(name, proxy)| *name == proxy["name"])
        })
    })
}

pub(super) fn valid(format: &str, body: &str, count: usize) -> bool {
    if count == 0 || body.trim().is_empty() {
        return false;
    }
    match format {
        "raw" => {
            body.lines()
                .filter(|line| {
                    *line == "[Interface]"
                        || line.split_once("://").is_some_and(|(scheme, endpoint)| {
                            !scheme.is_empty()
                                && !endpoint.is_empty()
                                && !scheme.contains(char::is_whitespace)
                        })
                })
                .count()
                == count
        }
        "base64" => STANDARD
            .decode(body)
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
            .is_some_and(|s| valid("raw", &s, count)),
        "singbox" => serde_json::from_str(body).is_ok_and(|v| valid_routes(&v, count)),
        "zurvan" => toml::from_str(body).is_ok_and(|v| valid_routes(&v, count)),
        "clash" => serde_yaml::from_str::<Value>(body).is_ok_and(|v| valid_clash(&v, count)),
        "xray" => serde_json::from_str::<Value>(body).is_ok_and(|v| {
            let rows = v
                .as_array()
                .map_or_else(|| std::slice::from_ref(&v), Vec::as_slice);
            rows.len() == count
                && rows
                    .iter()
                    .all(|p| p["outbounds"][0]["settings"]["address"].is_string())
        }),
        _ => false,
    }
}
