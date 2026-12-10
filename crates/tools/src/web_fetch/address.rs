//! Which addresses `web_fetch` may connect to. It runs on the host, outside the Sandbox, so
//! without this rule the model could reach the person's own machine, their network, or a cloud
//! metadata service.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use ipnet::Ipv4Net;
use reqwest::Url;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use tokio::net::lookup_host;
use url::Host;

/// Which addresses a fetch may connect to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reach {
    /// Only addresses on the public internet. The only reach outside tests.
    Public,
    /// Public addresses and this machine's loopback, so that tests can fetch from a server they
    /// run themselves.
    #[cfg(test)]
    PublicAndLoopback,
}

impl Reach {
    /// Returns whether a fetch may connect to `address`.
    pub(super) fn allows(self, address: IpAddr) -> bool {
        match self {
            Self::Public => is_public(address),
            #[cfg(test)]
            Self::PublicAndLoopback => address.is_loopback() || is_public(address),
        }
    }
}

impl Reach {
    /// Checks that `url`'s host has an address a fetch may connect to, so that a host out of
    /// reach is refused before anyone is asked to approve it.
    ///
    /// # Errors
    /// Says why the host is out of reach, or could not be looked up.
    pub(super) async fn check(self, url: &Url) -> Result<(), String> {
        let shown = url.host_str().unwrap_or_default();
        let address = match url.host() {
            Some(Host::Ipv4(address)) => IpAddr::V4(address),
            Some(Host::Ipv6(address)) => IpAddr::V6(address),
            Some(Host::Domain(name)) => return self.addresses(name).await.map(drop),
            None => return Err(format!("{url} names no host")),
        };
        if self.allows(address) {
            Ok(())
        } else {
            Err(out_of_reach(shown))
        }
    }

    /// Looks up `name`, returning the addresses a fetch may connect to.
    ///
    /// # Errors
    /// Says why none are left: the name has no address, or none is in reach. A `.local` name is
    /// never in reach, and is refused without asking the local network, which can take seconds
    /// to answer.
    async fn addresses(self, name: &str) -> Result<Vec<SocketAddr>, String> {
        // A URL's host is always lowercase, so its last label needs no case folding.
        if name.rsplit('.').next() == Some("local") {
            return Err(out_of_reach(name));
        }
        let found = lookup_host((name, 0)).await;
        let found = found.map_err(|error| format!("could not look up {name}: {error}"))?;
        let kept: Vec<_> = found.filter(|found| self.allows(found.ip())).collect();
        if kept.is_empty() {
            Err(out_of_reach(name))
        } else {
            Ok(kept)
        }
    }
}

/// Returns the reason a fetch from `host` is refused.
fn out_of_reach(host: &str) -> String {
    format!("{host} is a local or private address")
}

/// The name resolver every fetch connects through, which leaves out the addresses its [`Reach`]
/// does not allow. Checking again when connecting catches a name whose addresses changed after
/// [`Reach::check`] looked it up, and a host reached by a redirect.
pub(super) struct Resolver(pub(super) Reach);

impl Resolve for Resolver {
    fn resolve(&self, name: Name) -> Resolving {
        let reach = self.0;
        Box::pin(async move {
            let kept = reach.addresses(name.as_str()).await?;
            Ok(Box::new(kept.into_iter()) as Addrs)
        })
    }
}

/// Returns whether `address` is on the public internet, rather than this machine, a private
/// network, a link, or no particular host.
fn is_public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_public_v4(v4),
            None => is_public_v6(v6),
        },
    }
}

/// Shared address space for carrier-grade NAT, which the standard library has no stable test for.
const SHARED: Ipv4Net = Ipv4Net::new_assert(Ipv4Addr::new(100, 64, 0, 0), 10);

/// The tests for an IPv4 address that is not on the public internet: this machine, a private
/// network, a link, or no particular host.
const NOT_PUBLIC_V4: [fn(&Ipv4Addr) -> bool; 7] = [
    is_shared,
    Ipv4Addr::is_loopback,
    Ipv4Addr::is_private,
    Ipv4Addr::is_link_local,
    Ipv4Addr::is_unspecified,
    Ipv4Addr::is_broadcast,
    Ipv4Addr::is_multicast,
];

