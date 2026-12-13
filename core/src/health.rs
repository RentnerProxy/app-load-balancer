use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime, format_description::well_known::Rfc3339};

use crate::pool::Configuration;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Observation {
    host_id: String,
    revision: Option<String>,
    observed_at: Option<String>,
    state: HealthState,
    members: Vec<MemberHealth>,
}

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum HealthState {
    Available,
    AllUnavailable,
    Unknown,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct MemberHealth {
    index: usize,
    host: String,
    port: u16,
    state: MemberState,
}

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum MemberState {
    Available,
    Unavailable,
    Unknown,
}

pub(crate) fn preview_health(
    observed: Option<&serde_json::value::RawValue>,
    configuration: &Configuration,
    platform_revision: &str,
    now: OffsetDateTime,
) -> Observation {
    let Some(result) =
        observed.and_then(|value| serde_json::from_str::<Observation>(value.get()).ok())
    else {
        return unknown(configuration);
    };
    let expected = &configuration.pool.members;
    let observed_at = result
        .observed_at
        .as_deref()
        .and_then(|value| OffsetDateTime::parse(value, &Rfc3339).ok());
    if !configuration.enabled
        || !result.host_id.eq_ignore_ascii_case(&configuration.host_id)
        || result.revision.as_deref() != Some(platform_revision)
        || observed_at.is_none_or(|value| {
            let age = now - value;
            age > Duration::seconds(30) || age < Duration::seconds(-5)
        })
        || result.members.len() != expected.len()
        || result
            .members
            .iter()
            .zip(expected)
            .enumerate()
            .any(|(index, (observed, member))| {
                observed.index != index
                    || observed.host != member.host
                    || observed.port != member.port
            })
        || result.state != aggregate(&result.members)
    {
        return unknown(configuration);
    }
    Observation {
        host_id: configuration.host_id.clone(),
        ..result
    }
}

fn aggregate(members: &[MemberHealth]) -> HealthState {
    if members
        .iter()
        .any(|member| member.state == MemberState::Available)
    {
        HealthState::Available
    } else if members
        .iter()
        .all(|member| member.state == MemberState::Unavailable)
    {
        HealthState::AllUnavailable
    } else {
        HealthState::Unknown
    }
}

fn unknown(configuration: &Configuration) -> Observation {
    Observation {
        host_id: configuration.host_id.clone(),
        revision: None,
        observed_at: None,
        state: HealthState::Unknown,
        members: configuration
            .pool
            .members
            .iter()
            .enumerate()
            .map(|(index, member)| MemberHealth {
                index,
                host: member.host.clone(),
                port: member.port,
                state: MemberState::Unknown,
            })
            .collect(),
    }
}
