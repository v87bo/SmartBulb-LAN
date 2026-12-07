use crate::config::DeviceProfile;
use crate::http::https_request;
use crate::util::{
    hex_lower, hex_upper, hmac_sha256, local_timezone_id, now_ms, url_encode_component,
};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use zeroize::{Zeroize, Zeroizing};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TuyaRegionInfo {
    pub code: &'static str,
    pub label: &'static str,
    pub host: &'static str,
}

pub const TUYA_REGIONS: &[TuyaRegionInfo] = &[
    TuyaRegionInfo {
        code: "us",
        label: "Western America",
        host: "openapi.tuyaus.com",
    },
    TuyaRegionInfo {
        code: "ue",
        label: "Eastern America",
        host: "openapi-ueaz.tuyaus.com",
    },
    TuyaRegionInfo {
        code: "eu",
        label: "Central Europe",
        host: "openapi.tuyaeu.com",
    },
    TuyaRegionInfo {
        code: "we",
        label: "Western Europe",
        host: "openapi-weaz.tuyaeu.com",
    },
    TuyaRegionInfo {
        code: "in",
        label: "India",
        host: "openapi.tuyain.com",
    },
    TuyaRegionInfo {
        code: "sg",
        label: "Singapore",
        host: "openapi-sg.iotbing.com",
    },
    TuyaRegionInfo {
        code: "cn",
        label: "China",
        host: "openapi.tuyacn.com",
    },
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TuyaEndpoint {
    pub code: String,
    pub label: String,
    pub host: String,
    pub from_docs: bool,
}

type DocsFetchMeta = (Instant, Vec<String>);

static LIVE_DOCS_ENDPOINTS: OnceLock<Mutex<Vec<TuyaEndpoint>>> = OnceLock::new();
static LIVE_DOCS_META: OnceLock<Mutex<Option<DocsFetchMeta>>> = OnceLock::new();
const DOCS_CATALOG_TTL: Duration = Duration::from_secs(15 * 60);

fn live_docs_endpoints() -> &'static Mutex<Vec<TuyaEndpoint>> {
    LIVE_DOCS_ENDPOINTS.get_or_init(|| Mutex::new(Vec::new()))
}

fn live_docs_meta() -> &'static Mutex<Option<DocsFetchMeta>> {
    LIVE_DOCS_META.get_or_init(|| Mutex::new(None))
}

pub fn builtin_endpoints() -> Vec<TuyaEndpoint> {
    TUYA_REGIONS
        .iter()
        .map(|r| TuyaEndpoint {
            code: r.code.to_string(),
            label: r.label.to_string(),
            host: r.host.to_string(),
            from_docs: false,
        })
        .collect()
}

pub(crate) fn url_encode_segment(s: &str) -> String {
    url_encode_component(s)
}

/// Validates and normalizes a hostname or `https://<host>[/...]` string into a lowercase DNS host.
/// Rejects IPv4/IPv6 literals, single-label hosts, and invalid DNS labels.
pub fn sanitize_endpoint_host(raw: &str) -> Option<String> {
    let mut s = raw.trim();
    if let Some(rest) = s.strip_prefix("https://").or_else(|| s.strip_prefix("HTTPS://")) {
        s = rest;
    } else if let Some(rest) = s.strip_prefix("http://").or_else(|| s.strip_prefix("HTTP://")) {
        s = rest;
    }
    if let Some((h, _)) = s.split_once('/') {
        s = h;
    }
    let host = s.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.len() < 4 || host.len() > 253 || !host.contains('.') || host.contains("..") {
        return None;
    }
    if host.parse::<std::net::IpAddr>().is_ok() {
        return None;
    }
    for label in host.split('.') {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return None;
        }
    }
    Some(host)
}

/// Strict allowlist for Tuya Developer OpenAPI subdomains (prevents docs tampering or
/// malicious configs from ever sending HMAC-signed credentials to a non-Tuya domain).
pub fn is_trusted_tuya_openapi_host(raw: &str) -> bool {
    let Some(host) = sanitize_endpoint_host(raw) else {
        return false;
    };
    let Some((first_label, _)) = host.split_once('.') else {
        return false;
    };
    if first_label != "openapi" && !first_label.starts_with("openapi-") {
        return false;
    }
    const TRUSTED_SUFFIXES: &[&str] = &[
        ".tuyaus.com",
        ".tuyaeu.com",
        ".tuyacn.com",
        ".tuyain.com",
        ".iotbing.com",
        ".tuyacloud.com",
        ".tuya.com",
    ];
    TRUSTED_SUFFIXES.iter().any(|suf| host.ends_with(suf))
}

/// Strict allowlist for Tuya BYOC Sharing API endpoints (`apigw*.iotbing.com` and trusted Tuya domains).
pub fn is_trusted_tuya_sharing_host(raw: &str) -> bool {
    let Some(host) = sanitize_endpoint_host(raw) else {
        return false;
    };
    let Some((first_label, _)) = host.split_once('.') else {
        return false;
    };
    if first_label != "apigw"
        && !first_label.starts_with("apigw-")
        && first_label != "openapi"
        && !first_label.starts_with("openapi-")
    {
        return false;
    }
    const TRUSTED_SUFFIXES: &[&str] = &[
        ".iotbing.com",
        ".tuyaus.com",
        ".tuyaeu.com",
        ".tuyacn.com",
        ".tuyain.com",
        ".tuyacloud.com",
        ".tuya.com",
    ];
    TRUSTED_SUFFIXES.iter().any(|suf| host.ends_with(suf))
}

pub fn normalize_region_code(region: &str) -> &'static str {
    match region.trim().to_ascii_lowercase().as_str() {
        "ue" | "us-e" | "use" | "ueaz" | "eastern-america" | "east-us" => "ue",
        "eu" | "eu-c" | "euc" | "europe" | "europa" | "central-europe" => "eu",
        "we" | "eu-w" | "euw" | "weaz" | "western-europe" | "west-eu" => "we",
        "cn" | "china" => "cn",
        "in" | "india" => "in",
        "sg" | "singapore" => "sg",
        _ => "us", // Western America default (Brazil / Americas)
    }
}

/// Normalizes either a short region code (`us`, `eu`, ...) OR a trusted Tuya OpenAPI hostname
/// (`openapi-*.domain.com`). Untrusted non-Tuya hosts are rejected and fall back to `"us"`.
pub fn normalize_region_or_host(region: &str) -> String {
    let trimmed = region.trim();
    if trimmed.is_empty() {
        return "us".to_string();
    }
    if trimmed.contains('.') || trimmed.contains("://") {
        if let Some(host) = sanitize_endpoint_host(trimmed) {
            if is_trusted_tuya_openapi_host(&host) {
                if let Some(bi) = TUYA_REGIONS.iter().find(|r| r.host == host) {
                    return bi.code.to_string();
                }
                return host;
            }
        }
    }
    normalize_region_code(trimmed).to_string()
}

pub fn region_info(region: &str) -> &'static TuyaRegionInfo {
    let code = normalize_region_code(region);
    TUYA_REGIONS
        .iter()
        .find(|r| r.code == code)
        .unwrap_or(&TUYA_REGIONS[0])
}

/// Resolves a region code OR trusted Tuya subdomain into the exact HTTPS hostname to contact.
pub fn region_host(region: &str) -> String {
    let trimmed = region.trim();
    if trimmed.contains('.') || trimmed.contains("://") {
        if let Some(host) = sanitize_endpoint_host(trimmed) {
            if is_trusted_tuya_openapi_host(&host) {
                return host;
            }
        }
    }
    let code = normalize_region_code(trimmed);
    if let Ok(live) = live_docs_endpoints().lock() {
        if let Some(ep) = live.iter().find(|e| e.code == code) {
            return ep.host.clone();
        }
    }
    region_info(code).host.to_string()
}

/// Returns `(storage_code_or_host, human_label, resolved_host)` for display in GUI/CLI.
pub fn describe_region_or_host(region: &str) -> (String, String, String) {
    let norm = normalize_region_or_host(region);
    if norm.contains('.') {
        if let Ok(live) = live_docs_endpoints().lock() {
            if let Some(ep) = live.iter().find(|e| e.host == norm) {
                return (ep.host.clone(), ep.label.clone(), ep.host.clone());
            }
        }
        return (norm.clone(), "Custom Server".to_string(), norm);
    }
    let host = region_host(&norm);
    let info = region_info(&norm);
    (info.code.to_string(), info.label.to_string(), host)
}

