//! The proxy Banana's own requests go through.
//!
//! ureq has a `win-system-proxy` feature for this. It is not used: it reads `https=host:port` or `http://host:port`
//! as the name of a computer, and then no request gets through.

use ureq::{Proxy, ProxyProtocol};

/// Where Windows keeps the proxy of Settings, Network & internet, Proxy, under the current user.
#[cfg(windows)]
const WINDOWS_SETTINGS: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";

/// The proxy for Banana's own requests: the one named by `HTTPS_PROXY` and its relatives, and else the one set in
/// Windows, which a browser uses too. A setup script and automatic detection are not followed. Read again on every
/// call.
pub fn system_proxy() -> Option<Proxy> {
    Proxy::try_from_env().or_else(windows_proxy)
}

#[cfg(windows)]
fn windows_proxy() -> Option<Proxy> {
    settings_proxy(WINDOWS_SETTINGS)
}

#[cfg(not(windows))]
fn windows_proxy() -> Option<Proxy> {
    None
}

#[cfg(windows)]
fn settings_proxy(key: &str) -> Option<Proxy> {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};

    let settings = RegKey::predef(HKEY_CURRENT_USER).open_subkey(key).ok()?;
    if settings.get_value::<u32, _>("ProxyEnable").ok()? != 1 {
        return None;
    }
    let server: String = settings.get_value("ProxyServer").ok()?;
    let bypass: String = settings.get_value("ProxyOverride").unwrap_or_default();
    from_windows(&server, &bypass)
}

/// Windows writes one `host:port` for everything, or one for each protocol, as in `http=a:1;https=b:2`. Every
/// request of Banana's is HTTPS, so there only the `https` one counts. `bypass` is the list of hosts to reach
/// directly. None for a value that does not read, and for SOCKS, which Banana is not built with.
#[cfg(any(windows, test))]
fn from_windows(server: &str, bypass: &str) -> Option<Proxy> {
    let server = server.trim();
    let address = if server.contains('=') {
        server.split(';').find_map(|entry| {
            let (protocol, address) = entry.split_once('=')?;
            protocol
                .trim()
                .eq_ignore_ascii_case("https")
                .then_some(address.trim())
        })?
    } else {
        server
    };
    let (protocol, address) = match address.split_once("://") {
        None => (ProxyProtocol::Http, address),
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("http") => (ProxyProtocol::Http, rest),
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("https") => {
            (ProxyProtocol::Https, rest)
        }
        Some(_) => return None,
    };
    let address = address.trim_end_matches('/');
    let (host, port) = match address.rsplit_once(':') {
        // An address in brackets without a port ends in `]`.
        Some((host, port)) if !address.ends_with(']') => (host, Some(port.parse::<u16>().ok()?)),
        _ => (address, None),
    };
    if host.is_empty()
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-_[]:".contains(&b))
    {
        return None;
    }
    let mut proxy = Proxy::builder(protocol).host(host);
    if let Some(port) = port {
        proxy = proxy.port(port);
    }
    for entry in bypass
        .split(';')
        .map(str::trim)
        .filter(|one| !one.is_empty())
    {
        proxy = proxy.no_proxy(entry);
    }
    proxy.build().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(server: &str) -> Option<(String, u16)> {
        from_windows(server, "").map(|proxy| (proxy.host().to_owned(), proxy.port()))
    }

    #[test]
    fn every_way_windows_writes_a_proxy_is_read() {
        let local = |port| Some(("127.0.0.1".to_owned(), port));
        for server in [
            "127.0.0.1:8080",
            " http://127.0.0.1:8080/ ",
            "http=10.0.0.1:1;https=127.0.0.1:8080",
            "HTTPS=http://127.0.0.1:8080",
        ] {
            assert_eq!(read(server), local(8080), "{server}");
        }
        assert_eq!(read("proxy.example"), Some(("proxy.example".into(), 80)));
    }

    #[test]
    fn what_cannot_be_used_is_no_proxy() {
        for server in [
            "",
            "http=127.0.0.1:8080",
            "socks=127.0.0.1:1080",
            "socks5://127.0.0.1:1080",
            "127.0.0.1:port",
            "a b:80",
        ] {
            assert_eq!(read(server), None, "{server}");
        }
    }

    #[test]
    fn hosts_on_the_bypass_list_are_reached_directly() {
        let proxy = from_windows("127.0.0.1:8080", "<local>; *.test ;192.168.*").unwrap();
        let direct = |url: &str| proxy.is_no_proxy(&url.parse().unwrap());
        assert!(direct("https://a.test/x"));
        assert!(direct("https://192.168.1.2/x"));
        assert!(!direct("https://github.com/x"));
    }
}
