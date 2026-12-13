use std::{collections::HashSet, net::Ipv4Addr};

use serde::{Deserialize, Deserializer, Serialize};
use url::Url;

use crate::PreviewError;

pub(crate) const MAX_MEMBERS: usize = 16;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Configuration {
    pub(crate) host_id: String,
    pub(crate) enabled: bool,
    forward_scheme: Scheme,
    forward_host: String,
    forward_port: u16,
    upstream_tls: Option<Tls>,
    access_policy_id: Option<String>,
    #[serde(rename = "upstreamPool")]
    pub(crate) pool: Pool,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Scheme {
    Http,
    Https,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Tls {
    verify: bool,
    server_name: Option<String>,
    trusted_ca_id: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Pool {
    policy: Policy,
    pub(crate) members: Vec<Member>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    failover: Option<Failover>,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Policy {
    RoundRobin,
    First,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Member {
    pub(crate) host: String,
    pub(crate) port: u16,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Failover {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    active: Option<ActiveHealth>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    passive: Option<PassiveHealth>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    retries: Option<Retries>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ActiveHealth {
    path: String,
    interval_seconds: u16,
    timeout_seconds: u16,
    fails: u8,
    passes: u8,
    expected_status: u16,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PassiveHealth {
    fail_duration_seconds: u16,
    max_fails: u8,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Retries {
    max_retries: u8,
    try_duration_seconds: u16,
    try_interval_milliseconds: u16,
}

pub fn failover_defaults() -> Failover {
    Failover {
        active: Some(ActiveHealth {
            path: "/health".into(),
            interval_seconds: 10,
            timeout_seconds: 2,
            fails: 2,
            passes: 2,
            expected_status: 200,
        }),
        passive: Some(PassiveHealth {
            fail_duration_seconds: 30,
            max_fails: 1,
        }),
        retries: Some(Retries {
            max_retries: 2,
            try_duration_seconds: 5,
            try_interval_milliseconds: 250,
        }),
    }
}

fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

impl Configuration {
    pub(crate) fn validate(&mut self) -> Result<(), PreviewError> {
        if !canonical_uuid(&self.host_id)
            || self
                .access_policy_id
                .as_deref()
                .is_some_and(|id| !uuid_v7(id))
        {
            return Err(PreviewError::Invalid("host or access-policy reference"));
        }
        self.pool.validate()?;
        self.forward_host =
            normalize_host(&self.forward_host).ok_or(PreviewError::Invalid("primary upstream"))?;
        let first = &self.pool.members[0];
        if first.host != self.forward_host || first.port != self.forward_port {
            return Err(PreviewError::Invalid(
                "primary upstream differs from first pool member",
            ));
        }
        self.normalize_tls()
    }

    fn normalize_tls(&mut self) -> Result<(), PreviewError> {
        if matches!(self.forward_scheme, Scheme::Http) {
            if self.upstream_tls.is_some() {
                return Err(PreviewError::Invalid("TLS policy on an HTTP upstream"));
            }
            return Ok(());
        }
        let tls = self.upstream_tls.get_or_insert(Tls {
            verify: true,
            server_name: None,
            trusted_ca_id: None,
        });
        if let Some(server_name) = &mut tls.server_name {
            *server_name = normalize_dns(server_name.trim())
                .ok_or(PreviewError::Invalid("upstream TLS server name"))?;
        }
        if tls.trusted_ca_id.as_deref().is_some_and(|id| !uuid_v7(id))
            || (!tls.verify && tls.trusted_ca_id.is_some())
            || (tls.verify
                && tls.server_name.is_none()
                && self.pool.members.iter().any(|member| {
                    member.host.contains(':') || member.host.parse::<Ipv4Addr>().is_ok()
                }))
        {
            return Err(PreviewError::Invalid("upstream TLS policy"));
        }
        Ok(())
    }
}

impl Pool {
    fn validate(&mut self) -> Result<(), PreviewError> {
        if !(1..=MAX_MEMBERS).contains(&self.members.len()) {
            return Err(PreviewError::Invalid("pool member count"));
        }
        let mut targets = HashSet::with_capacity(self.members.len());
        for member in &mut self.members {
            member.host =
                normalize_host(&member.host).ok_or(PreviewError::Invalid("pool member host"))?;
            if member.port == 0 || !targets.insert((member.host.as_str(), member.port)) {
                return Err(PreviewError::Invalid("duplicate or invalid pool member"));
            }
        }
        if let Some(failover) = &self.failover {
            failover.validate(self.policy)?;
        }
        Ok(())
    }

    pub(crate) fn passive_health_enabled(&self) -> bool {
        self.failover
            .as_ref()
            .is_some_and(|failover| failover.passive.is_some())
    }

    pub(crate) fn retries_enabled(&self) -> bool {
        self.failover
            .as_ref()
            .is_some_and(|failover| failover.retries.is_some())
    }
}

impl Failover {
    fn validate(&self, policy: Policy) -> Result<(), PreviewError> {
        if self.active.is_none() && self.passive.is_none() && self.retries.is_none() {
            return Err(PreviewError::Invalid("empty failover settings"));
        }
        if self.active.as_ref().is_some_and(|active| {
            !valid_health_path(&active.path)
                || !(5..=300).contains(&active.interval_seconds)
                || !(1..=30).contains(&active.timeout_seconds)
                || active.timeout_seconds > active.interval_seconds
                || !(1..=10).contains(&active.fails)
                || !(1..=10).contains(&active.passes)
                || !(200..=399).contains(&active.expected_status)
        }) || self.passive.as_ref().is_some_and(|passive| {
            !(1..=300).contains(&passive.fail_duration_seconds)
                || !(1..=10).contains(&passive.max_fails)
        }) {
            return Err(PreviewError::Invalid("health check settings"));
        }
        if let Some(retries) = &self.retries {
            let passive = self
                .passive
                .as_ref()
                .ok_or(PreviewError::Invalid("retries without passive health"))?;
            if !(1..=15).contains(&retries.max_retries)
                || !(1..=30).contains(&retries.try_duration_seconds)
                || !(100..=5_000).contains(&retries.try_interval_milliseconds)
                || u32::from(retries.try_interval_milliseconds)
                    > u32::from(retries.try_duration_seconds) * 1_000
                || (matches!(policy, Policy::First) && retries.max_retries < passive.max_fails)
            {
                return Err(PreviewError::Invalid("retry budget"));
            }
        }
        Ok(())
    }
}

fn valid_health_path(path: &str) -> bool {
    if path.len() > 2_048
        || !path.starts_with('/')
        || path.starts_with("//")
        || path
            .bytes()
            .any(|byte| !byte.is_ascii_graphic() || matches!(byte, b'#' | b'\\' | b'{' | b'}'))
    {
        return false;
    }
    let mut bytes = path.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%'
            && !(bytes.next().is_some_and(|digit| digit.is_ascii_hexdigit())
                && bytes.next().is_some_and(|digit| digit.is_ascii_hexdigit()))
        {
            return false;
        }
    }
    true
}

pub(crate) fn normalize_host(host: &str) -> Option<String> {
    if host.encode_utf16().count() > 1_024 {
        return None;
    }
    let host = host.trim();
    let address = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host);
    if address.contains(':') {
        if address.len() > 45
            || !address
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() || matches!(byte, b':' | b'.'))
        {
            return None;
        }
        let url = Url::parse(&format!("http://[{address}]")).ok()?;
        return url
            .host_str()?
            .strip_prefix('[')?
            .strip_suffix(']')
            .map(str::to_owned);
    }
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        return Some(ip.to_string());
    }
    normalize_dns(host)
}

fn normalize_dns(host: &str) -> Option<String> {
    if host.is_empty()
        || host.encode_utf16().count() > 1_024
        || host
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || "/:\\?#@%[]".contains(ch))
    {
        return None;
    }
    let url = Url::parse(&format!("http://{host}")).ok()?;
    let url::Host::Domain(domain) = url.host()? else {
        return None;
    };
    let domain = domain.strip_suffix('.').unwrap_or(domain);
    if domain.len() > 253
        || !domain.split('.').all(|label| {
            let bytes = label.as_bytes();
            (1..=63).contains(&bytes.len())
                && bytes[0] != b'-'
                && bytes[bytes.len() - 1] != b'-'
                && bytes
                    .iter()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'z' | b'-'))
        })
    {
        return None;
    }
    Some(domain.to_owned())
}

pub(crate) fn canonical_uuid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => matches!(byte, b'0'..=b'9' | b'a'..=b'f'),
        })
}

fn uuid_v7(value: &str) -> bool {
    canonical_uuid(value)
        && value.as_bytes()[14] == b'7'
        && matches!(value.as_bytes()[19], b'8' | b'9' | b'a' | b'b')
}