fn strip_html_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&amp;", "&")
        .replace("&nbsp;", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn clean_region_label(raw: &str) -> String {
    let text = strip_html_tags(raw);
    let trimmed = text
        .trim()
        .trim_end_matches(" Data Center")
        .trim_end_matches(" data center")
        .trim();
    if trimmed.is_empty() {
        "Tuya Data Center".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Extracts official Tuya OpenAPI Data Center endpoints from the `developer.tuya.com` HTML table
/// (`https://developer.tuya.com/en/docs/iot/api-request?id=Ka4a8uuo1j4t4`), strictly filtered through
/// `is_trusted_tuya_openapi_host`.
pub fn parse_tuya_docs_endpoints(html: &str) -> Vec<TuyaEndpoint> {
    let search_slice = html
        .find("Endpoints</h2>")
        .or_else(|| html.find(">Endpoints<"))
        .map(|idx| {
            let mut end = (idx + 12_000).min(html.len());
            while end > idx && !html.is_char_boundary(end) {
                end -= 1;
            }
            &html[idx..end]
        })
        .unwrap_or(html);

    let mut out: Vec<TuyaEndpoint> = Vec::new();
    let mut seen_hosts: Vec<String> = Vec::new();
    let mut cursor = search_slice;

    while let Some(tr_start) = cursor.find("<tr") {
        let after_tr = &cursor[tr_start..];
        let Some(tr_end) = after_tr.find("</tr>") else {
            break;
        };
        let row = &after_tr[..tr_end];
        cursor = &after_tr[tr_end + 5..];

        let mut cells: Vec<String> = Vec::new();
        let mut rcur = row;
        while let Some(td_start) = rcur.find("<td") {
            let after_td = &rcur[td_start..];
            let Some(gt) = after_td.find('>') else {
                break;
            };
            let content_start = &after_td[gt + 1..];
            let Some(td_end) = content_start.find("</td>") else {
                break;
            };
            cells.push(strip_html_tags(&content_start[..td_end]));
            rcur = &content_start[td_end + 5..];
        }
        if cells.len() < 2 {
            continue;
        }
        let mut found_host: Option<String> = None;
        let mut label_cell = cells[0].as_str();
        for (idx, cell) in cells.iter().enumerate() {
            for tok in cell.split_whitespace() {
                if let Some(h) = sanitize_endpoint_host(tok) {
                    if is_trusted_tuya_openapi_host(&h) {
                        found_host = Some(h);
                        if idx > 0 {
                            label_cell = cells[0].as_str();
                        }
                        break;
                    }
                }
            }
            if found_host.is_some() {
                break;
            }
        }
        let Some(host) = found_host else {
            continue;
        };
        if seen_hosts.iter().any(|h| h == &host) {
            continue;
        }
        seen_hosts.push(host.clone());

        let label = clean_region_label(label_cell);
        let lower_lbl = label.to_ascii_lowercase();
        let matched_builtin = TUYA_REGIONS
            .iter()
            .find(|r| r.host == host)
            .or_else(|| {
                TUYA_REGIONS
                    .iter()
                    .find(|r| r.label.eq_ignore_ascii_case(&label) || lower_lbl.contains(&r.label.to_ascii_lowercase()))
            });

        let (code, final_label) = if let Some(bi) = matched_builtin {
            (bi.code.to_string(), bi.label.to_string())
        } else {
            // Newly introduced Tuya Data Center: store exact subdomain as code so it works immediately!
            (host.clone(), label)
        };

        out.push(TuyaEndpoint {
            code,
            label: final_label,
            host,
            from_docs: true,
        });
    }
    out
}

/// Fetches the current official Tuya Developer Data Center table over TLS 1.3/1.2 from
/// `https://developer.tuya.com/en/docs/iot/api-request?id=Ka4a8uuo1j4t4`, merges it with the
/// built-in fallback catalog, updates the in-memory cache (15-min TTL), and returns `(merged, newly_discovered_hosts)`.
pub fn fetch_official_tuya_endpoints() -> Result<(Vec<TuyaEndpoint>, Vec<String>), String> {
    if let (Ok(meta), Ok(cache)) = (live_docs_meta().lock(), live_docs_endpoints().lock()) {
        if let Some((fetched_at, ref new_hosts)) = *meta {
            if fetched_at.elapsed() < DOCS_CATALOG_TTL && !cache.is_empty() {
                return Ok((cache.clone(), new_hosts.clone()));
            }
        }
    }

    let html = https_request(
        "developer.tuya.com",
        "GET",
        "/en/docs/iot/api-request?id=Ka4a8uuo1j4t4",
        &[("Accept", "text/html,application/xhtml+xml")],
        "",
    )?;
    let parsed = parse_tuya_docs_endpoints(&html);
    if parsed.is_empty() {
        return Err("No official Tuya OpenAPI endpoints parsed from developer.tuya.com docs.".to_string());
    }

    let mut new_hosts = Vec::new();
    for ep in &parsed {
        if !TUYA_REGIONS.iter().any(|r| r.host == ep.host) {
            new_hosts.push(format!("{} ({})", ep.label, ep.host));
        }
    }

    // Order in canonical built-in order first, then any newly discovered Data Centers
    let mut merged: Vec<TuyaEndpoint> = Vec::new();
    for bi in TUYA_REGIONS {
        if let Some(live) = parsed.iter().find(|e| e.code == bi.code || e.host == bi.host) {
            merged.push(live.clone());
        } else {
            merged.push(TuyaEndpoint {
                code: bi.code.to_string(),
                label: bi.label.to_string(),
                host: bi.host.to_string(),
                from_docs: false,
            });
        }
    }
    for ep in parsed {
        if !merged.iter().any(|m| m.host == ep.host) {
            merged.push(ep);
        }
    }

    if let Ok(mut cache) = live_docs_endpoints().lock() {
        *cache = merged.clone();
    }
    if let Ok(mut meta) = live_docs_meta().lock() {
        *meta = Some((Instant::now(), new_hosts.clone()));
    }
    Ok((merged, new_hosts))
}

/// Fetches the live official server catalog from `developer.tuya.com` with graceful offline fallback
/// to the built-in 7-server catalog.
pub fn fetch_available_endpoints_catalog() -> (Vec<TuyaEndpoint>, bool, String, Vec<String>) {
    match fetch_official_tuya_endpoints() {
        Ok((list, new_hosts)) => {
            let note = if new_hosts.is_empty() {
                format!(
                    "Synced {} official endpoint(s) live from developer.tuya.com.",
                    list.len()
                )
            } else {
                format!(
                    "Synced {} official endpoint(s) live from developer.tuya.com (NEW: {}).",
                    list.len(),
                    new_hosts.join(", ")
                )
            };
            (list, true, note, new_hosts)
        }
        Err(e) => {
            let fallback = live_docs_endpoints()
                .lock()
                .ok()
                .filter(|v| !v.is_empty())
                .map(|v| v.clone())
                .unwrap_or_else(builtin_endpoints);
            (
                fallback,
                false,
                format!("Using built-in endpoint catalog (developer.tuya.com docs unreachable: {e})."),
                Vec::new(),
            )
        }
    }
}

/// Tuya OpenAPI HMAC-SHA256 signing requires query parameters to be sorted lexicographically by key.
/// Canonicalizing both the signed string and the outgoing HTTP path prevents `1004: sign invalid`
/// on every multi-parameter endpoint (pagination, `/logs`, `/report-logs`, `/batch`, etc.).
pub(crate) fn canonicalize_tuya_path_and_query(path_and_query: &str) -> String {
    let Some((path, query)) = path_and_query.split_once('?') else {
        return path_and_query.to_string();
    };
    if query.is_empty() {
        return path.to_string();
    }
    let mut pairs: Vec<(&str, &str)> = query
        .split('&')
        .filter(|seg| !seg.is_empty())
        .map(|seg| seg.split_once('=').unwrap_or((seg, "")))
        .collect();
    pairs.sort_by(|a, b| a.0.cmp(b.0));
    let mut out = String::with_capacity(path_and_query.len());
    out.push_str(path);
    out.push('?');
    for (i, (k, v)) in pairs.iter().enumerate() {
        if i > 0 {
            out.push('&');
        }
        out.push_str(k);
        out.push('=');
        out.push_str(v);
    }
    out
}

fn tuya_signed_call_once(
    region: &str,
    access_id: &str,
    access_secret: &str,
    access_token: &str,
    method: &str,
    path_and_query: &str,
    body: &str,
) -> Result<Value, (Option<i64>, String)> {
    let host = region_host(region);
    let canonical_path = canonicalize_tuya_path_and_query(path_and_query);
    let ts = now_ms().to_string();
    let content_sha256 = hex_lower(&Sha256::digest(body.as_bytes()));
    let string_to_sign = format!("{method}\n{content_sha256}\n\n{canonical_path}");
    let payload_to_mac = Zeroizing::new(format!("{access_id}{access_token}{ts}{string_to_sign}"));
    let sign = hex_upper(&hmac_sha256(access_secret.as_bytes(), payload_to_mac.as_bytes()));

    let mut hdrs = vec![
        ("client_id", access_id),
        ("sign", sign.as_str()),
        ("t", ts.as_str()),
        ("sign_method", "HMAC-SHA256"),
        ("Content-Type", "application/json"),
    ];
    if !access_token.is_empty() {
        hdrs.push(("access_token", access_token));
    }

    crate::ai_guard::check_cloud_circuit("Tuya Developer Cloud")
        .map_err(|(_, msg)| (Some(429), msg))?;

    let resp_str = match https_request(&host, method, &canonical_path, &hdrs, body) {
        Ok(s) => s,
        Err(e) => {
            crate::ai_guard::record_cloud_error(None, &e);
            return Err((None, e));
        }
    };
    let val: Value = serde_json::from_str(&resp_str).map_err(|e| {
        let snippet: String = resp_str.chars().take(160).collect();
        (None, format!("Invalid Tuya OpenAPI JSON from {host}: {e} ({snippet})"))
    })?;
    if val.get("success").and_then(|v| v.as_bool()) != Some(true) {
        let code = val.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);
        let msg = val.get("msg").and_then(|v| v.as_str()).unwrap_or("unknown error");
        if code == 28841107 {
            return Err((
                Some(code),
                format!(
                    "Tuya Cloud API error 28841107 on {host}: Data center not enabled for this project. Click [Detect Servers] to auto-detect your active Data Center(s), or enable it in developer.tuya.com -> Cloud -> Project -> Overview -> Data Center."
                ),
            ));
        }
        crate::ai_guard::record_cloud_error(Some(code), msg);
        return Err((Some(code), format!("Tuya Cloud API error {code} ({host}): {msg}")));
    }
    crate::ai_guard::record_cloud_success();
    Ok(val)
}

fn tuya_signed_call_detailed(
    region: &str,
    access_id: &str,
    access_secret: &str,
    access_token: &str,
    method: &str,
    path_and_query: &str,
    body: &str,
) -> Result<Value, (Option<i64>, String)> {
    let first = tuya_signed_call_once(
        region,
        access_id,
        access_secret,
        access_token,
        method,
        path_and_query,
        body,
    );
    // Transparent auto-recovery if a cached OAuth access_token was revoked or expired server-side (code 1010)
    if let Err((Some(1010), _)) = &first {
        if !access_token.is_empty() {
            invalidate_cached_token(region, access_id, access_secret);
            if let Ok((fresh_token, _)) = fetch_fresh_access_token(region, access_id, access_secret) {
                return tuya_signed_call_once(
                    region,
                    access_id,
                    access_secret,
                    &fresh_token,
                    method,
                    path_and_query,
                    body,
                );
            }
        }
    }
    first
}

pub(crate) fn tuya_signed_call_mut(
    region: &str,
    access_id: &str,
    access_secret: &str,
    access_token: &mut Zeroizing<String>,
    method: &str,
    path_and_query: &str,
    body: &str,
) -> Result<Value, String> {
    let first = tuya_signed_call_once(
        region,
        access_id,
        access_secret,
        access_token,
        method,
        path_and_query,
        body,
    );
    if let Err((Some(1010), _)) = &first {
        if !access_token.is_empty() {
            invalidate_cached_token(region, access_id, access_secret);
            if let Ok((fresh_token, _)) = fetch_fresh_access_token(region, access_id, access_secret) {
                *access_token = fresh_token;
                return tuya_signed_call_once(
                    region,
                    access_id,
                    access_secret,
                    access_token,
                    method,
                    path_and_query,
                    body,
                )
                .map_err(|(_, msg)| msg);
            }
        }
    }
    first.map_err(|(_, msg)| msg)
}

fn tuya_signed_call(
    region: &str,
    access_id: &str,
    access_secret: &str,
    access_token: &str,
    method: &str,
    path_and_query: &str,
    body: &str,
) -> Result<Value, String> {
    tuya_signed_call_detailed(region, access_id, access_secret, access_token, method, path_and_query, body)
        .map_err(|(_, msg)| msg)
}

#[derive(Clone, Debug)]
pub struct RegionProbeResult {
    pub code: String,
    pub label: String,
    pub host: String,
    pub from_docs: bool,
    pub enabled: bool,
    pub device_count: Option<usize>,
    pub elapsed_ms: u64,
    pub error_code: Option<i64>,
    pub detail: String,
}

impl RegionProbeResult {
    /// Returns canonical short code if this host matches the built-in host, or the exact live
    /// subdomain if Tuya introduced a new Data Center or renamed an endpoint.
    pub fn storage_value(&self) -> String {
        if let Some(bi) = TUYA_REGIONS.iter().find(|r| r.code == self.code && r.host == self.host) {
            bi.code.to_string()
        } else {
            self.host.clone()
        }
    }

    pub fn dropdown_label(&self) -> String {
        let prefix = if self.code.contains('.') {
            self.label.clone()
        } else {
            format!("{} - {}", self.code, self.label)
        };
        if self.enabled {
            match self.device_count {
                Some(n) if n > 0 => format!("[OK] {prefix} ({n} dev)"),
                _ => format!("[OK] {prefix} ({}ms)", self.elapsed_ms),
            }
        } else if self.error_code == Some(28841107) {
            format!("{prefix} (disabled)")
        } else {
            prefix
        }
    }
}

#[derive(Clone, Debug)]
pub struct RegionScanReport {
    pub synced_from_docs: bool,
    pub docs_note: String,
    pub discovered_new_hosts: Vec<String>,
    pub results: Vec<RegionProbeResult>,
}

pub fn order_detected_regions(results: &mut [RegionProbeResult]) {
    results.sort_by(|a, b| {
        b.enabled
            .cmp(&a.enabled)
            .then_with(|| {
                if a.enabled && b.enabled {
                    b.device_count
                        .unwrap_or(0)
                        .cmp(&a.device_count.unwrap_or(0))
                        .then_with(|| a.elapsed_ms.cmp(&b.elapsed_ms))
                } else {
                    let ia = TUYA_REGIONS.iter().position(|r| r.code == a.code).unwrap_or(99);
                    let ib = TUYA_REGIONS.iter().position(|r| r.code == b.code).unwrap_or(99);
                    ia.cmp(&ib).then_with(|| a.host.cmp(&b.host))
                }
            })
    });
}

pub fn recommended_region(results: &[RegionProbeResult]) -> Option<String> {
    let mut copy = results.to_vec();
    order_detected_regions(&mut copy);
    copy.into_iter().find(|r| r.enabled).map(|r| r.storage_value())
}

enum DcProbeOutcome {
    Active {
        device_count: Option<usize>,
        note: Option<String>,
    },
    DisabledDataCenter,
    Error(Option<i64>, String),
}

fn probe_region_dc_authorization(
    region: &str,
    access_id: &str,
    access_secret: &str,
    token: &str,
    uid_override: &str,
) -> DcProbeOutcome {
    let mut paths: Vec<String> = Vec::new();
    if !uid_override.trim().is_empty() {
        paths.push(format!("/v1.0/users/{}/devices", url_encode_segment(uid_override.trim())));
    }
    paths.push("/v2.0/cloud/thing/device?page_size=20".to_string());
    paths.push("/v1.0/iot-01/associated-users/devices?last_row_key=".to_string());

    let mut any_ok = false;
    let mut last_err: Option<(Option<i64>, String)> = None;
    for path in &paths {
        match tuya_signed_call_detailed(region, access_id, access_secret, token, "GET", path, "") {
            Ok(val) => {
                any_ok = true;
                let count = parse_device_list_value(&val).len();
                if count > 0 {
                    return DcProbeOutcome::Active {
                        device_count: Some(count),
                        note: None,
                    };
                }
            }
            Err((Some(28841107), _)) => {
                // Definitive Tuya OpenAPI signal: this Data Center is NOT enabled for the project.
                return DcProbeOutcome::DisabledDataCenter;
            }
            Err(e) => {
                last_err = Some(e);
            }
        }
    }

    // Also check Asset-based devices (phone-free pairing) or verify DC auth if device APIs weren't subscribed
    match tuya_signed_call_detailed(
        region,
        access_id,
        access_secret,
        token,
        "GET",
        "/v1.0/iot-02/assets/-1/sub-assets?page_no=1&page_size=20",
        "",
    ) {
        Ok(assets_val) => {
            let mut asset_devs = 0usize;
            if let Some(arr) = assets_val["result"]["list"].as_array() {
                for a in arr {
                    let Some(aid) = a["asset_id"].as_str().filter(|s| !s.is_empty()) else {
                        continue;
                    };
                    if let Ok(adev) = tuya_signed_call_detailed(
                        region,
                        access_id,
                        access_secret,
                        token,
                        "GET",
                        &format!("/v1.0/iot-02/assets/{}/devices?page_size=20", url_encode_segment(aid)),
                        "",
                    ) {
                        if let Some(dlist) = adev["result"]["list"].as_array() {
                            asset_devs += dlist.len();
                        }
                    }
                }
            }
            DcProbeOutcome::Active {
                device_count: Some(asset_devs),
                note: None,
            }
        }
        Err((Some(28841107), _)) => DcProbeOutcome::DisabledDataCenter,
        Err((code, msg)) => {
            if any_ok {
                DcProbeOutcome::Active {
                    device_count: Some(0),
                    note: None,
                }
            } else if matches!(code, Some(28841101 | 28841002 | 1106))
                || matches!(last_err.as_ref().and_then(|(c, _)| *c), Some(28841101 | 28841002 | 1106))
            {
                // Token succeeded and Tuya returned an API-subscription error (not 28841107),
                // meaning this Data Center IS enabled on the project.
                DcProbeOutcome::Active {
                    device_count: None,
                    note: Some("API scope limited".to_string()),
                }
            } else if let Some((c, m)) = last_err {
                DcProbeOutcome::Error(c, m)
            } else {
                DcProbeOutcome::Error(code, msg)
            }
        }
    }
}

/// Discovers the latest official Tuya OpenAPI subdomains live from `developer.tuya.com`
/// (with graceful fallback to the built-in catalog + optional custom host) and probes all
/// servers in parallel using DC-scoped authorization checks (`28841107`).
pub fn detect_project_regions_with_discovery(
    access_id: &str,
    access_secret: &str,
    uid_override: &str,
    extra_custom_region: Option<&str>,
) -> RegionScanReport {
    let (mut endpoints, synced_from_docs, docs_note, discovered_new_hosts) =
        fetch_available_endpoints_catalog();

    if let Some(raw) = extra_custom_region {
        if let Some(custom_host) = sanitize_endpoint_host(raw) {
            if is_trusted_tuya_openapi_host(&custom_host)
                && !endpoints.iter().any(|e| e.host == custom_host)
            {
                endpoints.push(TuyaEndpoint {
                    code: custom_host.clone(),
                    label: "Custom Server".to_string(),
                    host: custom_host,
                    from_docs: false,
                });
            }
        }
    }

    let acc_id = access_id.trim().to_string();
    let acc_sec = access_secret.trim().to_string();
    let uid_ov = uid_override.trim().to_string();

    let handles: Vec<_> = endpoints
        .into_iter()
        .map(|ep| {
            let cid = acc_id.clone();
            let csec = acc_sec.clone();
            let cuid = uid_ov.clone();
            thread::spawn(move || {
                let start = Instant::now();
                match tuya_signed_call_detailed(
                    &ep.host,
                    &cid,
                    &csec,
                    "",
                    "GET",
                    "/v1.0/token?grant_type=1",
                    "",
                ) {
                    Ok(val) => {
                        let token_ms = start.elapsed().as_millis() as u64;
                        let token = val["result"]["access_token"].as_str().unwrap_or("");
                        if token.is_empty() {
                            return RegionProbeResult {
                                code: ep.code,
                                label: ep.label,
                                host: ep.host,
                                from_docs: ep.from_docs,
                                enabled: false,
                                device_count: None,
                                elapsed_ms: token_ms,
                                error_code: None,
                                detail: "Missing access_token in response".to_string(),
                            };
                        }
                        match probe_region_dc_authorization(&ep.host, &cid, &csec, token, &cuid) {
                            DcProbeOutcome::Active { device_count, note } => {
                                let uid = val["result"]["uid"].as_str().unwrap_or("");
                                let expire_secs = val["result"]["expire_time"].as_u64().unwrap_or(0);
                                store_cached_token(&ep.host, &cid, &csec, token, uid, expire_secs);
                                let detail = match (device_count, note) {
                                    (Some(n), _) => format!("ACTIVE ({token_ms}ms, {n} device(s))"),
                                    (None, Some(nt)) => format!("ACTIVE ({token_ms}ms, {nt})"),
                                    (None, None) => format!("ACTIVE ({token_ms}ms)"),
                                };
                                RegionProbeResult {
                                    code: ep.code,
                                    label: ep.label,
                                    host: ep.host,
                                    from_docs: ep.from_docs,
                                    enabled: true,
                                    device_count,
                                    elapsed_ms: token_ms,
                                    error_code: None,
                                    detail,
                                }
                            }
                            DcProbeOutcome::DisabledDataCenter => RegionProbeResult {
                                code: ep.code,
                                label: ep.label,
                                host: ep.host,
                                from_docs: ep.from_docs,
                                enabled: false,
                                device_count: None,
                                elapsed_ms: token_ms,
                                error_code: Some(28841107),
                                detail: "Data center not enabled on this project (28841107)".to_string(),
                            },
                            DcProbeOutcome::Error(err_code, msg) => RegionProbeResult {
                                code: ep.code,
                                label: ep.label,
                                host: ep.host,
                                from_docs: ep.from_docs,
                                enabled: false,
                                device_count: None,
                                elapsed_ms: token_ms,
                                error_code: err_code,
                                detail: msg,
                            },
                        }
                    }
                    Err((err_code, msg)) => {
                        let elapsed_ms = start.elapsed().as_millis() as u64;
                        let detail = if err_code == Some(28841107) {
                            "Data center not enabled on this project (28841107)".to_string()
                        } else {
                            msg
                        };
                        RegionProbeResult {
                            code: ep.code,
                            label: ep.label,
                            host: ep.host,
                            from_docs: ep.from_docs,
                            enabled: false,
                            device_count: None,
                            elapsed_ms,
                            error_code: err_code,
                            detail,
                        }
                    }
                }
            })
        })
        .collect();

    let mut out = Vec::with_capacity(handles.len());
    for h in handles {
        if let Ok(r) = h.join() {
            out.push(r);
        }
    }
    order_detected_regions(&mut out);
    RegionScanReport {
        synced_from_docs,
        docs_note,
        discovered_new_hosts,
        results: out,
    }
}

pub fn detect_project_regions(
    access_id: &str,
    access_secret: &str,
    uid_override: &str,
) -> Vec<RegionProbeResult> {
    detect_project_regions_with_discovery(access_id, access_secret, uid_override, None).results
}

#[derive(Clone)]
pub struct CloudDevice {
    pub name: String,
    pub device_id: String,
    pub local_key: String,
    pub uuid: String,
    pub ip: String,
    pub mac: String,
    pub product_id: String,
    pub product_name: String,
    pub model: String,
    pub online: bool,
}

impl fmt::Debug for CloudDevice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CloudDevice")
            .field("name", &self.name)
            .field("device_id", &self.device_id)
            .field("local_key", &if self.local_key.is_empty() { "" } else { "***" })
            .field("uuid", &self.uuid)
            .field("ip", &self.ip)
            .field("mac", &self.mac)
            .field("product_id", &self.product_id)
            .field("product_name", &self.product_name)
            .field("model", &self.model)
            .field("online", &self.online)
            .finish()
    }
}

