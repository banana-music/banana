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

/// The proxy an add-on is told about, as `HTTPS_PROXY` and `NO_PROXY`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddonProxy {
    pub https_proxy: String,
    pub no_proxy: String,
}

/// The same proxy as [`system_proxy`], for an add-on. None when there is none, when it is on this PC (an add-on's
/// sandbox can't reach this PC), when its address holds a name or password (an add-on gets no sign-in of the user's),
/// and when the bypass list sends everything direct.
pub fn addon_proxy() -> Option<AddonProxy> {
    let this_pc = std::env::var("COMPUTERNAME").ok();
    match env_addon_proxy(|name| std::env::var(name).ok(), this_pc.as_deref()) {
        Some(found) => found,
        None => windows_addon_proxy(this_pc.as_deref()),
    }
}

/// The names ureq reads a proxy from, in its order, so this is the one Banana uses itself. Windows ignores the case.
const PROXY_NAMES: [&str; 6] = [
    "ALL_PROXY",
    "all_proxy",
    "HTTPS_PROXY",
    "https_proxy",
    "HTTP_PROXY",
    "http_proxy",
];

/// From Banana's own environment: None when it names no proxy that reads, else what the add-on gets of the first one.
fn env_addon_proxy(
    get: impl Fn(&str) -> Option<String>,
    this_pc: Option<&str>,
) -> Option<Option<AddonProxy>> {
    let proxy = PROXY_NAMES
        .iter()
        .find_map(|name| get(name).and_then(|value| Proxy::new(&value).ok()))?;
    let bypass = ["NO_PROXY", "no_proxy"]
        .iter()
        .find_map(|name| get(name))
        .unwrap_or_default();
    Some(for_addon(&proxy, bypass.split(','), this_pc))
}

#[cfg(windows)]
fn windows_addon_proxy(this_pc: Option<&str>) -> Option<AddonProxy> {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};

    let settings = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(WINDOWS_SETTINGS)
        .ok()?;
    if settings.get_value::<u32, _>("ProxyEnable").ok()? != 1 {
        return None;
    }
    let server: String = settings.get_value("ProxyServer").ok()?;
    let bypass: String = settings.get_value("ProxyOverride").unwrap_or_default();
    for_addon(&from_windows(&server, &bypass)?, bypass.split(';'), this_pc)
}

#[cfg(not(windows))]
fn windows_addon_proxy(_this_pc: Option<&str>) -> Option<AddonProxy> {
    None
}

/// `proxy` written for an add-on. The bypass list keeps the entries both of the add-ons' HTTP libraries read the same
/// way: names, addresses and `*.name` (as `.name`). `<local>` and entries such as `192.168.*` are left out; add-ons only
/// reach their service on the internet, so these never apply to them.
fn for_addon<'a>(
    proxy: &Proxy,
    bypass: impl Iterator<Item = &'a str>,
    this_pc: Option<&str>,
) -> Option<AddonProxy> {
    if proxy.username().is_some() || proxy.password().is_some() || on_this_pc(proxy.host(), this_pc)
    {
        return None;
    }
    let scheme = match proxy.protocol() {
        ProxyProtocol::Http => "http",
        ProxyProtocol::Https => "https",
        _ => return None,
    };
    let host = proxy.host();
    let host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    let mut direct = Vec::new();
    for entry in bypass.map(str::trim).filter(|one| !one.is_empty()) {
        if entry == "*" {
            return None;
        }
        if let Some(rest) = entry.strip_prefix("*.") {
            direct.push(format!(".{rest}"));
        } else if !entry.contains(['*', '<', '>']) {
            direct.push(entry.to_owned());
        }
    }
    Some(AddonProxy {
        https_proxy: format!("{scheme}://{host}:{}", proxy.port()),
        no_proxy: direct.join(","),
    })
}

