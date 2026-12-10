use super::ImgError;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

pub struct AllowedUrl(reqwest::Url);

impl AllowedUrl {
    pub(crate) fn as_str(&self) -> &str {
        self.0.as_str()
    }

    #[cfg(test)]
    pub(crate) fn from_raw(url: reqwest::Url) -> Self {
        Self(url)
    }
}

pub trait ResolveHost: Clone + Send + Sync + 'static {
    fn lookup(
        &self,
        host: &str,
    ) -> impl std::future::Future<Output = Result<Vec<IpAddr>, ImgError>> + Send;
}

#[derive(Clone, Copy, Debug)]
pub struct SystemLookup;

impl ResolveHost for SystemLookup {
    async fn lookup(&self, host: &str) -> Result<Vec<IpAddr>, ImgError> {
        lookup_ips(host).await
    }
}

pub async fn parse_upstream(raw: &str, hosts: &[&str]) -> Result<AllowedUrl, ImgError> {
    parse_with(raw, hosts, &SystemLookup).await
}

pub(crate) async fn parse_with(
    raw: &str,
    hosts: &[&str],
    resolve: &impl ResolveHost,
) -> Result<AllowedUrl, ImgError> {
    let url = syntax(raw, hosts)?;
    let host = url.host_str().ok_or(ImgError::Rejected)?;
    let ips = resolve.lookup(host).await?;
    ensure_public(&ips)?;
    Ok(AllowedUrl(url))
}

pub(super) fn syntax(raw: &str, hosts: &[&str]) -> Result<reqwest::Url, ImgError> {
    let url = reqwest::Url::parse(raw).map_err(|_| ImgError::Rejected)?;
    if url.scheme() != "https"
        || authority_has_userinfo(raw)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some_and(|port| port != 443)
        || url.fragment().is_some()
        || !allowed_host(&url, hosts)
    {
        return Err(ImgError::Rejected);
    }
    Ok(url)
}

fn authority_has_userinfo(raw: &str) -> bool {
    let Some(rest) = raw.strip_prefix("https://") else {
        return false;
    };
    rest.split(['/', '?', '#'])
        .next()
        .is_some_and(|authority| authority.contains('@'))
}

fn allowed_host(url: &reqwest::Url, hosts: &[&str]) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    if host.parse::<IpAddr>().is_ok() {
        return false;
    }
    hosts
        .iter()
        .any(|allowed| host.eq_ignore_ascii_case(allowed))
}

pub(crate) async fn lookup_ips(host: &str) -> Result<Vec<IpAddr>, ImgError> {
    let sockets = tokio::net::lookup_host((host, 443))
        .await
        .map_err(|_| ImgError::Rejected)?;
    let ips: Vec<IpAddr> = sockets.map(|socket| socket.ip()).collect();
    if ips.is_empty() {
        return Err(ImgError::Rejected);
    }
    Ok(ips)
}

pub(crate) fn ensure_public(ips: &[IpAddr]) -> Result<(), ImgError> {
    if ips.is_empty() || ips.iter().any(|ip| !is_public_unicast(*ip)) {
        Err(ImgError::Rejected)
    } else {
        Ok(())
    }
}

fn is_public_unicast(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(address) => is_public_v4(address),
        IpAddr::V6(address) => is_public_v6(address),
    }
}

fn is_public_v4(address: Ipv4Addr) -> bool {
    !(address.is_private()
        || address.is_loopback()
        || address.is_link_local()
        || address.is_broadcast()
        || address.is_documentation()
        || address.is_unspecified()
        || address.is_multicast()
        || is_shared(address)
        || is_ietf_protocol_assignments(address)
        || is_benchmarking(address)
        || is_reserved(address))
}

fn is_shared(address: Ipv4Addr) -> bool {
    let [first, second, ..] = address.octets();
    first == 100 && (second & 0b1100_0000) == 0b0100_0000
}

fn is_ietf_protocol_assignments(address: Ipv4Addr) -> bool {
    let [first, second, third, _] = address.octets();
    first == 192 && second == 0 && third == 0
}

fn is_benchmarking(address: Ipv4Addr) -> bool {
    let [first, second, ..] = address.octets();
    first == 198 && (second & 0b1111_1110) == 18
}

fn is_reserved(address: Ipv4Addr) -> bool {
    address.octets()[0] >= 240
}

fn is_public_v6(address: Ipv6Addr) -> bool {
    if address.is_unspecified() || address.is_loopback() || address.is_multicast() {
        return false;
    }
    if let Some(mapped) = address.to_ipv4() {
        return is_public_v4(mapped);
    }
    let segments = address.segments();
    let documentation = segments[0] == 0x2001 && segments[1] == 0x0db8;
    !(address.is_unique_local() || address.is_unicast_link_local() || documentation)
}