impl Drop for CloudDevice {
    fn drop(&mut self) {
        self.local_key.zeroize();
    }
}

type TokenCacheKey = (String, String, [u8; 32]);

struct CachedAccessToken {
    token: String,
    uid: String,
    expires_at: Instant,
}

impl Drop for CachedAccessToken {
    fn drop(&mut self) {
        self.token.zeroize();
        self.uid.zeroize();
    }
}

static TOKEN_CACHE: OnceLock<Mutex<HashMap<TokenCacheKey, CachedAccessToken>>> = OnceLock::new();

fn token_cache() -> &'static Mutex<HashMap<TokenCacheKey, CachedAccessToken>> {
    TOKEN_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn token_cache_key(region: &str, access_id: &str, access_secret: &str) -> TokenCacheKey {
    let host = region_host(region);
    let mut secret_hash = [0u8; 32];
    secret_hash.copy_from_slice(&Sha256::digest(access_secret.trim().as_bytes()));
    (host, access_id.trim().to_string(), secret_hash)
}

fn store_cached_token(
    region: &str,
    access_id: &str,
    access_secret: &str,
    token: &str,
    uid: &str,
    expire_secs: u64,
) {
    if token.is_empty() || access_id.trim().is_empty() || access_secret.trim().is_empty() {
        return;
    }
    // Keep a 120s safety margin before Tuya's expiry (typically 7200s -> cached ~1h58m).
    let ttl_secs = if expire_secs > 0 {
        expire_secs.saturating_sub(120).clamp(60, 7080)
    } else {
        1800
    };
    let key = token_cache_key(region, access_id, access_secret);
    if let Ok(mut map) = token_cache().lock() {
        let now = Instant::now();
        map.retain(|_, v| v.expires_at > now);
        if map.len() >= 16 && !map.contains_key(&key) {
            map.clear();
        }
        map.insert(
            key,
            CachedAccessToken {
                token: token.to_string(),
                uid: uid.to_string(),
                expires_at: now + Duration::from_secs(ttl_secs),
            },
        );
    }
}

fn lookup_cached_token(region: &str, access_id: &str, access_secret: &str) -> Option<(Zeroizing<String>, String)> {
    let key = token_cache_key(region, access_id, access_secret);
    let mut map = token_cache().lock().ok()?;
    let now = Instant::now();
    if let Some(entry) = map.get(&key) {
        if entry.expires_at > now {
            return Some((Zeroizing::new(entry.token.clone()), entry.uid.clone()));
        }
    }
    map.remove(&key);
    None
}

fn invalidate_cached_token(region: &str, access_id: &str, access_secret: &str) {
    let key = token_cache_key(region, access_id, access_secret);
    if let Ok(mut map) = token_cache().lock() {
        map.remove(&key);
    }
}

/// Immediately clears and zeroizes all cached Tuya Developer OAuth access tokens in memory.
pub fn clear_token_cache() {
    if let Ok(mut map) = token_cache().lock() {
        map.clear();
    }
    crate::ai_guard::reset_cloud_circuit();
}

static TOKEN_FETCH_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn fetch_fresh_access_token(
    region: &str,
    access_id: &str,
    access_secret: &str,
) -> Result<(Zeroizing<String>, String), String> {
    if access_id.trim().is_empty() || access_secret.trim().is_empty() {
        return Err("Configure your own Tuya IoT OpenAPI Access ID & Access Secret in [Cloud Setup (BYOK)] (developer.tuya.com).".to_string());
    }
    let _singleflight = TOKEN_FETCH_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(hit) = lookup_cached_token(region, access_id, access_secret) {
        return Ok(hit);
    }
    let acc_id = access_id.trim();
    let acc_sec = access_secret.trim();
    let val = tuya_signed_call_once(
        region,
        acc_id,
        acc_sec,
        "",
        "GET",
        "/v1.0/token?grant_type=1",
        "",
    )
    .map_err(|(_, msg)| msg)?;
    let token = Zeroizing::new(
        val["result"]["access_token"]
            .as_str()
            .ok_or("Missing access_token in Tuya Cloud response")?
            .to_string(),
    );
    let uid = val["result"]["uid"].as_str().unwrap_or("").to_string();
    let expire_secs = val["result"]["expire_time"].as_u64().unwrap_or(0);
    store_cached_token(region, acc_id, acc_sec, &token, &uid, expire_secs);
    Ok((token, uid))
}

pub(crate) fn get_access_token(
    region: &str,
    access_id: &str,
    access_secret: &str,
) -> Result<(Zeroizing<String>, String), String> {
    if access_id.trim().is_empty() || access_secret.trim().is_empty() {
        return Err("Configure your own Tuya IoT OpenAPI Access ID & Access Secret in [Cloud Setup (BYOK)] (developer.tuya.com).".to_string());
    }
    if let Some(hit) = lookup_cached_token(region, access_id, access_secret) {
        return Ok(hit);
    }
    fetch_fresh_access_token(region, access_id, access_secret)
}

