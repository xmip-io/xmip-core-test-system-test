//! A forward proxy the Reference Environment's proxy settings name, run as
//! a far end of its own as local processes (ADR-0079; the owner, 2026-12-09:
//! *Xmip may reach, but firewall and proxy settings make the rules for reach
//! of Xmip*). On machines the proxies are machines of the environment, a
//! Squid and a Dante (Deploy-XmipEnvironment); on this computer the proxy
//! library's own stand-ins serve in their place: an HTTP CONNECT proxy or a
//! SOCKS5 one, as the settings reach it, refusing a tunnel to each far end
//! the settings say it bars. As local processes the far ends listen on no
//! network address of their own, so every far end the Reference
//! Environment names is reached at the door the roll holds open for them.
//!
//! It listens on loopback, says [`super::program::READY`], then [`LISTENING`]
//! and where, and ends when its input does, saying how many tunnels it
//! opened.

use std::io::{BufRead, Write};
use std::net::SocketAddr;

use proxy::Kind;
use proxy::far_end::{Rules, Running, http, socks};

use super::program::READY;
use crate::Error;
use crate::reference_environment::{proxies, source as selected_cluster};

/// What a proxy says after it is ready, before where it listens.
pub const LISTENING: &str = "listening";

/// The kind the proxy settings reach the proxy `name` as: of the first
/// node's settings that tunnel through it.
///
/// # Errors
/// Where the settings do not read, or no node's reaches through `name`.
pub fn kind(name: &str) -> Result<Kind, Error> {
    let proxies = proxies()?;
    let nodes = configure::cluster::nodes(selected_cluster()).map_err(Error::told)?;
    nodes
        .iter()
        .filter_map(|node| proxies.settings(node))
        .filter_map(proxy::Settings::tunnel)
        .find(|tunnel| tunnel.host() == name)
        .map(proxy::Proxy::kind)
        .ok_or_else(|| {
            Error::refused(format!(
                "REFUSED: no node's proxy settings reach through {name}"
            ))
        })
}

/// The proxy `name` started on loopback, every far end the Reference
/// Environment names reached at `door`, refusing a tunnel to each the
/// settings bar.
///
/// # Errors
/// Where the settings do not read, name `name` as no forward proxy, or it
/// cannot listen.
pub fn start(name: &str, door: SocketAddr) -> Result<Running, Error> {
    let proxies = proxies()?;
    let forward = proxies.forward(name).ok_or_else(|| {
        Error::refused(format!(
            "REFUSED: the proxy settings name no forward proxy {name}"
        ))
    })?;
    let named = super::named(selected_cluster())?;
    let far_ends = named.senders.iter().chain(&named.receivers);
    let rules = Rules {
        refused: forward.refuses.clone(),
        names: far_ends.map(|far_end| (far_end.clone(), door)).collect(),
        ..Rules::default()
    };
    let started = match kind(name)? {
        Kind::Socks5 => socks::start("127.0.0.1:0", rules),
        _ => http::start("127.0.0.1:0", rules),
    };
    started
        .map_err(|failed| Error::refused(format!("REFUSED: the proxy {name}: {}", failed.message)))
}

/// The proxy `name`: started, [`READY`] said and then [`LISTENING`] with where it
/// listens, then serving until `input` ends; how many tunnels it opened.
///
/// # Errors
/// Where it does not start, or `door` is no address.
pub fn proxying(
    name: &str,
    door: &str,
    input: impl BufRead,
    output: &mut impl Write,
) -> Result<u64, Error> {
    let door: SocketAddr = door
        .parse()
        .map_err(|failed| Error::failed(format!("--door {door}"), failed))?;
    let running = start(name, door)?;
    writeln!(output, "{READY}\n{LISTENING} {}", running.address())
        .and_then(|()| output.flush())
        .map_err(Error::of)?;
    for _ in input.lines().map_while(Result::ok) {}
    Ok(u64::try_from(running.served()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn each_forward_proxy_is_started_as_the_settings_reach_it() {
        assert_eq!(
            kind("PRX1").expect("the settings should reach PRX1"),
            Kind::Http
        );
        assert_eq!(
            kind("PRX2").expect("the settings should reach PRX2"),
            Kind::Socks5
        );
        assert!(kind("RPX1").is_err(), "a reverse proxy is reached by none");
        let door = TcpListener::bind("127.0.0.1:0").expect("a door should open");
        let address = door.local_addr().expect("the door should have an address");
        let mut said = Vec::new();
        let tunneled = proxying("PRX1", &address.to_string(), &b""[..], &mut said)
            .expect("PRX1 should serve until its input ends");
        assert_eq!(tunneled, 0);
        let said = String::from_utf8(said).expect("what it said should be text");
        assert!(said.starts_with("ready\nlistening 127.0.0.1:"), "{said}");
        assert!(proxying("PRX1", "nowhere", &b""[..], &mut Vec::new()).is_err());
    }
}
