use rookie_cookies::enums::{Cookie, CookieContext, DetailedCookie};
use serde::Serialize;
use url::Url;

/// Playwright & agent-browser compatible StorageState document.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageState {
    pub cookies: Vec<StorageCookie>,
    pub origins: Vec<serde_json::Value>,
}

/// Standard Playwright / CDP cookie shape (deliberately omits `session` so the
/// same JSON is accepted by both `agent-browser` and `playwright-cli`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageCookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    /// Unix timestamp in seconds; `-1.0` marks a session cookie.
    pub expires: f64,
    pub http_only: bool,
    pub secure: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub same_site: Option<&'static str>,
}

/// Extracts a clean lowercase hostname from either a bare domain or a full URL.
pub fn normalize_target(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let host = if trimmed.contains("://") {
        Url::parse(trimmed)
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned))?
    } else {
        trimmed
            .split('/')
            .next()
            .unwrap_or("")
            .split(':')
            .next()
            .unwrap_or("")
            .to_owned()
    };

    let cleaned = host.trim_matches('.').to_ascii_lowercase();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// Normalizes a list of domain/URL arguments into deduplicated hostnames.
pub fn normalize_targets(domains: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in domains {
        if let Some(host) = normalize_target(raw) {
            if !out.contains(&host) {
                out.push(host);
            }
        }
    }
    out
}

/// Returns true when a cookie belongs to the default, unpartitioned browser jar
/// (not CHIPS-partitioned, not a non-default Firefox container, not private browsing).
pub fn is_unisolated(ctx: &CookieContext) -> bool {
    ctx.top_frame_site_key.as_deref().unwrap_or("").is_empty()
        && ctx.partition_key.as_deref().unwrap_or("").is_empty()
        && ctx.user_context_id.unwrap_or(0) == 0
        && ctx.private_browsing_id.unwrap_or(0) == 0
}

/// Matches a cookie's stored domain against target hosts using dot-boundary rules:
/// - exact host match (`github.com` vs `github.com` or `.github.com`)
/// - subdomain of a target (`api.github.com` when targeting `github.com`)
/// - parent domain cookie (must start with `.`) covering a subdomain target
///   (`.github.com` when targeting `app.github.com`)
pub fn domain_matches(raw_domain: &str, targets: &[String]) -> bool {
    let trimmed = raw_domain.trim();
    let is_domain_cookie = trimmed.starts_with('.');
    let host = trimmed.trim_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }

    targets.iter().any(|t| {
        host == *t
            || host.ends_with(&format!(".{t}"))
            || (is_domain_cookie && t.ends_with(&format!(".{host}")))
    })
}

/// Converts a `rookie-cookies` 8-field `Cookie` into a StorageState cookie.
///
/// Key compatibility rules:
/// - Preserves `domain` verbatim (keeps host-only vs leading-dot semantics so `__Host-*` survives).
/// - Maps `expires: None` to `-1.0` (never `0.0` or omitted, which `agent-browser` treats as expired).
/// - Maps raw `same_site` integer (`2 => Strict`, `1 => Lax`, `0 && secure => None`, else omitted).
pub fn to_storage_cookie(cookie: Cookie) -> Option<StorageCookie> {
    if cookie.name.is_empty() || cookie.domain.trim().is_empty() {
        return None;
    }

    let same_site = match cookie.same_site {
        2 => Some("Strict"),
        1 => Some("Lax"),
        0 if cookie.secure => Some("None"),
        _ => None,
    };

    let path = if cookie.path.is_empty() {
        "/".to_owned()
    } else {
        cookie.path
    };

    Some(StorageCookie {
        name: cookie.name,
        value: cookie.value,
        domain: cookie.domain,
        path,
        expires: cookie.expires.map(|ts| ts as f64).unwrap_or(-1.0),
        http_only: cookie.http_only,
        secure: cookie.secure,
        same_site,
    })
}