fn parse_cloud_device_obj(item: &Value, fallback_id: &str, default_online: bool) -> Option<CloudDevice> {
    let device_id = item["id"]
        .as_str()
        .or_else(|| item["device_id"].as_str())
        .or_else(|| item["devId"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_id)
        .to_string();
    if device_id.is_empty() {
        return None;
    }
    let custom_name = item["custom_name"]
        .as_str()
        .or_else(|| item["customName"].as_str())
        .unwrap_or("")
        .trim();
    let raw_name = item["name"]
        .as_str()
        .or_else(|| item["device_name"].as_str())
        .unwrap_or("")
        .trim();
    let name = if !custom_name.is_empty() {
        custom_name.to_string()
    } else if !raw_name.is_empty() {
        raw_name.to_string()
    } else {
        "Smart Bulb".to_string()
    };
    let online = item["is_online"]
        .as_bool()
        .or_else(|| item["isOnline"].as_bool())
        .or_else(|| item["online"].as_bool())
        .unwrap_or(default_online);
    let local_key = item["local_key"]
        .as_str()
        .or_else(|| item["localKey"].as_str())
        .unwrap_or("")
        .to_string();
    let product_id = item["product_id"]
        .as_str()
        .or_else(|| item["productId"].as_str())
        .or_else(|| item["productKey"].as_str())
        .unwrap_or("")
        .to_string();
    let product_name = item["product_name"]
        .as_str()
        .or_else(|| item["productName"].as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let model = item["model"]
        .as_str()
        .or_else(|| item["modelName"].as_str())
        .or_else(|| item["product_model"].as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let mac = crate::config::normalize_mac(item["mac"].as_str().unwrap_or(""));
    Some(CloudDevice {
        name,
        device_id,
        local_key,
        uuid: item["uuid"].as_str().unwrap_or("").to_string(),
        ip: item["ip"].as_str().unwrap_or("").to_string(),
        mac,
        product_id,
        product_name,
        model,
        online,
    })
}

fn parse_device_list_value(val: &Value) -> Vec<CloudDevice> {
    let arr_opt = val["result"]
        .as_array()
        .or_else(|| val["result"]["devices"].as_array())
        .or_else(|| val["result"]["list"].as_array());
    let Some(arr) = arr_opt else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| parse_cloud_device_obj(item, "", false))
        .collect()
}

/// Official Tuya Developer OpenAPI hardware factory-info query (`GET /v1.0/devices/factory-infos`
/// with `/v1.0/iot-03/devices/factory-infos` fallback): returns lowercase `device_id -> normalized Wi-Fi MAC`
/// so local LAN IP can be resolved directly at Layer 2 via Windows ARP even when UDP is firewalled!
pub fn fetch_cloud_factory_infos(
    region: &str,
    access_id: &str,
    access_secret: &str,
    device_ids: &[String],
) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let ids: Vec<String> = device_ids
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if ids.is_empty() || access_id.trim().is_empty() || access_secret.trim().is_empty() {
        return out;
    }
    let Ok((mut token, _)) = get_access_token(region, access_id, access_secret) else {
        return out;
    };
    let acc_id = access_id.trim();
    let acc_sec = access_secret.trim();
    for chunk in ids.chunks(20) {
        let joined = chunk
            .iter()
            .map(|id| url_encode_segment(id))
            .collect::<Vec<_>>()
            .join(",");
        let candidates = [
            format!("/v1.0/devices/factory-infos?device_ids={joined}"),
            format!("/v1.0/iot-03/devices/factory-infos?device_ids={joined}"),
        ];
        for path in &candidates {
            if let Ok(val) = tuya_signed_call_mut(region, acc_id, acc_sec, &mut token, "GET", path, "") {
                if let Some(arr) = val["result"].as_array() {
                    let mut got_any = false;
                    for item in arr {
                        let id = item["id"]
                            .as_str()
                            .or_else(|| item["device_id"].as_str())
                            .unwrap_or("")
                            .trim();
                        let mac = crate::config::normalize_mac(item["mac"].as_str().unwrap_or(""));
                        if !id.is_empty() && !mac.is_empty() {
                            out.insert(id.to_ascii_lowercase(), mac);
                            got_any = true;
                        }
                    }
                    if got_any {
                        break;
                    }
                }
            }
        }
    }
    out
}

fn enrich_devices_with_factory_macs(
    region: &str,
    acc_id: &str,
    acc_sec: &str,
    devs: &mut [CloudDevice],
) {
    let missing: Vec<String> = devs
        .iter()
        .filter(|d| d.mac.is_empty() && !d.device_id.trim().is_empty())
        .map(|d| d.device_id.clone())
        .collect();
    if missing.is_empty() {
        return;
    }
    let macs = fetch_cloud_factory_infos(region, acc_id, acc_sec, &missing);
    for d in devs.iter_mut() {
        if d.mac.is_empty() {
            if let Some(m) = macs.get(&d.device_id.trim().to_ascii_lowercase()) {
                d.mac = m.clone();
            }
        }
    }
}

fn fetch_v2_thing_devices_paginated(
    region: &str,
    acc_id: &str,
    acc_sec: &str,
    token: &mut Zeroizing<String>,
) -> Result<Vec<CloudDevice>, String> {
    let mut all: Vec<CloudDevice> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut last_id = String::new();
    // Fetch up to 10 pages (200 devices) using OpenAPI v2.0 `last_id` cursor pagination.
    for _page in 0..10 {
        let path = if last_id.is_empty() {
            "/v2.0/cloud/thing/device?page_size=20".to_string()
        } else {
            format!(
                "/v2.0/cloud/thing/device?page_size=20&last_id={}",
                url_encode_segment(&last_id)
            )
        };
        let val = tuya_signed_call_mut(region, acc_id, acc_sec, token, "GET", &path, "")?;
        let page_devs = parse_device_list_value(&val);
        let page_len = page_devs.len();
        let next_last = page_devs.last().map(|d| d.device_id.clone()).unwrap_or_default();
        for d in page_devs {
            if seen.insert(d.device_id.clone()) {
                all.push(d);
            }
        }
        if page_len < 20 || next_last.is_empty() || next_last == last_id {
            break;
        }
        last_id = next_last;
    }
    Ok(all)
}

fn finalize_cloud_device_list(
    region: &str,
    acc_id: &str,
    acc_sec: &str,
    mut devs: Vec<CloudDevice>,
) -> Vec<CloudDevice> {
    for d in &mut devs {
        if d.local_key.len() != 16 {
            if let Ok(full) = get_device_detail(region, acc_id, acc_sec, &d.device_id) {
                if !full.local_key.is_empty() {
                    d.local_key = full.local_key.clone();
                }
                if d.uuid.is_empty() && !full.uuid.is_empty() {
                    d.uuid = full.uuid.clone();
                }
                if d.mac.is_empty() && !full.mac.is_empty() {
                    d.mac = full.mac.clone();
                }
            }
        }
    }
    enrich_devices_with_factory_macs(region, acc_id, acc_sec, &mut devs);
    devs
}

pub fn fetch_cloud_devices(
    region: &str,
    access_id: &str,
    access_secret: &str,
    uid_override: &str,
) -> Result<Vec<CloudDevice>, String> {
    let (mut token, _default_uid) = get_access_token(region, access_id, access_secret)?;
    let acc_id = access_id.trim();
    let acc_sec = access_secret.trim();
    let mut last_err: Option<String> = None;
    let mut any_success = false;

    if !uid_override.trim().is_empty() {
        let path = format!("/v1.0/users/{}/devices", url_encode_segment(uid_override.trim()));
        match tuya_signed_call_mut(region, acc_id, acc_sec, &mut token, "GET", &path, "") {
            Ok(val) => {
                any_success = true;
                let devs = parse_device_list_value(&val);
                if !devs.is_empty() {
                    return Ok(finalize_cloud_device_list(region, acc_id, acc_sec, devs));
                }
            }
            Err(e) => last_err = Some(e),
        }
    }

    match fetch_v2_thing_devices_paginated(region, acc_id, acc_sec, &mut token) {
        Ok(devs) => {
            any_success = true;
            if !devs.is_empty() {
                return Ok(finalize_cloud_device_list(region, acc_id, acc_sec, devs));
            }
        }
        Err(e) => last_err = Some(e),
    }

    match tuya_signed_call_mut(
        region,
        acc_id,
        acc_sec,
        &mut token,
        "GET",
        "/v1.0/iot-01/associated-users/devices?last_row_key=",
        "",
    ) {
        Ok(val) => {
            any_success = true;
            let devs = parse_device_list_value(&val);
            if !devs.is_empty() {
                return Ok(finalize_cloud_device_list(region, acc_id, acc_sec, devs));
            }
        }
        Err(e) => last_err = Some(e),
    }

    // Always also check Asset-based devices (phone-free pairing via /v1.0/iot-03/device-registration/token),
    // even when user-linked device endpoints returned permission/subscription errors!
    if let Ok(assets_val) = tuya_signed_call_mut(
        region,
        acc_id,
        acc_sec,
        &mut token,
        "GET",
        "/v1.0/iot-02/assets/-1/sub-assets?page_no=1&page_size=20",
        "",
    ) {
        any_success = true;
        if let Some(arr) = assets_val["result"]["list"].as_array() {
            let mut found = Vec::new();
            for a in arr {
                let Some(aid) = a["asset_id"].as_str().filter(|s| !s.is_empty()) else { continue };
                if let Ok(adev) = tuya_signed_call_mut(
                    region,
                    acc_id,
                    acc_sec,
                    &mut token,
                    "GET",
                    &format!("/v1.0/iot-02/assets/{}/devices?page_size=20", url_encode_segment(aid)),
                    "",
                ) {
                    if let Some(dlist) = adev["result"]["list"].as_array() {
                        for item in dlist {
                            let did = item["device_id"]
                                .as_str()
                                .or_else(|| item["id"].as_str())
                                .unwrap_or("");
                            if !did.is_empty() {
                                if let Ok(full) = get_device_detail(region, acc_id, acc_sec, did) {
                                    found.push(full);
                                }
                            }
                        }
                    }
                }
            }
            if !found.is_empty() {
                enrich_devices_with_factory_macs(region, acc_id, acc_sec, &mut found);
                return Ok(found);
            }
        }
    }
    if any_success {
        return Ok(Vec::new());
    }
    Err(last_err.unwrap_or_else(|| "No devices found on this Tuya IoT project.".to_string()))
}

#[derive(Clone)]
pub struct PairingToken {
    pub region_prefix: String,
    pub raw_token: String,
    pub secret: String,
    pub full_token: String,
    pub asset_id: String,
    pub expire_secs: u64,
}

impl fmt::Debug for PairingToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PairingToken")
            .field("region_prefix", &self.region_prefix)
            .field("raw_token", &"***")
            .field("secret", &"***")
            .field("full_token", &"***")
            .field("asset_id", &self.asset_id)
            .field("expire_secs", &self.expire_secs)
            .finish()
    }
}

impl Drop for PairingToken {
    fn drop(&mut self) {
        self.raw_token.zeroize();
        self.secret.zeroize();
        self.full_token.zeroize();
    }
}

fn ensure_default_asset(
    region: &str,
    access_id: &str,
    access_secret: &str,
    token: &str,
) -> Result<String, String> {
    let list_val = tuya_signed_call(
        region,
        access_id,
        access_secret,
        token,
        "GET",
        "/v1.0/iot-02/assets/-1/sub-assets?page_no=1&page_size=20",
        "",
    )?;
    if let Some(arr) = list_val["result"]["list"].as_array() {
        // Prefer an existing asset named SmartBulb-LAN / SmartHome, otherwise reuse the first existing asset
        if let Some(preferred) = arr.iter().find(|a| {
            let n = a["asset_name"]
                .as_str()
                .or_else(|| a["name"].as_str())
                .unwrap_or("");
            n.eq_ignore_ascii_case("SmartBulb-LAN") || n.eq_ignore_ascii_case("SmartHome")
        }) {
            if let Some(id) = preferred["asset_id"].as_str() {
                if !id.is_empty() {
                    return Ok(id.to_string());
                }
            }
        }
        if let Some(first) = arr.first() {
            if let Some(id) = first["asset_id"].as_str() {
                if !id.is_empty() {
                    return Ok(id.to_string());
                }
            }
        }
    }

    let create_body = json!({
        "name": "SmartBulb-LAN",
        "parent_asset_id": "-1"
    })
    .to_string();
    let created = tuya_signed_call(
        region,
        access_id,
        access_secret,
        token,
        "POST",
        "/v1.0/iot-02/assets",
        &create_body,
    )?;
    let asset_id = created["result"]
        .as_str()
        .or_else(|| created["result"]["asset_id"].as_str())
        .unwrap_or("")
        .to_string();
    if asset_id.is_empty() {
        return Err(format!("Could not create Tuya Cloud Asset: {created}"));
    }
    Ok(asset_id)
}

/// Generate an official phone-free Wi-Fi pairing token directly from your Tuya IoT Developer project
/// (auto-creates/reuses an Asset and calls `POST /v1.0/iot-03/device-registration/token` — ZERO mobile app needed!).
pub fn create_pairing_token_auto_ext(
    region: &str,
    access_id: &str,
    access_secret: &str,
    uid_override: &str,
    pairing_type: &str,
    ble_uuid: Option<&str>,
) -> Result<PairingToken, String> {
    let acc_id = access_id.trim();
    let acc_sec = access_secret.trim();
    let (token, admin_uid) = get_access_token(region, acc_id, acc_sec)?;
    let eff_uid = if uid_override.trim().is_empty() {
        admin_uid
    } else {
        uid_override.trim().to_string()
    };
    if eff_uid.is_empty() {
        return Err("Tuya Cloud did not return a project UID.".to_string());
    }

    let asset_id = ensure_default_asset(region, acc_id, acc_sec, &token)?;
    let pt = match pairing_type.trim().to_ascii_uppercase().as_str() {
        "AP" => "AP",
        "EZ" => "EZ",
        _ => "BLE",
    };

    let mut body_obj = json!({
        "pairing_type": pt,
        "uid": eff_uid,
        "time_zone_id": local_timezone_id(),
        "asset_id": asset_id
    });
    if pt == "BLE" {
        if let Some(u) = ble_uuid.map(|s| s.trim()).filter(|s| !s.is_empty()) {
            body_obj["extension"] = json!({ "uuid": u });
        }
    }
    let body = body_obj.to_string();
    let val = tuya_signed_call(
        region,
        acc_id,
        acc_sec,
        &token,
        "POST",
        "/v1.0/iot-03/device-registration/token",
        &body,
    )?;

    let reg = val["result"]["region"].as_str().unwrap_or("").to_string();
    let raw_tok = val["result"]["token"].as_str().unwrap_or("").to_string();
    let sec = val["result"]["secret"].as_str().unwrap_or("").to_string();
    let expire_secs = val["result"]["expire_time"].as_u64().unwrap_or(300);
    if raw_tok.is_empty() {
        return Err(format!("Unexpected pairing token response: {val}"));
    }
    let full_token = format!("{reg}{raw_tok}{sec}");
    Ok(PairingToken {
        region_prefix: reg,
        raw_token: raw_tok,
        secret: sec,
        full_token,
        asset_id,
        expire_secs,
    })
}