/// Returns whether the IPv4 `address` is on the public internet.
fn is_public_v4(address: Ipv4Addr) -> bool {
    !NOT_PUBLIC_V4.iter().any(|test| test(&address))
}

/// Returns whether `address` is in the shared address space for carrier-grade NAT.
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "it sits in NOT_PUBLIC_V4 beside the standard library's tests, which take a reference"
)]
fn is_shared(address: &Ipv4Addr) -> bool {
    SHARED.contains(address)
}

/// Returns whether the IPv6 `address`, which is not an IPv4 address in disguise, is on the
/// public internet.
fn is_public_v6(address: Ipv6Addr) -> bool {
    let local = address.is_loopback() || address.is_unique_local();
    let nowhere = address.is_unspecified() || address.is_multicast();
    !(local || nowhere || address.is_unicast_link_local())
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::*;

    /// Returns the addresses `reach`'s resolver gives for `name`, or why it gives none.
    async fn resolved(reach: Reach, name: &str) -> Result<Vec<IpAddr>, String> {
        let name = Name::from_str(name).unwrap();
        let addresses = Resolver(reach).resolve(name).await;
        let addresses = addresses.map_err(|error| error.to_string())?;
        Ok(addresses.map(|address| address.ip()).collect())
    }

    #[tokio::test]
    async fn the_resolver_drops_addresses_out_of_reach() {
        let refused = resolved(Reach::Public, "localhost").await;
        let allowed = resolved(Reach::PublicAndLoopback, "localhost").await;

        let expected = "localhost is a local or private address";
        assert_eq!(refused, Err(expected.to_owned()));
        assert!(allowed.unwrap().iter().all(IpAddr::is_loopback));
    }

    #[tokio::test]
    async fn checks_a_host_by_its_addresses_before_any_connection() {
        let check = async |reach: Reach, url: &str| {
            let url = Url::parse(url).unwrap();
            reach.check(&url).await
        };

        assert_eq!(check(Reach::Public, "http://1.1.1.1/").await, Ok(()));
        assert_eq!(
            check(Reach::PublicAndLoopback, "http://localhost/").await,
            Ok(())
        );
        for url in [
            "http://127.0.0.1/",
            "http://[::1]/",
            "http://localhost/",
            "http://a.localhost/",
            "http://printer.local/",
        ] {
            let refused = check(Reach::Public, url).await;
            assert!(refused.is_err(), "{url} was allowed");
        }
    }

    /// Returns whether `reach` allows the address written as `text`.
    fn allows(reach: Reach, text: &str) -> bool {
        reach.allows(text.parse().unwrap())
    }

    #[test]
    fn only_public_addresses_are_reachable() {
        let refused = [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "100.127.255.255",
            "0.0.0.0",
            "255.255.255.255",
            "224.0.0.1",
            "::1",
            "::",
            "fc00::1",
            "fd12::1",
            "fe80::1",
            "ff02::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
        ];
        let allowed = [
            "1.1.1.1",
            "93.184.216.34",
            "100.63.255.255",
            "100.128.0.1",
            "2606:4700::1111",
            "::ffff:1.1.1.1",
        ];

        for address in refused {
            assert!(!allows(Reach::Public, address), "{address} was allowed");
        }
        for address in allowed {
            assert!(allows(Reach::Public, address), "{address} was refused");
        }
    }

    #[test]
    fn tests_may_also_reach_loopback_and_nothing_else_private() {
        assert!(allows(Reach::PublicAndLoopback, "127.0.0.1"));
        assert!(allows(Reach::PublicAndLoopback, "::1"));
        assert!(allows(Reach::PublicAndLoopback, "1.1.1.1"));
        assert!(!allows(Reach::PublicAndLoopback, "10.1.2.3"));
        assert!(!allows(Reach::PublicAndLoopback, "169.254.169.254"));
    }
}