/// Whether `host` names this PC: a loopback or unspecified address, `localhost`, or the PC's own name.
fn on_this_pc(host: &str, this_pc: Option<&str>) -> bool {
    let host = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.');
    if let Ok(address) = host.parse::<std::net::IpAddr>() {
        let mapped = match address {
            std::net::IpAddr::V6(v6) => v6.to_ipv4_mapped().map(std::net::IpAddr::V4),
            v4 => Some(v4),
        };
        return [Some(address), mapped]
            .into_iter()
            .flatten()
            .any(|one| one.is_loopback() || one.is_unspecified());
    }
    let host = host.to_ascii_lowercase();
    if host == "localhost" || host.ends_with(".localhost") {
        return true;
    }
    this_pc.is_some_and(|name| {
        let name = name.to_ascii_lowercase();
        host == name
            || host
                .strip_prefix(&name)
                .is_some_and(|rest| rest.starts_with('.'))
    })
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

    fn for_pc(server: &str, bypass: &str) -> Option<AddonProxy> {
        for_addon(
            &from_windows(server, bypass)?,
            bypass.split(';'),
            Some("NATE-PC"),
        )
    }

    #[test]
    fn an_add_on_gets_a_proxy_elsewhere_and_what_it_can_read_of_the_bypass_list() {
        assert_eq!(
            for_pc("proxy.corp:8080", "<local>; *.corp ;10.0.0.5;192.168.*"),
            Some(AddonProxy {
                https_proxy: "http://proxy.corp:8080".into(),
                no_proxy: ".corp,10.0.0.5".into(),
            })
        );
        assert_eq!(
            for_pc("http=10.0.0.1:1;https=https://10.0.0.2:3128", "").map(|p| p.https_proxy),
            Some("https://10.0.0.2:3128".into())
        );
        assert_eq!(
            for_pc("proxy.corp:8080", "*"),
            None,
            "everything goes direct"
        );
    }

    #[test]
    fn an_add_on_gets_no_proxy_on_this_pc_or_with_a_sign_in() {
        for server in [
            "127.0.0.1:8080",
            "127.8.9.1:8080",
            "localhost:8080",
            "[::1]:8080",
            "0.0.0.0:8080",
            "nate-pc:8080",
            "NATE-PC.home:8080",
        ] {
            assert_eq!(for_pc(server, ""), None, "{server}");
        }
        assert!(for_pc("nate-pc2:8080", "").is_some());
        let signed = Proxy::new("http://user:secret@proxy.corp:8080").unwrap();
        assert_eq!(for_addon(&signed, "".split(','), None), None);
        let named = Proxy::new("http://user@proxy.corp:8080").unwrap();
        assert_eq!(for_addon(&named, "".split(','), None), None);
    }

    #[test]
    fn a_proxy_banana_inherited_reaches_an_add_on_only_when_it_can_and_without_a_sign_in() {
        let from = |pairs: &[(&str, &str)]| {
            let pairs: Vec<(String, String)> = pairs
                .iter()
                .map(|(k, v)| ((*k).into(), (*v).into()))
                .collect();
            env_addon_proxy(
                move |name| {
                    pairs
                        .iter()
                        .find(|(k, _)| k == name)
                        .map(|(_, v)| v.clone())
                },
                Some("NATE-PC"),
            )
        };
        assert_eq!(
            from(&[]),
            None,
            "nothing set: Windows' own setting is asked"
        );
        for (name, value) in [
            ("ALL_PROXY", "http://127.0.0.1:7890"),
            ("all_proxy", "http://localhost:7890"),
            ("HTTPS_PROXY", "http://[::1]:8888"),
            ("https_proxy", "http://nate-pc:3128"),
            ("HTTP_PROXY", "http://user:secret@proxy.corp:8080"),
            ("http_proxy", "http://user@proxy.corp:8080"),
        ] {
            assert_eq!(from(&[(name, value)]), Some(None), "{name}={value}");
        }
        // The first one ureq reads wins, as for Banana's own requests.
        assert_eq!(
            from(&[
                ("HTTPS_PROXY", "http://proxy.corp:8080"),
                ("ALL_PROXY", "http://127.0.0.1:1")
            ]),
            Some(None)
        );
        assert_eq!(
            from(&[
                ("HTTPS_PROXY", "http://proxy.corp:8080"),
                ("NO_PROXY", "*.corp, intranet")
            ]),
            Some(Some(AddonProxy {
                https_proxy: "http://proxy.corp:8080".into(),
                no_proxy: ".corp,intranet".into(),
            }))
        );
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