pub fn create_pairing_token_auto(
    region: &str,
    access_id: &str,
    access_secret: &str,
    uid_override: &str,
    pairing_type: &str,
) -> Result<PairingToken, String> {
    create_pairing_token_auto_ext(region, access_id, access_secret, uid_override, pairing_type, None)
}

pub fn create_wifi_pairing_token(
    region: &str,
    access_id: &str,
    access_secret: &str,
    uid_override: &str,
) -> Result<String, String> {
    create_pairing_token_auto(region, access_id, access_secret, uid_override, "BLE")
        .map(|pt| pt.full_token.clone())
}

fn parse_single_device_detail(val: &Value, dev_id: &str) -> CloudDevice {
    parse_cloud_device_obj(&val["result"], dev_id, true).unwrap_or(CloudDevice {
        name: "Smart Bulb".to_string(),
        device_id: dev_id.to_string(),
        local_key: String::new(),
        uuid: String::new(),
        ip: String::new(),
        mac: String::new(),
        product_id: String::new(),
        product_name: String::new(),
        model: String::new(),
        online: true,
    })
}

pub fn get_device_detail(
    region: &str,
    access_id: &str,
    access_secret: &str,
    device_id: &str,
) -> Result<CloudDevice, String> {
    let acc_id = access_id.trim();
    let acc_sec = access_secret.trim();
    let dev_id = device_id.trim();
    let dev_enc = url_encode_segment(dev_id);
    let (mut token, _) = get_access_token(region, acc_id, acc_sec)?;
    // Query /v1.0/iot-03/devices/{id} FIRST (same cluster as device-registration token — zero replication lag!),
    // then /v2.0/cloud/thing/{id}, then /v1.0/devices/{id}. Require a 16-char local_key before stopping early.
    let paths = [
        format!("/v1.0/iot-03/devices/{dev_enc}"),
        format!("/v2.0/cloud/thing/{dev_enc}"),
        format!("/v1.0/devices/{dev_enc}"),
    ];
    let mut best: Option<CloudDevice> = None;
    let mut last_err = String::new();
    for path in &paths {
        match tuya_signed_call_mut(region, acc_id, acc_sec, &mut token, "GET", path, "") {
            Ok(val) => {
                let d = parse_single_device_detail(&val, dev_id);
                if d.local_key.len() == 16 {
                    return Ok(d);
                }
                if best.is_none() || (!d.local_key.is_empty() && best.as_ref().map(|b| b.local_key.is_empty()).unwrap_or(true)) {
                    best = Some(d);
                }
            }
            Err(e) => last_err = e,
        }
    }
    best.ok_or_else(|| {
        if last_err.is_empty() {
            format!("Could not fetch device details for {dev_id}")
        } else {
            last_err
        }
    })
}

/// Fetch complete device details (with 16-char Local Key), retrying across Tuya Cloud propagation delay right after pairing.
pub fn fetch_device_detail_with_key_retry(
    region: &str,
    access_id: &str,
    access_secret: &str,
    uid_override: &str,
    device_id: &str,
    max_attempts: u32,
) -> Option<CloudDevice> {
    let mut best: Option<CloudDevice> = None;
    for attempt in 0..max_attempts.max(1) {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(1500));
        }
        if let Ok(d) = get_device_detail(region, access_id, access_secret, device_id) {
            if d.local_key.len() == 16 {
                return Some(d);
            }
            best = Some(d);
        }
        if let Ok(devs) = fetch_cloud_devices(region, access_id, access_secret, uid_override) {
            if let Some(found) = devs
                .into_iter()
                .find(|d| d.device_id == device_id && d.local_key.len() == 16)
            {
                return Some(found);
            }
        }
    }
    best
}

/// Poll Tuya Cloud once to see if a device finished pairing using `raw_token`.
pub fn poll_pairing_token(
    region: &str,
    access_id: &str,
    access_secret: &str,
    uid_override: &str,
    raw_token: &str,
) -> Result<Option<CloudDevice>, String> {
    let acc_id = access_id.trim();
    let acc_sec = access_secret.trim();
    let tok_enc = url_encode_segment(raw_token.trim());
    let (mut token, _) = get_access_token(region, acc_id, acc_sec)?;

    let val = tuya_signed_call_mut(
        region,
        acc_id,
        acc_sec,
        &mut token,
        "GET",
        &format!("/v1.0/iot-03/device-registration/tokens/{tok_enc}"),
        "",
    )
    .or_else(|_| {
        tuya_signed_call_mut(
            region,
            acc_id,
            acc_sec,
            &mut token,
            "GET",
            &format!("/v1.0/device/paring/tokens/{tok_enc}"),
            "",
        )
    })?;

    if let Some(errs) = val["result"]["errorDevices"]
        .as_array()
        .or_else(|| val["result"]["error_devices"].as_array())
        .or_else(|| val["result"]["failed"].as_array())
    {
        if let Some(first_err) = errs.first() {
            let code = first_err
                .get("code")
                .or_else(|| first_err.get("errorCode"))
                .map(|v| v.as_str().map(|s| s.to_string()).unwrap_or_else(|| v.to_string()))
                .unwrap_or_default();
            let msg = first_err["msg"]
                .as_str()
                .or_else(|| first_err["errorMsg"].as_str())
                .unwrap_or("device failed cloud binding");
            return Err(format!("Cloud rejected pairing ({code}): {msg}"));
        }
    }

    let succ = val["result"]["successDevices"]
        .as_array()
        .or_else(|| val["result"]["success_devices"].as_array())
        .or_else(|| val["result"]["success"].as_array());
    if let Some(arr) = succ {
        if let Some(first) = arr.first() {
            let dev_id = first["id"]
                .as_str()
                .or_else(|| first["device_id"].as_str())
                .or_else(|| first["devId"].as_str())
                .or_else(|| first.as_str())
                .unwrap_or("");
            if !dev_id.is_empty() {
                if let Some(full) = fetch_device_detail_with_key_retry(region, acc_id, acc_sec, uid_override, dev_id, 6) {
                    return Ok(Some(full));
                }
                if let Some(parsed) = parse_cloud_device_obj(first, dev_id, true) {
                    return Ok(Some(parsed));
                }
            }
        }
    }
    Ok(None)
}

/// Wait up to `timeout_secs` for a newly paired bulb to activate in Tuya Cloud and return its `Device ID` + 16-char `Local Key`.
/// `known_before` holds `(device_id, local_key)` pairs present before pairing so re-pairing the SAME bulb with a NEW Local Key is also detected!
pub fn wait_for_paired_bulb(
    region: &str,
    access_id: &str,
    access_secret: &str,
    uid_override: &str,
    raw_token: &str,
    known_before: &[(String, String)],
    timeout_secs: u64,
) -> Result<CloudDevice, String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(timeout_secs.max(10));
    let mut attempt = 0u32;
    let mut last_poll_err: Option<String> = None;
    while std::time::Instant::now() < deadline {
        attempt += 1;
        match poll_pairing_token(region, access_id, access_secret, uid_override, raw_token) {
            Ok(Some(mut dev)) => {
                if dev.local_key.len() != 16 {
                    if let Some(full) = fetch_device_detail_with_key_retry(region, access_id, access_secret, uid_override, &dev.device_id, 4) {
                        dev = full;
                    }
                }
                return Ok(dev);
            }
            Ok(None) => {}
            Err(e) => {
                if e.starts_with("Cloud rejected pairing") {
                    return Err(e);
                }
                // Transient network/offline errors (e.g. PC switching back from SoftAP hotspot to home Wi-Fi)
                // must keep polling until the deadline rather than aborting immediately.
                last_poll_err = Some(e);
            }
        }
        if attempt.is_multiple_of(2) {
            if let Ok(devs) = fetch_cloud_devices(region, access_id, access_secret, uid_override) {
                if let Some(new_dev) = devs.into_iter().find(|d| {
                    d.local_key.len() == 16
                        && !known_before
                            .iter()
                            .any(|(id, lk)| id == &d.device_id && lk == &d.local_key)
                }) {
                    return Ok(new_dev);
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(2500));
    }
    let extra = last_poll_err
        .map(|e| format!(" Last network note: {e}."))
        .unwrap_or_default();
    Err(format!(
        "Timed out after {timeout_secs}s waiting for the bulb to register in Tuya Cloud.{extra} Double-check your 2.4 GHz Wi-Fi password and that the bulb stopped blinking; then click [Fetch Devices & Keys]."
    ))
}

// =========================================================================
// OFFICIAL BYOK OPENAPI REMOTE CONTROL & SCHEMA SYNCHRONIZATION
// =========================================================================

pub fn hex_hsv_v2_to_cloud_json(hex12: &str) -> Option<String> {
    if !hex12.is_ascii() || hex12.len() < 12 {
        return None;
    }
    let h = u16::from_str_radix(&hex12[0..4], 16).ok()?;
    let s = u16::from_str_radix(&hex12[4..8], 16).ok()?;
    let v = u16::from_str_radix(&hex12[8..12], 16).ok()?;
    Some(json!({ "h": h, "s": s, "v": v }).to_string())
}

fn hex_hsv_v1_to_cloud_json(hex14: &str) -> Option<String> {
    if !hex14.is_ascii() || hex14.len() != 14 {
        return None;
    }
    let h = u16::from_str_radix(&hex14[6..10], 16).ok()?;
    let s = u8::from_str_radix(&hex14[10..12], 16).ok()? as u16;
    let v = u8::from_str_radix(&hex14[12..14], 16).ok()? as u16;
    Some(json!({ "h": h, "s": s, "v": v }).to_string())
}

pub fn cloud_json_to_hex_hsv_v2(val: &Value) -> Option<String> {
    let parsed: Value = if let Some(s) = val.as_str() {
        if s.len() == 12 && s.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(s.to_ascii_lowercase());
        }
        serde_json::from_str(s).ok()?
    } else {
        val.clone()
    };
    let h = (parsed.get("h").and_then(|v| v.as_u64())? % 360) as u16;
    let s = parsed.get("s").and_then(|v| v.as_u64())?.min(1000) as u16;
    let v = parsed.get("v").and_then(|v| v.as_u64())?.min(1000) as u16;
    Some(format!("{h:04x}{s:04x}{v:04x}"))
}

/// Convert LAN scene_data_v2 hex into native JSON Object required by Tuya Cloud OpenAPI (`scene_data_v2`).
pub fn hex_scene_v2_to_cloud_value(hex: &str, scene_min: u8, scene_max: u8) -> Option<Value> {
    if !hex.is_ascii() || hex.len() < 28 || !(hex.len() - 2).is_multiple_of(26) {
        return None;
    }
    let raw_num = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let lo = scene_min.max(1);
    let hi = scene_max.max(lo);
    let scene_num = raw_num.saturating_add(lo).clamp(lo, hi);
    let mut units = Vec::new();
    let mut pos = 2;
    while pos + 26 <= hex.len() {
        let u = &hex[pos..pos + 26];
        let switch_dur = u8::from_str_radix(&u[0..2], 16).ok()?;
        let change_dur = u8::from_str_radix(&u[2..4], 16).ok()?;
        let change_mode = u8::from_str_radix(&u[4..6], 16).ok()?;
        let mode_str = match change_mode {
            1 => "jump",
            2 => "gradient",
            _ => "static",
        };
        let h = u16::from_str_radix(&u[6..10], 16).ok()?;
        let s = u16::from_str_radix(&u[10..14], 16).ok()?;
        let v = u16::from_str_radix(&u[14..18], 16).ok()?;
        let bright = u16::from_str_radix(&u[18..22], 16).ok()?;
        let temp = u16::from_str_radix(&u[22..26], 16).ok()?;
        units.push(json!({
            "unit_switch_duration": switch_dur,
            "unit_gradient_duration": change_dur,
            "unit_change_mode": mode_str,
            "h": h,
            "s": s,
            "v": v,
            "bright": bright,
            "temperature": temp,
        }));
        pos += 26;
    }
    Some(json!({ "scene_num": scene_num, "scene_units": units }))
}