/// Filters detailed cookies and builds a ready-to-serialize `StorageState`.
pub fn build_storage_state(
    detailed: Vec<DetailedCookie>,
    targets: &[String],
    include_isolated: bool,
) -> StorageState {
    let cookies = detailed
        .into_iter()
        .filter(|dc| include_isolated || is_unisolated(&dc.context))
        .map(DetailedCookie::into_cookie)
        .filter(|c| domain_matches(&c.domain, targets))
        .filter_map(to_storage_cookie)
        .collect();

    StorageState {
        cookies,
        origins: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_cookie(domain: &str, name: &str) -> Cookie {
        Cookie {
            domain: domain.to_owned(),
            path: "/".to_owned(),
            secure: true,
            expires: Some(1_900_000_000),
            name: name.to_owned(),
            value: "secret".to_owned(),
            http_only: true,
            same_site: 1,
        }
    }

    #[test]
    fn normalize_target_handles_domains_and_urls() {
        assert_eq!(
            normalize_target("https://App.GitHub.com:443/settings"),
            Some("app.github.com".to_owned())
        );
        assert_eq!(
            normalize_target(".Example.COM."),
            Some("example.com".to_owned())
        );
        assert_eq!(normalize_target("   "), None);
    }

    #[test]
    fn domain_matching_enforces_dot_boundaries_and_host_only() {
        let root = vec!["github.com".to_owned()];
        assert!(domain_matches(".github.com", &root));
        assert!(domain_matches("github.com", &root));
        assert!(domain_matches("api.github.com", &root));
        assert!(domain_matches(".api.github.com", &root));
        assert!(!domain_matches(".notgithub.com", &root));
        assert!(!domain_matches(".github.com.evil.org", &root));

        let sub = vec!["app.github.com".to_owned()];
        assert!(domain_matches(".github.com", &sub));
        assert!(domain_matches("app.github.com", &sub));
        assert!(domain_matches("sub.app.github.com", &sub));
        // Root host-only cookie must not leak onto a subdomain target.
        assert!(!domain_matches("github.com", &sub));
        assert!(!domain_matches("other.github.com", &sub));
    }

    #[test]
    fn cookie_conversion_maps_session_expires_samesite_and_preserves_host_prefix() {
        let mut session_cookie = sample_cookie("github.com", "__Host-token");
        session_cookie.expires = None;
        session_cookie.same_site = 2;

        let converted = to_storage_cookie(session_cookie).expect("valid cookie");
        assert_eq!(converted.domain, "github.com");
        assert_eq!(converted.expires, -1.0);
        assert_eq!(converted.same_site, Some("Strict"));

        let mut insecure_none = sample_cookie(".example.com", "weak");
        insecure_none.secure = false;
        insecure_none.same_site = 0;
        let converted_weak = to_storage_cookie(insecure_none).expect("valid cookie");
        assert_eq!(converted_weak.same_site, None);

        let mut secure_none = sample_cookie(".example.com", "cross");
        secure_none.secure = true;
        secure_none.same_site = 0;
        let converted_cross = to_storage_cookie(secure_none).expect("valid cookie");
        assert_eq!(converted_cross.same_site, Some("None"));

        let mut unspecified = sample_cookie(".example.com", "unspec");
        unspecified.same_site = -1;
        let converted_unspec = to_storage_cookie(unspecified).expect("valid cookie");
        assert_eq!(converted_unspec.same_site, None);
    }

    #[test]
    fn isolation_filter_drops_chips_and_firefox_containers() {
        let default_ctx = CookieContext::default();
        assert!(is_unisolated(&default_ctx));

        let mut chips = CookieContext::default();
        chips.top_frame_site_key = Some("https://embed.example".to_owned());
        assert!(!is_unisolated(&chips));

        let mut ff_partition = CookieContext::default();
        ff_partition.partition_key = Some("(https,embed.example)".to_owned());
        assert!(!is_unisolated(&ff_partition));

        let mut ff_container = CookieContext::default();
        ff_container.user_context_id = Some(2);
        assert!(!is_unisolated(&ff_container));

        let mut ff_private = CookieContext::default();
        ff_private.private_browsing_id = Some(1);
        assert!(!is_unisolated(&ff_private));
    }

    #[test]
    fn serialized_state_matches_shared_playwright_and_agent_browser_schema() {
        let detailed: Vec<DetailedCookie> = serde_json::from_value(json!([
            {
                "cookie": {
                    "domain": ".github.com",
                    "path": "",
                    "secure": true,
                    "expires": null,
                    "name": "_gh_sess",
                    "value": "tok1",
                    "http_only": true,
                    "same_site": -1
                },
                "context": {}
            },
            {
                "cookie": {
                    "domain": ".github.com",
                    "path": "/",
                    "secure": true,
                    "expires": 1900000000,
                    "name": "partitioned",
                    "value": "tok2",
                    "http_only": true,
                    "same_site": 0
                },
                "context": {
                    "top_frame_site_key": "https://other.site"
                }
            }
        ]))
        .expect("deserialize DetailedCookie fixture");

        let state = build_storage_state(detailed, &["github.com".to_owned()], false);
        let value = serde_json::to_value(&state).expect("serialize StorageState");

        assert_eq!(value["origins"], json!([]));
        assert_eq!(value["cookies"].as_array().unwrap().len(), 1);

        let c = &value["cookies"][0];
        assert_eq!(c["name"], "_gh_sess");
        assert_eq!(c["path"], "/");
        assert_eq!(c["expires"], -1.0);
        assert_eq!(c["httpOnly"], true);
        assert_eq!(c["secure"], true);
        assert!(c.get("session").is_none());
        assert!(c.get("sameSite").is_none());
    }
}
