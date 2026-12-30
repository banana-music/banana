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

    /// `localhost` is an IPv6 and an IPv4 address on a Mac, and macOS names the IPv6 one first.
    #[cfg(target_os = "macos")]
    mod on_a_mac {
        use std::io::{BufRead, BufReader, Write};
        use std::net::{TcpListener, ToSocketAddrs};
        use std::sync::mpsc::{Receiver, Sender, channel};
        use std::time::Duration;

        use ureq::{Agent, Proxy};

        /// Answers everything it is asked, also a proxy's CONNECT, and tells which address was called.
        fn answer(listener: TcpListener, called: Sender<bool>) {
            std::thread::spawn(move || {
                let is_ipv4 = listener.local_addr().unwrap().is_ipv4();
                for stream in listener.incoming().flatten() {
                    let _ = called.send(is_ipv4);
                    let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                    // One answer for each empty line, which ends a request.
                    while let Some(Ok(line)) = lines.next() {
                        if line.is_empty() {
                            let ok = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n";
                            let _ = (&stream).write_all(ok);
                        }
                    }
                }
            });
        }

        /// A port of `localhost` that answers on IPv6, and on IPv4 too when `both`.
        fn localhost(both: bool) -> (u16, Receiver<bool>) {
            let (called, calls) = channel();
            loop {
                let ipv4 = TcpListener::bind("127.0.0.1:0").unwrap();
                let port = ipv4.local_addr().unwrap().port();
                // Another program can have the same port there.
                let Ok(ipv6) = TcpListener::bind(("::1", port)) else {
                    continue;
                };
                answer(ipv6, called.clone());
                if both {
                    answer(ipv4, called);
                }
                return (port, calls);
            }
        }

        fn agent() -> Agent {
            let config = Agent::config_builder()
                .proxy(None)
                .timeout_global(Some(Duration::from_secs(20)));
            super::super::http_agent(config.build())
        }

        #[test]
        fn a_call_goes_to_ipv4_first_and_to_ipv6_when_only_that_answers() {
            for both in [true, false] {
                let (port, calls) = localhost(both);
                let first = ("localhost", port).to_socket_addrs().unwrap().next();
                assert!(first.unwrap().is_ipv6(), "macOS names IPv6 first");
                let url = format!("http://localhost:{port}/");
                agent().get(&url).call().unwrap();
                assert_eq!(calls.try_iter().collect::<Vec<_>>(), [both]);
            }
        }

        /// The proxy is set for one request, as Banana does on a Mac. Its own name is looked up the same way.
        #[test]
        fn a_proxy_is_called_on_ipv4_first_too() {
            let (port, calls) = localhost(true);
            let proxy = Proxy::new(&format!("http://localhost:{port}")).unwrap();
            let request = agent().get("http://song.test/");
            let request = request.config().proxy(Some(proxy)).build();
            request.call().unwrap();
            assert_eq!(calls.try_iter().collect::<Vec<_>>(), [true]);
        }
    }
}