pub fn dps_to_cloud_commands_with_profile(dps: &Map<String, Value>, prof: &DeviceProfile) -> Vec<Value> {
    let mut cmds = Vec::new();
    let mut keys: Vec<&String> = dps.keys().collect();
    keys.sort_by_key(|k| {
        let ks = k.as_str();
        if ks == prof.dp_power || ks == "20" || ks == "1" || ks == prof.code_power || ks == "switch_led" {
            0
        } else if ks == prof.dp_work_mode || ks == "21" || ks == "2" || ks == prof.code_work_mode || ks == "work_mode" {
            1
        } else {
            2
        }
    });
    for k in keys {
        let v = &dps[k];
        let ks = k.as_str();
        if ks == prof.dp_power || ks == "20" || ks == "1" {
            cmds.push(json!({ "code": prof.code_power, "value": v }));
        } else if ks == prof.dp_work_mode || ks == "21" || ks == "2" {
            cmds.push(json!({ "code": prof.code_work_mode, "value": v }));
        } else if ks == prof.dp_bright || ks == "22" || ks == "3" {
            let code = if ks == "3" && prof.dp_bright != "3" { "bright_value" } else { prof.code_bright.as_str() };
            cmds.push(json!({ "code": code, "value": v }));
        } else if ks == prof.dp_temp || ks == "23" || ks == "4" {
            let code = if ks == "4" && prof.dp_temp != "4" { "temp_value" } else { prof.code_temp.as_str() };
            cmds.push(json!({ "code": code, "value": v }));
        } else if ks == prof.dp_colour || ks == "24" || ks == "5" {
            let code = if ks == "5" && prof.dp_colour != "5" { "colour_data" } else { prof.code_colour.as_str() };
            if let Some(hex) = v.as_str() {
                if hex.len() == 12 {
                    if let Some(cjson) = hex_hsv_v2_to_cloud_json(hex) {
                        cmds.push(json!({ "code": code, "value": cjson }));
                        continue;
                    }
                } else if hex.len() == 14 {
                    if let Some(cjson) = hex_hsv_v1_to_cloud_json(hex) {
                        cmds.push(json!({ "code": code, "value": cjson }));
                        continue;
                    }
                }
            }
            cmds.push(json!({ "code": code, "value": v }));
        } else if ks == prof.dp_scene || ks == "25" || ks == "6" || ks == "scene_data_v2" || ks == "scene_data" {
            let code = if ks == "6" && prof.dp_scene != "6" { "scene_data" } else { prof.code_scene.as_str() };
            if let Some(s) = v.as_str() {
                let st = s.trim();
                if st.starts_with('{') {
                    if let Ok(obj) = serde_json::from_str::<Value>(st) {
                        cmds.push(json!({ "code": code, "value": obj }));
                        continue;
                    }
                }
                if let Some(sobj) = hex_scene_v2_to_cloud_value(st, prof.scene_min, prof.scene_max) {
                    cmds.push(json!({ "code": code, "value": sobj }));
                    continue;
                }
            }
            cmds.push(json!({ "code": code, "value": v }));
        } else if ks == prof.dp_countdown || ks == "26" || ks == "7" {
            cmds.push(json!({ "code": prof.code_countdown, "value": v }));
        } else if ks == prof.dp_dnd || ks == "34" {
            cmds.push(json!({ "code": prof.code_dnd, "value": v }));
        } else {
            cmds.push(json!({ "code": ks, "value": v }));
        }
    }
    cmds
}

pub fn cloud_status_list_to_dps(statuses: &[Value], prof: &DeviceProfile) -> Map<String, Value> {
    let mut dps = Map::new();
    for item in statuses {
        let Some(code) = item.get("code").and_then(|v| v.as_str()) else { continue };
        let Some(val) = item.get("value") else { continue };
        if code == prof.code_power || code == "switch_led" || code == "switch" || code == "switch_1" {
            dps.insert(prof.dp_power.clone(), val.clone());
        } else if code == prof.code_work_mode || code == "work_mode" {
            dps.insert(prof.dp_work_mode.clone(), val.clone());
        } else if code == prof.code_bright || code == "bright_value_v2" || code == "bright_value" {
            dps.insert(prof.dp_bright.clone(), val.clone());
        } else if code == prof.code_temp || code == "temp_value_v2" || code == "temp_value" {
            dps.insert(prof.dp_temp.clone(), val.clone());
        } else if code == prof.code_colour || code == "colour_data_v2" || code == "colour_data" {
            if let Some(hex12) = cloud_json_to_hex_hsv_v2(val) {
                dps.insert(prof.dp_colour.clone(), Value::String(hex12));
            }
        } else if code == prof.code_scene || code == "scene_data_v2" || code == "scene_data" {
            dps.insert(prof.dp_scene.clone(), val.clone());
        } else if code == prof.code_countdown || code == "countdown_1" || code == "countdown" {
            dps.insert(prof.dp_countdown.clone(), val.clone());
        } else if code == prof.code_dnd || code == "do_not_disturb" {
            dps.insert(prof.dp_dnd.clone(), val.clone());
        } else {
            dps.insert(code.to_string(), val.clone());
        }
    }
    dps
}

/// Maps Tuya OpenAPI v2.0 Thing Shadow properties (`GET /v2.0/cloud/thing/{id}/shadow/properties`)
/// into local DP key/value pairs using `DeviceProfile` (falling back to numeric `dp_id` when present).
pub fn parse_v2_shadow_properties_to_dps(props: &[Value], prof: &DeviceProfile) -> Map<String, Value> {
    let mut dps = cloud_status_list_to_dps(props, prof);
    for item in props {
        let Some(val) = item.get("value") else { continue };
        let Some(dp_id) = item
            .get("dp_id")
            .and_then(|v| v.as_u64().map(|n| n.to_string()).or_else(|| v.as_str().map(|s| s.trim().to_string())))
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if !dps.contains_key(&dp_id) {
            if let Some(code) = item.get("code").and_then(|v| v.as_str()) {
                if dps.contains_key(code) {
                    dps.remove(code);
                }
            }
            if dp_id == prof.dp_colour {
                if let Some(hex12) = cloud_json_to_hex_hsv_v2(val) {
                    dps.insert(dp_id, Value::String(hex12));
                    continue;
                }
            }
            dps.insert(dp_id, val.clone());
        }
    }
    dps
}

/// Converts local DPs into the serialized JSON object string expected by
/// `POST /v2.0/cloud/thing/{id}/shadow/properties/issue` (`{"properties": "{...}"}`).
pub fn dps_to_v2_shadow_properties_json(dps: &Map<String, Value>, prof: &DeviceProfile) -> Option<String> {
    let cmds = dps_to_cloud_commands_with_profile(dps, prof);
    if cmds.is_empty() {
        return None;
    }
    let mut props = Map::new();
    for cmd in cmds {
        if let (Some(code), Some(val)) = (cmd.get("code").and_then(|v| v.as_str()), cmd.get("value")) {
            props.insert(code.to_string(), val.clone());
        }
    }
    if props.is_empty() {
        return None;
    }
    serde_json::to_string(&Value::Object(props)).ok()
}

