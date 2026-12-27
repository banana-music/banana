//! Address order for calls Banana makes itself.

use std::net::SocketAddr;

use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use ureq::{Agent, Error};

/// ureq's own connector, with IPv4 tried before IPv6.
///
/// ureq tries addresses one after another and gives the first about two thirds of the call when a
/// name has two. Windows lists IPv6 first. Where IPv6 is set up but does not work, that wait is
/// spent before the working address. IPv6 is still tried, so a network with only IPv6 is unchanged.
/// The proxy in `config` stays the one the caller set.
pub fn http_agent(config: ureq::config::Config) -> Agent {
    Agent::with_parts(config, DefaultConnector::default(), Ipv4First::default())
}

#[derive(Debug, Default)]
struct Ipv4First {
    inner: DefaultResolver,
}

impl Resolver for Ipv4First {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, Error> {
        let mut addrs = self.inner.resolve(uri, config, timeout)?;
        ipv4_first(&mut addrs);
        Ok(addrs)
    }
}

fn ipv4_first(addrs: &mut [SocketAddr]) {
    // `false` sorts before `true`, and the sort keeps the order inside each family.
    addrs.sort_by_key(|addr| addr.is_ipv6());
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

    use super::ipv4_first;

    #[test]
    fn ipv4_addresses_come_first_and_keep_their_order() {
        let mut addrs = [
            SocketAddr::from((Ipv6Addr::LOCALHOST, 9)),
            SocketAddr::from((Ipv4Addr::new(1, 2, 3, 4), 9)),
            SocketAddr::from((Ipv6Addr::new(0x2001, 0, 0, 0, 0, 0, 0, 1), 9)),
            SocketAddr::from((Ipv4Addr::new(5, 6, 7, 8), 9)),
        ];
        ipv4_first(&mut addrs);
        assert_eq!(
            addrs.map(|addr| addr.to_string()),
            ["1.2.3.4:9", "5.6.7.8:9", "[::1]:9", "[2001::1]:9"]
        );
    }

    #[test]
    fn an_ipv6_only_list_keeps_its_order() {
        let mut addrs = [
            SocketAddr::from((Ipv6Addr::LOCALHOST, 1)),
            SocketAddr::from((Ipv6Addr::new(0x2001, 0, 0, 0, 0, 0, 0, 2), 1)),
        ];
        let before = addrs;
        ipv4_first(&mut addrs);
        assert_eq!(addrs, before);
    }
}
