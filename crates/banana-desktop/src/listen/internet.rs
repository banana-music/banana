//! The connection to Banana's server for Listen together over the internet: TLS with Windows' own certificate check to
//! the site, or plain TCP to a test server on this PC in a `cdp-test` build. No proxy is used yet.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

use banana_listen::relay::{Connect, Introducer};
use banana_listen::ws::Duplex;
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, StreamOwned};
use rustls_platform_verifier::BuilderVerifierExt as _;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// The TLS handshake has this long, before the session's short reads begin.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// Where the server is: `https://host` for the site, or `http://localhost:<port>` for a test server on this PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Site(String),
    ThisPc(u16),
}

impl Place {
    /// The server for this build: in a `cdp-test` build only a server on this PC named in `BANANA_ACCOUNT_SITE`, and
    /// none without it; otherwise the site, or another https site named at build time.
    pub fn from_build() -> Option<Self> {
        if cfg!(feature = "cdp-test") {
            return std::env::var("BANANA_ACCOUNT_SITE")
                .ok()
                .and_then(|v| Self::this_pc(&v));
        }
        Self::site(option_env!("BANANA_ACCOUNT_SITE").unwrap_or(crate::config::SITE))
    }

    pub fn site(text: &str) -> Option<Self> {
        let host = text.strip_prefix("https://")?.trim_end_matches('/');
        let good = !host.is_empty()
            && host.len() <= 100
            && host
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-');
        good.then(|| Self::Site(host.to_owned()))
    }

    pub fn this_pc(text: &str) -> Option<Self> {
        let rest = text
            .strip_prefix("http://localhost:")
            .or_else(|| text.strip_prefix("http://127.0.0.1:"))?;
        let port: u16 = rest.trim_end_matches('/').parse().ok()?;
        (port > 0).then_some(Self::ThisPc(port))
    }

    fn host_header(&self) -> String {
        match self {
            Self::Site(host) => host.clone(),
            Self::ThisPc(port) => format!("localhost:{port}"),
        }
    }
}

struct Tls(StreamOwned<ClientConnection, TcpStream>);

impl Read for Tls {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for Tls {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl Duplex for Tls {
    fn set_read_timeout(&self, wait: Option<Duration>) -> io::Result<()> {
        self.0.sock.set_read_timeout(wait)
    }
}

fn tcp(addresses: impl ToSocketAddrs) -> io::Result<TcpStream> {
    let mut last = io::Error::other("no address");
    for address in addresses.to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
            Ok(stream) => {
                stream.set_nodelay(true)?;
                return Ok(stream);
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn tls(host: &str) -> io::Result<Box<dyn Duplex>> {
    let config = ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .and_then(|builder| builder.with_platform_verifier())
    .map_err(io::Error::other)?
    .with_no_client_auth();
    let name = ServerName::try_from(host.to_owned()).map_err(io::Error::other)?;
    let mut connection = ClientConnection::new(Arc::new(config), name).map_err(io::Error::other)?;
    let mut sock = tcp((host, 443))?;
    sock.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
    sock.set_write_timeout(Some(HANDSHAKE_TIMEOUT))?;
    while connection.is_handshaking() {
        connection.complete_io(&mut sock)?;
    }
    Ok(Box::new(Tls(StreamOwned::new(connection, sock))))
}

/// The introducer at `place`, as this Banana.
pub fn introducer(place: &Place) -> Introducer {
    let connect: Connect = match place.clone() {
        Place::Site(host) => Arc::new(move || tls(&host)),
        Place::ThisPc(port) => Arc::new(move || {
            let stream = tcp(SocketAddr::from(([127, 0, 0, 1], port)))?;
            Ok(Box::new(stream) as Box<dyn Duplex>)
        }),
    };
    Introducer {
        connect,
        host: place.host_header(),
        client: format!("banana-desktop/{}", env!("CARGO_PKG_VERSION")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_is_the_site_over_https_or_a_test_server_on_this_pc() {
        assert_eq!(
            Place::site(crate::config::SITE),
            Some(Place::Site("bananatunes.com".into()))
        );
        for bad in [
            "http://bananatunes.com",
            "https://a.b/x",
            "https://A.B",
            "https://a.b:8080",
            "https://",
        ] {
            assert_eq!(Place::site(bad), None, "{bad}");
        }
        assert_eq!(
            Place::this_pc("http://localhost:8080"),
            Some(Place::ThisPc(8080))
        );
        assert_eq!(
            Place::this_pc("http://127.0.0.1:8080/"),
            Some(Place::ThisPc(8080))
        );
        for bad in [
            "http://example.com:8080",
            "https://localhost:8080",
            "http://localhost:0",
            "http://localhost",
        ] {
            assert_eq!(Place::this_pc(bad), None, "{bad}");
        }
        assert_eq!(introducer(&Place::ThisPc(8080)).host, "localhost:8080");
    }
}
