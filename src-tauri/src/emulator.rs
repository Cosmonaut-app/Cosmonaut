//! Cosmos DB emulator detection.
//!
//! The emulator serves its gateway over a self-signed certificate, so both the
//! SDK client (see [`crate::cosmos`]) and the direct REST calls (see
//! [`crate::rest_api`]) need to know when relaxing certificate validation is
//! acceptable. The rules here mirror `azure_data_cosmos_driver`'s own
//! `is_emulator_host` so the two layers never disagree about a given endpoint.

/// Environment variable naming a non-standard emulator host, matching the SDK.
const AZURE_COSMOS_EMULATOR_HOST: &str = "AZURE_COSMOS_EMULATOR_HOST";

/// Hosts that always identify a local emulator.
const EMULATOR_LOCALHOST_HOSTS: &[&str] = &["localhost", "127.0.0.1", "::1", "0:0:0:0:0:0:0:1"];

/// Returns `true` when `endpoint` points at a Cosmos DB emulator.
///
/// Unparseable endpoints are treated as non-emulator: the caller will fail on
/// them anyway, and defaulting to the strict path keeps certificate validation on.
pub fn is_emulator_endpoint(endpoint: &str) -> bool {
    let Ok(url) = url_host(endpoint) else {
        return false;
    };

    if let Ok(custom) = std::env::var(AZURE_COSMOS_EMULATOR_HOST) {
        if !custom.is_empty() && url.eq_ignore_ascii_case(custom.trim_matches(['[', ']'])) {
            return true;
        }
    }

    EMULATOR_LOCALHOST_HOSTS
        .iter()
        .any(|h| url.eq_ignore_ascii_case(h))
}

/// Extracts the bare host from an endpoint URL, without brackets around IPv6.
fn url_host(endpoint: &str) -> Result<String, ()> {
    let rest = endpoint
        .split_once("://")
        .map(|(_, rest)| rest)
        .ok_or(())?
        .trim_start_matches('/');
    // Strip path, then userinfo, then port (skipping the colons inside `[::1]`).
    let authority = rest.split(['/', '?', '#']).next().ok_or(())?;
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);

    let host = if let Some(end) = host_port.find(']') {
        &host_port[..=end]
    } else {
        host_port.split(':').next().ok_or(())?
    };

    if host.is_empty() {
        return Err(());
    }
    Ok(host.trim_matches(['[', ']']).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_default_emulator_endpoint() {
        assert!(is_emulator_endpoint("https://localhost:8081/"));
        assert!(is_emulator_endpoint("https://127.0.0.1:8081/"));
        assert!(is_emulator_endpoint("http://localhost:8081"));
        assert!(is_emulator_endpoint("https://[::1]:8081/"));
        assert!(is_emulator_endpoint("https://LOCALHOST:8081/"));
    }

    #[test]
    fn rejects_production_endpoints() {
        assert!(!is_emulator_endpoint(
            "https://acct.documents.azure.com:443/"
        ));
        assert!(!is_emulator_endpoint("https://localhost.evil.com:443/"));
        assert!(!is_emulator_endpoint("https://notlocalhost/"));
    }

    #[test]
    fn rejects_malformed_endpoints() {
        assert!(!is_emulator_endpoint(""));
        assert!(!is_emulator_endpoint("localhost:8081"));
        assert!(!is_emulator_endpoint("https://"));
    }

    #[test]
    fn ignores_userinfo_when_reading_host() {
        assert!(!is_emulator_endpoint("https://localhost@evil.com/"));
    }

    #[test]
    fn detects_expanded_ipv6_loopback() {
        assert!(is_emulator_endpoint("https://[0:0:0:0:0:0:0:1]:8081/"));
    }

    #[test]
    fn ignores_query_and_path_when_reading_host() {
        assert!(is_emulator_endpoint("https://localhost:8081/dbs/mydb"));
        assert!(is_emulator_endpoint("https://localhost:8081/?foo=bar"));
        assert!(is_emulator_endpoint("https://localhost:8081#frag"));
    }

    /// The custom-host branch mutates process-wide state, so this is the only
    /// test that touches `AZURE_COSMOS_EMULATOR_HOST`. The host below is unique
    /// to this test, so a concurrently running test can never match it.
    #[test]
    fn honours_custom_emulator_host_env_var() {
        const CUSTOM: &str = "cosmonaut-test-emulator.invalid";
        let original = std::env::var(AZURE_COSMOS_EMULATOR_HOST).ok();

        std::env::set_var(AZURE_COSMOS_EMULATOR_HOST, CUSTOM);
        let matched = is_emulator_endpoint(&format!("https://{}:8081/", CUSTOM));
        let matched_case_insensitively =
            is_emulator_endpoint(&format!("https://{}:8081/", CUSTOM.to_uppercase()));
        // A custom host widens the allow-list; it must not narrow it.
        let localhost_still_matches = is_emulator_endpoint("https://localhost:8081/");
        // An empty value must not turn every unparsed host into an emulator.
        std::env::set_var(AZURE_COSMOS_EMULATOR_HOST, "");
        let empty_matches_nothing = is_emulator_endpoint("https://acct.documents.azure.com:443/");

        match original {
            Some(value) => std::env::set_var(AZURE_COSMOS_EMULATOR_HOST, value),
            None => std::env::remove_var(AZURE_COSMOS_EMULATOR_HOST),
        }

        assert!(matched, "custom emulator host should be recognised");
        assert!(
            matched_case_insensitively,
            "custom host matching should ignore case"
        );
        assert!(
            localhost_still_matches,
            "localhost should still be an emulator host"
        );
        assert!(
            !empty_matches_nothing,
            "an empty custom host should match nothing"
        );
    }
}