fn parse_cloud_online_flag(obj: &Value) -> bool {
    obj.get("is_online")
        .or_else(|| obj.get("isOnline"))
        .or_else(|| obj.get("online"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

static SHADOW_LAST_TS: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();

fn record_shadow_time_ms(device_id: &str, ts_ms: u64) {
    let key = device_id.trim().to_ascii_lowercase();
    if key.is_empty() || ts_ms == 0 {
        return;
    }
    if let Ok(mut guard) = SHADOW_LAST_TS.get_or_init(|| Mutex::new(HashMap::new())).lock() {
        guard.insert(key, ts_ms);
    }
}

/// Returns the newest server-side `time` (Unix ms) observed from `/v2.0/cloud/thing/{id}/shadow/properties`
/// for `device_id`, enabling zero-extra-call anti-stale freshness checks in Live Sync.
pub fn last_shadow_time_ms(device_id: &str) -> Option<u64> {
    let key = device_id.trim().to_ascii_lowercase();
    SHADOW_LAST_TS
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.get(&key).copied())
        .filter(|&v| v > 0)
}

fn fetch_device_status_dps(
    region: &str,
    acc_id: &str,
    acc_sec: &str,
    token: &mut Zeroizing<String>,
    dev_id: &str,
    detail: &Value,
    profile: &DeviceProfile,
) -> Map<String, Value> {
    let dev_enc = url_encode_segment(dev_id);
    // 1. Modern OpenAPI v2.0 Thing Shadow Properties
    if let Ok(sh_resp) = tuya_signed_call_mut(
        region,
        acc_id,
        acc_sec,
        token,
        "GET",
        &format!("/v2.0/cloud/thing/{dev_enc}/shadow/properties"),
        "",
    ) {
        if let Some(props) = sh_resp["result"]["properties"]
            .as_array()
            .or_else(|| sh_resp["result"].as_array())
        {
            if !props.is_empty() {
                if let Some(ts) = crate::tuya_cloud_ext::shadow_latest_time_ms(props) {
                    record_shadow_time_ms(dev_id, ts);
                }
                return parse_v2_shadow_properties_to_dps(props, profile);
            }
        }
    }
    // 2. Classic IoT Core v1.0 status array
    if let Ok(st_resp) = tuya_signed_call_mut(
        region,
        acc_id,
        acc_sec,
        token,
        "GET",
        &format!("/v1.0/iot-03/devices/{dev_enc}/status"),
        "",
    ) {
        if let Some(statuses) = st_resp["result"].as_array() {
            if !statuses.is_empty() {
                return cloud_status_list_to_dps(statuses, profile);
            }
        }
    }
    // 3. Fallback to status embedded inside `/v2.0/cloud/thing/{id}` or `/v1.0/devices/{id}`
    let embedded = detail
        .get("status")
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    cloud_status_list_to_dps(embedded, profile)
}

/// Official BYOK Cloud sync: works for BOTH Asset-bound (phone-free) and App-linked devices!
/// Uses OpenAPI v2.0 Thing Detail + Shadow Properties (with `/v1.0/iot-03/...` fallbacks).
pub fn query_cloud_full(
    region: &str,
    access_id: &str,
    access_secret: &str,
    device_id: &str,
    profile: &mut DeviceProfile,
) -> Result<(Map<String, Value>, bool), String> {
    let dev_id = device_id.trim();
    if dev_id.is_empty() {
        return Err("Device ID is empty. Fetch devices in [Cloud Setup (BYOK)] or enter Device ID first.".to_string());
    }
    let dev_enc = url_encode_segment(dev_id);
    let acc_id = access_id.trim();
    let acc_sec = access_secret.trim();
    let (mut token, _) = get_access_token(region, acc_id, acc_sec)?;

    let spec = tuya_signed_call_mut(
        region,
        acc_id,
        acc_sec,
        &mut token,
        "GET",
        &format!("/v1.0/iot-03/devices/{dev_enc}/specification"),
        "",
    )
    .or_else(|_| {
        tuya_signed_call_mut(
            region,
            acc_id,
            acc_sec,
            &mut token,
            "GET",
            &format!("/v1.0/devices/{dev_enc}/specifications"),
            "",
        )
    })
    .or_else(|_| {
        tuya_signed_call_mut(
            region,
            acc_id,
            acc_sec,
            &mut token,
            "GET",
            &format!("/v2.0/cloud/thing/{dev_enc}/model"),
            "",
        )
    })
    .map(|v| v["result"].clone())
    .unwrap_or(Value::Null);

    let detail_resp = tuya_signed_call_mut(
        region,
        acc_id,
        acc_sec,
        &mut token,
        "GET",
        &format!("/v2.0/cloud/thing/{dev_enc}"),
        "",
    )
    .or_else(|_| {
        tuya_signed_call_mut(
            region,
            acc_id,
            acc_sec,
            &mut token,
            "GET",
            &format!("/v1.0/devices/{dev_enc}"),
            "",
        )
    })?;
    let detail = &detail_resp["result"];
    profile.apply_cloud_identity(detail);
    if !spec.is_null() {
        profile.update_from_cloud_schema_with_source(&spec, detail, "dev");
    }

    let online = parse_cloud_online_flag(detail);
    let dps = fetch_device_status_dps(region, acc_id, acc_sec, &mut token, dev_id, detail, profile);
    Ok((dps, online))
}

/// Fast BYOK Cloud live-state read ONLY (power, brightness, color, scene, timer, online).
/// Uses OpenAPI v2.0 Thing Detail + Shadow Properties (with v1.0 fallback); never alters `DeviceProfile`.
pub fn query_cloud_status_only(
    region: &str,
    access_id: &str,
    access_secret: &str,
    device_id: &str,
    profile: &DeviceProfile,
) -> Result<(Map<String, Value>, bool), String> {
    let dev_id = device_id.trim();
    if dev_id.is_empty() {
        return Err("Device ID is empty. Fetch devices in [Tuya Developer (BYOK)] or enter Device ID first.".to_string());
    }
    let dev_enc = url_encode_segment(dev_id);
    let acc_id = access_id.trim();
    let acc_sec = access_secret.trim();
    let (mut token, _) = get_access_token(region, acc_id, acc_sec)?;

    let detail_resp = tuya_signed_call_mut(
        region,
        acc_id,
        acc_sec,
        &mut token,
        "GET",
        &format!("/v2.0/cloud/thing/{dev_enc}"),
        "",
    )
    .or_else(|_| {
        tuya_signed_call_mut(
            region,
            acc_id,
            acc_sec,
            &mut token,
            "GET",
            &format!("/v1.0/devices/{dev_enc}"),
            "",
        )
    })?;
    let detail = &detail_resp["result"];
    let online = parse_cloud_online_flag(detail);
    let dps = fetch_device_status_dps(region, acc_id, acc_sec, &mut token, dev_id, detail, profile);
    Ok((dps, online))
}

/// Batch status map keyed by lowercase `device_id` -> `(dps, online)`.
pub type CloudBatchStatusMap = HashMap<String, (Map<String, Value>, bool)>;

/// OpenAPI v2.0 batch status query (`GET /v2.0/cloud/thing/batch?device_ids=...`, up to 20 per call):
/// fetches online state and any embedded status for all target bulbs in a single round-trip, then
/// refreshes Shadow Properties ONLY for online bulbs whose batch payload omitted `status`.
pub fn query_cloud_batch_status(
    region: &str,
    access_id: &str,
    access_secret: &str,
    targets: &[(String, DeviceProfile)],
) -> Result<CloudBatchStatusMap, String> {
    let valid: Vec<(&str, &DeviceProfile)> = targets
        .iter()
        .map(|(id, prof)| (id.trim(), prof))
        .filter(|(id, _)| !id.is_empty())
        .collect();
    if valid.is_empty() {
        return Ok(HashMap::new());
    }
    let acc_id = access_id.trim();
    let acc_sec = access_secret.trim();
    let (mut token, _) = get_access_token(region, acc_id, acc_sec)?;
    let prof_by_id: HashMap<String, &DeviceProfile> = valid
        .iter()
        .map(|(id, p)| (id.to_ascii_lowercase(), *p))
        .collect();
    let mut results: HashMap<String, (Map<String, Value>, bool)> = HashMap::with_capacity(valid.len());
    let mut last_err: Option<String> = None;

    for chunk in valid.chunks(20) {
        let joined = chunk
            .iter()
            .map(|(id, _)| url_encode_segment(id))
            .collect::<Vec<_>>()
            .join(",");
        let path = format!("/v2.0/cloud/thing/batch?device_ids={joined}");
        match tuya_signed_call_mut(region, acc_id, acc_sec, &mut token, "GET", &path, "") {
            Ok(val) => {
                if let Some(arr) = val["result"].as_array() {
                    for item in arr {
                        let id = item["id"]
                            .as_str()
                            .or_else(|| item["device_id"].as_str())
                            .unwrap_or("")
                            .trim();
                        if id.is_empty() {
                            continue;
                        }
                        let key_low = id.to_ascii_lowercase();
                        let Some(&prof) = prof_by_id.get(&key_low) else {
                            continue;
                        };
                        let online = parse_cloud_online_flag(item);
                        let mut dps = item
                            .get("status")
                            .and_then(|v| v.as_array())
                            .map(|arr| cloud_status_list_to_dps(arr, prof))
                            .unwrap_or_default();
                        if online && dps.is_empty() {
                            dps = fetch_device_status_dps(
                                region, acc_id, acc_sec, &mut token, id, item, prof,
                            );
                        }
                        results.insert(key_low, (dps, online));
                    }
                }
            }
            Err(e) => {
                last_err = Some(e);
                // Fallback to per-device status query for this chunk if batch API is not subscribed
                for (id, prof) in chunk {
                    if let Ok(st) = query_cloud_status_only(region, acc_id, acc_sec, id, prof) {
                        results.insert(id.to_ascii_lowercase(), st);
                    }
                }
            }
        }
    }

    if results.is_empty() {
        if let Some(e) = last_err {
            return Err(e);
        }
    }
    Ok(results)
}

/// Official BYOK Cloud remote control: sends commands via `/v1.0/iot-03/devices/{id}/commands`,
/// with scoped fallback to OpenAPI v2.0 `/v2.0/cloud/thing/{id}/shadow/properties/issue` and
/// legacy `/v1.0/devices/{id}/commands` on endpoint/permission errors.
pub fn send_cloud_dps_with_profile(
    region: &str,
    access_id: &str,
    access_secret: &str,
    device_id: &str,
    dps: &Map<String, Value>,
    prof: &DeviceProfile,
) -> Result<String, String> {
    let dev_id = device_id.trim();
    if dev_id.is_empty() {
        return Err("Device ID is empty.".to_string());
    }
    let dev_enc = url_encode_segment(dev_id);
    let commands = dps_to_cloud_commands_with_profile(dps, prof);
    if commands.is_empty() {
        return Err("No valid commands to send over Cloud.".to_string());
    }
    let acc_id = access_id.trim();
    let acc_sec = access_secret.trim();
    let (mut token, _) = get_access_token(region, acc_id, acc_sec)?;
    let body_val = json!({ "commands": commands });
    let body_str = body_val.to_string();

    let first_res = tuya_signed_call_mut(
        region,
        acc_id,
        acc_sec,
        &mut token,
        "POST",
        &format!("/v1.0/iot-03/devices/{dev_enc}/commands"),
        &body_str,
    );
    let send_res = match first_res {
        Ok(v) => Ok(v),
        Err(e) => {
            let low = e.to_ascii_lowercase();
            // Do not blindly retry non-idempotent commands when the device itself is offline or DC is disabled
            if low.contains("offline") || low.contains(" 2001 ") || low.contains("28841107") {
                Err(e)
            } else {
                let v2_res = dps_to_v2_shadow_properties_json(dps, prof)
                    .ok_or_else(|| e.clone())
                    .and_then(|props_json| {
                        let issue_body = json!({ "properties": props_json }).to_string();
                        tuya_signed_call_mut(
                            region,
                            acc_id,
                            acc_sec,
                            &mut token,
                            "POST",
                            &format!("/v2.0/cloud/thing/{dev_enc}/shadow/properties/issue"),
                            &issue_body,
                        )
                    });
                match v2_res {
                    Ok(v) => Ok(v),
                    Err(_) => tuya_signed_call_mut(
                        region,
                        acc_id,
                        acc_sec,
                        &mut token,
                        "POST",
                        &format!("/v1.0/devices/{dev_enc}/commands"),
                        &body_str,
                    ),
                }
            }
        }
    };
    let _ = send_res?;

    Ok(format!(
        "OK Cloud OpenAPI (remote): commands sent = {}",
        serde_json::to_string(&body_val["commands"]).unwrap_or_default()
    ))
}

// =========================================================================
// OFFICIAL TUYA OPENAPI v2.0 FIRMWARE OTA CHECK & UPGRADE
// =========================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirmwareInfo {
    pub channel: i64,
    pub type_desc: String,
    pub current_version: String,
    pub target_version: String,
    pub upgrade_status: i64,
    pub can_upgrade: bool,
    pub desc: String,
}

impl FirmwareInfo {
    pub fn has_update(&self) -> bool {
        self.upgrade_status == 1
            || self.can_upgrade
            || (!self.target_version.is_empty()
                && !self.current_version.is_empty()
                && self.target_version != self.current_version)
    }

    pub fn status_text(&self) -> &'static str {
        match self.upgrade_status {
            0 => {
                if self.has_update() {
                    "Update available"
                } else {
                    "Up to date"
                }
            }
            1 => "Update available",
            2 => "Upgrading...",
            3 => "Upgrade complete",
            4 => "Upgrade error",
            7 => "Upgrade timeout",
            _ => "Unknown",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirmwareProgress {
    pub channel: i64,
    pub progress: i64,
    pub status: i64,
    pub current_version: String,
    pub target_version: String,
}

impl FirmwareProgress {
    pub fn status_text(&self) -> &'static str {
        match self.status {
            0 => "Idle / Preparing",
            1 | 2 => "Upgrading",
            3 => "Completed",
            4 => "Failed",
            7 => "Timed out",
            _ => "In progress",
        }
    }
}

pub fn parse_firmware_list(val: &Value) -> Vec<FirmwareInfo> {
    let arr = val["result"]
        .as_array()
        .or_else(|| val["result"]["list"].as_array());
    let Some(items) = arr else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        let channel = item["channel"]
            .as_i64()
            .or_else(|| item["type"].as_i64())
            .unwrap_or(0);
        let type_desc = item["type_desc"]
            .as_str()
            .or_else(|| item["typeDesc"].as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(match channel {
                0 => "Main/Wi-Fi Module",
                1 => "Bluetooth Module",
                9 => "MCU Module",
                _ => "Device Module",
            })
            .to_string();
        let current_version = item["current_version"]
            .as_str()
            .or_else(|| item["currentVersion"].as_str())
            .unwrap_or("")
            .to_string();
        let target_version = item["version"]
            .as_str()
            .or_else(|| item["upgrade_version"].as_str())
            .or_else(|| item["upgradeVersion"].as_str())
            .unwrap_or("")
            .to_string();
        let upgrade_status = item["upgrade_status"]
            .as_i64()
            .or_else(|| item["upgradeStatus"].as_i64())
            .unwrap_or(0);
        let can_upgrade = item["can_upgrade"]
            .as_bool()
            .or_else(|| item["canUpgrade"].as_bool())
            .unwrap_or(false);
        let desc = item["desc"]
            .as_str()
            .or_else(|| item["upgrade_desc"].as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        out.push(FirmwareInfo {
            channel,
            type_desc,
            current_version,
            target_version,
            upgrade_status,
            can_upgrade,
            desc,
        });
    }
    out
}

/// Check current firmware version(s) and OTA update availability via official Tuya OpenAPI v2.0 (`GET /v2.0/cloud/thing/{id}/firmware`).
pub fn check_firmware_updates(
    region: &str,
    access_id: &str,
    access_secret: &str,
    device_id: &str,
) -> Result<Vec<FirmwareInfo>, String> {
    let dev_id = device_id.trim();
    if dev_id.is_empty() {
        return Err("Device ID is empty.".to_string());
    }
    let dev_enc = url_encode_segment(dev_id);
    let acc_id = access_id.trim();
    let acc_sec = access_secret.trim();
    let (mut token, _) = get_access_token(region, acc_id, acc_sec)?;
    let res = tuya_signed_call_mut(
        region,
        acc_id,
        acc_sec,
        &mut token,
        "GET",
        &format!("/v2.0/cloud/thing/{dev_enc}/firmware"),
        "",
    );
    match res {
        Ok(val) => Ok(parse_firmware_list(&val)),
        Err(e) => {
            if e.contains("1106") || e.contains("28841101") || e.contains("permission") {
                Err(format!(
                    "{e} — Note: Tuya restricts OTA firmware API access on some free developer projects or commercial OEM products."
                ))
            } else {
                Err(e)
            }
        }
    }
}

/// Trigger official Tuya Cloud OTA firmware upgrade on a specific channel (`POST /v2.0/cloud/thing/{id}/firmware/{channel}`).
pub fn start_firmware_upgrade(
    region: &str,
    access_id: &str,
    access_secret: &str,
    device_id: &str,
    channel: i64,
) -> Result<(), String> {
    let dev_id = device_id.trim();
    if dev_id.is_empty() {
        return Err("Device ID is empty.".to_string());
    }
    let dev_enc = url_encode_segment(dev_id);
    let acc_id = access_id.trim();
    let acc_sec = access_secret.trim();
    let (mut token, _) = get_access_token(region, acc_id, acc_sec)?;
    let _ = tuya_signed_call_mut(
        region,
        acc_id,
        acc_sec,
        &mut token,
        "POST",
        &format!("/v2.0/cloud/thing/{dev_enc}/firmware/{channel}"),
        "{}",
    )?;
    Ok(())
}

/// Query ongoing OTA firmware upgrade progress (`GET /v2.0/cloud/thing/{id}/firmware/{channel}/progress`).
pub fn get_firmware_progress(
    region: &str,
    access_id: &str,
    access_secret: &str,
    device_id: &str,
    channel: i64,
) -> Result<FirmwareProgress, String> {
    let dev_id = device_id.trim();
    if dev_id.is_empty() {
        return Err("Device ID is empty.".to_string());
    }
    let dev_enc = url_encode_segment(dev_id);
    let acc_id = access_id.trim();
    let acc_sec = access_secret.trim();
    let (mut token, _) = get_access_token(region, acc_id, acc_sec)?;
    let val = tuya_signed_call_mut(
        region,
        acc_id,
        acc_sec,
        &mut token,
        "GET",
        &format!("/v2.0/cloud/thing/{dev_enc}/firmware/{channel}/progress"),
        "",
    )?;
    let r = &val["result"];
    Ok(FirmwareProgress {
        channel,
        progress: r["progress"].as_i64().unwrap_or(0),
        status: r["status"]
            .as_i64()
            .or_else(|| r["upgrade_status"].as_i64())
            .or_else(|| r["upgradeStatus"].as_i64())
            .unwrap_or(0),
        current_version: r["current_version"]
            .as_str()
            .or_else(|| r["currentVersion"].as_str())
            .unwrap_or("")
            .to_string(),
        target_version: r["target_version"]
            .as_str()
            .or_else(|| r["targetVersion"].as_str())
            .or_else(|| r["version"].as_str())
            .unwrap_or("")
            .to_string(),
    })
}

/// Unbind / remove the device from the Tuya Developer account (`DELETE /v1.0/iot-03/devices/{id}`,
/// with fallback to `/v2.0/cloud/thing/{id}` and `/v1.0/devices/{id}`).
pub fn unbind_cloud_device(
    region: &str,
    access_id: &str,
    access_secret: &str,
    device_id: &str,
) -> Result<String, String> {
    let dev_id = device_id.trim();
    if dev_id.is_empty() {
        return Err("Device ID is empty.".to_string());
    }
    let dev_enc = url_encode_segment(dev_id);
    let acc_id = access_id.trim();
    let acc_sec = access_secret.trim();
    let (mut token, _) = get_access_token(region, acc_id, acc_sec)?;

    let paths = [
        format!("/v1.0/iot-03/devices/{dev_enc}"),
        format!("/v2.0/cloud/thing/{dev_enc}"),
        format!("/v1.0/devices/{dev_enc}"),
    ];
    let mut last_err = String::new();
    for path in &paths {
        match tuya_signed_call_mut(region, acc_id, acc_sec, &mut token, "DELETE", path, "") {
            Ok(_) => {
                return Ok(format!(
                    "Bulb {dev_id} successfully unbound from your Tuya Developer account via DELETE {path}!"
                ));
            }
            Err(e) => {
                last_err = format!("{path}: {e}");
            }
        }
    }
    Err(format!(
        "Failed to unbind device from Tuya Developer ({last_err}). Verify that the device belongs to this developer.tuya.com project."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_firmware_json_parsing_snake_and_camel() {
        let sample = json!({
            "success": true,
            "result": [
                {
                    "channel": 0,
                    "type_desc": "Main Module",
                    "current_version": "1.1.0",
                    "version": "1.2.0",
                    "upgrade_status": 1,
                    "can_upgrade": true,
                    "desc": "Stability fix"
                },
                {
                    "type": 9,
                    "typeDesc": "MCU",
                    "currentVersion": "2.0.0",
                    "upgradeVersion": "2.0.0",
                    "upgradeStatus": 0,
                    "canUpgrade": false
                }
            ]
        });
        let list = parse_firmware_list(&sample);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].channel, 0);
        assert_eq!(list[0].current_version, "1.1.0");
        assert_eq!(list[0].target_version, "1.2.0");
        assert!(list[0].has_update());
        assert_eq!(list[1].channel, 9);
        assert_eq!(list[1].type_desc, "MCU");
        assert!(!list[1].has_update());
    }

    #[test]
    fn test_cloud_dp_conversions_and_scene_object() {
        let hex = "00b0013e000a";
        let cjson = hex_hsv_v2_to_cloud_json(hex).unwrap();
        let parsed: Value = serde_json::from_str(&cjson).unwrap();
        assert_eq!(parsed["h"], 176);
        assert_eq!(parsed["s"], 318);
        assert_eq!(parsed["v"], 10);
        assert_eq!(cloud_json_to_hex_hsv_v2(&Value::String(cjson)).unwrap(), hex);

        let scene5 = "05464601000003e803e800000000464601007803e803e80000000046460100f003e803e800000000";
        let sobj = hex_scene_v2_to_cloud_value(scene5, 1, 8).unwrap();
        assert_eq!(sobj["scene_num"], 6);
        assert_eq!(sobj["scene_units"].as_array().unwrap().len(), 3);

        let prof = DeviceProfile::default();
        let mut dps = Map::new();
        dps.insert("20".to_string(), Value::Bool(true));
        dps.insert("21".to_string(), Value::String("scene".to_string()));
        dps.insert("24".to_string(), Value::String(hex.to_string()));
        dps.insert("25".to_string(), Value::String(scene5.to_string()));
        let cmds = dps_to_cloud_commands_with_profile(&dps, &prof);
        assert_eq!(cmds[0]["code"], "switch_led");
        assert_eq!(cmds[1]["code"], "work_mode");
        let col = cmds.iter().find(|c| c["code"] == "colour_data_v2").unwrap();
        assert!(col["value"].is_string());
        let scn = cmds.iter().find(|c| c["code"] == "scene_data_v2").unwrap();
        assert!(scn["value"].is_object());
        assert_eq!(scn["value"]["scene_num"], 6);

        assert_eq!(region_host("us"), "openapi.tuyaus.com");
        assert_eq!(region_host("ue"), "openapi-ueaz.tuyaus.com");
        assert_eq!(region_host("eu"), "openapi.tuyaeu.com");
        assert_eq!(region_host("we"), "openapi-weaz.tuyaeu.com");
        assert_eq!(region_host("in"), "openapi.tuyain.com");
        assert_eq!(region_host("sg"), "openapi-sg.iotbing.com");
        assert_eq!(region_host("cn"), "openapi.tuyacn.com");
    }

    #[test]
    fn test_region_catalog_ordering_and_recommendation() {
        assert_eq!(TUYA_REGIONS.len(), 7);
        assert_eq!(normalize_region_code("East-US"), "ue");
        assert_eq!(normalize_region_code("Europa"), "eu");
        assert_eq!(normalize_region_code("west-eu"), "we");
        assert_eq!(normalize_region_code("unknown"), "us");

        // Dynamic/custom host normalization & resolution
        assert_eq!(normalize_region_or_host("https://openapi.tuyaus.com/"), "us");
        assert_eq!(
            normalize_region_or_host("https://openapi-br.iotbing.com/v1.0"),
            "openapi-br.iotbing.com"
        );
        assert_eq!(region_host("openapi-br.iotbing.com"), "openapi-br.iotbing.com");

        // Trusted allowlist rejects non-Tuya, IPv4 literals, or malformed domains
        assert!(is_trusted_tuya_openapi_host("https://openapi-sg.iotbing.com"));
        assert!(is_trusted_tuya_openapi_host("openapi-jp.iotbing.com"));
        assert!(is_trusted_tuya_sharing_host("https://apigw.iotbing.com"));
        assert!(!is_trusted_tuya_openapi_host("https://openapi.evil.example"));
        assert!(!is_trusted_tuya_openapi_host("https://evil.tuyaus.com"));
        assert!(!is_trusted_tuya_openapi_host("https://openapi.tuyaus.com@evil.com"));
        assert_eq!(sanitize_endpoint_host("127.0.0.1"), None);
        assert_eq!(sanitize_endpoint_host("169.254.169.254"), None);
        assert_eq!(normalize_region_or_host("https://evil.example.com"), "us");
        assert_eq!(region_host("https://evil.example.com"), "openapi.tuyaus.com");
        assert_eq!(
            crate::http::redact_url_path("/v1.0/m/token/secret_refresh_123?foo=bar"),
            "/v1.0/m/token/***"
        );

        // Live HTML docs table parsing (including a future new Data Center & rejecting untrusted row)
        let sample_html = r#"
            <h2>Endpoints</h2>
            <table><tbody>
                <tr><td>Western America Data Center</td><td>https://openapi.tuyaus.com</td></tr>
                <tr><td>Singapore Data Center</td><td>https://openapi-sg.iotbing.com</td></tr>
                <tr><td>Brazil Data Center</td><td>https://openapi-br.iotbing.com</td></tr>
                <tr><td>Untrusted Row</td><td>https://openapi.attacker.example</td></tr>
            </tbody></table>
        "#;
        let parsed = parse_tuya_docs_endpoints(sample_html);
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].code, "us");
        assert_eq!(parsed[0].host, "openapi.tuyaus.com");
        assert_eq!(parsed[1].code, "sg");
        assert_eq!(parsed[2].code, "openapi-br.iotbing.com");
        assert_eq!(parsed[2].label, "Brazil");
        assert_eq!(parsed[2].host, "openapi-br.iotbing.com");

        let mut probes = vec![
            RegionProbeResult {
                code: "cn".to_string(),
                label: "China".to_string(),
                host: "openapi.tuyacn.com".to_string(),
                from_docs: true,
                enabled: false,
                device_count: None,
                elapsed_ms: 400,
                error_code: Some(28841107),
                detail: "disabled".to_string(),
            },
            RegionProbeResult {
                code: "eu".to_string(),
                label: "Central Europe".to_string(),
                host: "openapi.tuyaeu.com".to_string(),
                from_docs: true,
                enabled: true,
                device_count: Some(0),
                elapsed_ms: 150,
                error_code: None,
                detail: "ACTIVE".to_string(),
            },
            RegionProbeResult {
                code: "us".to_string(),
                label: "Western America".to_string(),
                host: "openapi.tuyaus.com".to_string(),
                from_docs: true,
                enabled: true,
                device_count: Some(2),
                elapsed_ms: 220,
                error_code: None,
                detail: "ACTIVE".to_string(),
            },
            RegionProbeResult {
                code: "ue".to_string(),
                label: "Eastern America".to_string(),
                host: "openapi-ueaz.tuyaus.com".to_string(),
                from_docs: true,
                enabled: false,
                device_count: None,
                elapsed_ms: 190,
                error_code: Some(28841107),
                detail: "disabled".to_string(),
            },
        ];
        order_detected_regions(&mut probes);
        // Active with devices wins over active with 0 devices; disabled keep canonical TUYA_REGIONS order.
        assert_eq!(probes[0].code, "us");
        assert_eq!(probes[1].code, "eu");
        assert_eq!(probes[2].code, "ue");
        assert_eq!(probes[3].code, "cn");
        assert_eq!(recommended_region(&probes).as_deref(), Some("us"));
        assert!(probes[0].dropdown_label().starts_with("[OK] us - Western America (2 dev)"));
        assert!(probes[3].dropdown_label().contains("(disabled)"));
    }

    #[test]
    fn test_token_cache_hit_isolation_and_invalidation() {
        clear_token_cache();
        store_cached_token("us", "id_a", "secret_a", "tok_us_a", "uid_a", 7200);
        let hit = lookup_cached_token("us", "id_a", "secret_a").unwrap();
        assert_eq!((hit.0.as_str(), hit.1.as_str()), ("tok_us_a", "uid_a"));
        // Same region expressed via full host hits the exact same cache key
        let hit_host = lookup_cached_token("openapi.tuyaus.com", "id_a", "secret_a").unwrap();
        assert_eq!((hit_host.0.as_str(), hit_host.1.as_str()), ("tok_us_a", "uid_a"));
        // Isolated by region, access_id, and secret hash
        assert!(lookup_cached_token("eu", "id_a", "secret_a").is_none());
        assert!(lookup_cached_token("us", "id_b", "secret_a").is_none());
        assert!(lookup_cached_token("us", "id_a", "secret_wrong").is_none());

        // Targeted invalidation only clears that credential tuple
        store_cached_token("eu", "id_a", "secret_a", "tok_eu_a", "uid_eu", 7200);
        invalidate_cached_token("us", "id_a", "secret_a");
        assert!(lookup_cached_token("us", "id_a", "secret_a").is_none());
        let hit_eu = lookup_cached_token("eu", "id_a", "secret_a").unwrap();
        assert_eq!((hit_eu.0.as_str(), hit_eu.1.as_str()), ("tok_eu_a", "uid_eu"));

        clear_token_cache();
        assert!(lookup_cached_token("eu", "id_a", "secret_a").is_none());
    }

    #[test]
    fn test_v2_shadow_properties_parse_and_issue_json() {
        let prof = DeviceProfile::default();
        let props = vec![
            json!({ "code": "switch_led", "dp_id": 20, "value": true }),
            json!({ "code": "work_mode", "dp_id": 21, "value": "colour" }),
            json!({ "code": "bright_value_v2", "dp_id": 22, "value": 850 }),
            json!({ "code": "colour_data_v2", "dp_id": 24, "value": "{\"h\":120,\"s\":1000,\"v\":500}" }),
            json!({ "code": "custom_vendor_flag", "dp_id": 101, "value": 42 }),
        ];
        let dps = parse_v2_shadow_properties_to_dps(&props, &prof);
        assert_eq!(dps.get("20"), Some(&Value::Bool(true)));
        assert_eq!(dps.get("21"), Some(&Value::String("colour".to_string())));
        assert_eq!(dps.get("22"), Some(&json!(850)));
        assert_eq!(dps.get("24"), Some(&Value::String("007803e801f4".to_string())));
        assert_eq!(dps.get("101"), Some(&json!(42)));
        assert!(!dps.contains_key("custom_vendor_flag"));

        let mut issue_dps = Map::new();
        issue_dps.insert("20".to_string(), Value::Bool(true));
        issue_dps.insert("22".to_string(), json!(600));
        let issue_str = dps_to_v2_shadow_properties_json(&issue_dps, &prof).unwrap();
        let parsed: Value = serde_json::from_str(&issue_str).unwrap();
        assert_eq!(parsed["switch_led"], Value::Bool(true));
        assert_eq!(parsed["bright_value_v2"], json!(600));

        assert_eq!(
            canonicalize_tuya_path_and_query(
                "/v2.0/cloud/thing/dev1/logs?type=1,2&start_time=100&end_time=200&query_type=1&size=50"
            ),
            "/v2.0/cloud/thing/dev1/logs?end_time=200&query_type=1&size=50&start_time=100&type=1,2"
        );
        assert_eq!(
            canonicalize_tuya_path_and_query("/v2.0/cloud/thing/device?page_size=20&last_id=abc"),
            "/v2.0/cloud/thing/device?last_id=abc&page_size=20"
        );
    }
}
