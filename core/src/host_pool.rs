use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::pool::{MAX_MEMBERS, Member, Policy, Scheme, canonical_uuid, normalize_host};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Snapshot {
    host_id: String,
    enabled: bool,
    revision: String,
    upstream: Upstream,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Upstream {
    scheme: Scheme,
    targets: Vec<Target>,
    // A missing pool field is not an explicit report that the host has no pool.
    #[serde(deserialize_with = "required_nullable")]
    pool: Option<PoolSettings>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    address: String,
    port: u16,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PoolSettings {
    policy: Policy,
    active_health: bool,
    passive_health: bool,
    retries: bool,
}

fn required_nullable<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(deserializer)
}

pub(crate) fn project(bytes: &[u8], requested: &str) -> Option<Value> {
    let snapshot: Snapshot = serde_json::from_slice(bytes).ok()?;
    if snapshot.host_id != requested
        || !canonical_uuid(requested)
        || snapshot.revision.len() != 64
        || !snapshot
            .revision
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return None;
    }
    let Upstream {
        scheme,
        targets,
        pool,
    } = snapshot.upstream;
    let mut seen = BTreeSet::new();
    if !(1..=MAX_MEMBERS).contains(&targets.len())
        || targets.iter().any(|target| {
            target.port == 0
                || normalize_host(&target.address).as_deref() != Some(&target.address)
                || !seen.insert((target.address.as_str(), target.port))
        })
    {
        return None;
    }
    let Some(settings) = pool else {
        return (targets.len() == 1).then(|| json!({"state":"no_pool","hostId":requested}));
    };
    if settings.retries && !settings.passive_health {
        return None;
    }
    let members: Vec<_> = targets
        .into_iter()
        .map(|target| Member {
            host: target.address,
            port: target.port,
        })
        .collect();
    // Only the stored configuration flags are available. They say nothing about runtime health.
    Some(json!({
        "state": "pool",
        "hostId": requested,
        "enabled": snapshot.enabled,
        "scheme": scheme,
        "policy": settings.policy,
        "members": members,
        "activeHealth": settings.active_health,
        "passiveHealth": settings.passive_health,
        "retries": settings.retries,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: &str = "550e8400-e29b-41d4-a716-446655440000";

    fn snapshot() -> Value {
        json!({"hostId":HOST,"enabled":false,"revision":"a".repeat(64),
            "upstream":{"scheme":"https","targets":[{"address":"example.test","port":443}],
                "pool":{"policy":"first","activeHealth":true,"passiveHealth":false,"retries":false}}})
    }

    #[test]
    fn exact_bound_host_projects_only_ordered_members_and_configuration_flags() {
        let bytes = snapshot().to_string();
        let reply = project(bytes.as_bytes(), HOST).unwrap();
        assert_eq!(
            reply,
            json!({"state":"pool","hostId":HOST,"enabled":false,"scheme":"https",
            "policy":"first","members":[{"host":"example.test","port":443}],"activeHealth":true,
            "passiveHealth":false,"retries":false})
        );
        assert!(project(bytes.as_bytes(), "550e8400-e29b-41d4-a716-446655440001").is_none());
    }

    #[test]
    fn rejects_private_or_incomplete_pool_settings_and_inconsistent_flags() {
        let mut source = snapshot();
        source["upstream"]["pool"]["failover"] =
            json!({"active":{"path":"/health?token=synthetic"}});
        assert!(project(source.to_string().as_bytes(), HOST).is_none());
        let mut source = snapshot();
        source["upstream"]["pool"]
            .as_object_mut()
            .unwrap()
            .remove("activeHealth");
        assert!(project(source.to_string().as_bytes(), HOST).is_none());
        let mut source = snapshot();
        source["upstream"]["pool"]["retries"] = json!(true);
        assert!(project(source.to_string().as_bytes(), HOST).is_none());
        source["upstream"]["pool"]["passiveHealth"] = json!(true);
        assert_eq!(
            project(source.to_string().as_bytes(), HOST).unwrap()["retries"],
            true
        );
        source["upstream"]["pool"]["policy"] = json!("least_connections");
        assert!(project(source.to_string().as_bytes(), HOST).is_none());
    }

    #[test]
    fn absent_and_unrecognized_pool_evidence_are_distinct() {
        let mut source = snapshot();
        source["upstream"]["pool"] = Value::Null;
        assert_eq!(
            project(source.to_string().as_bytes(), HOST),
            Some(json!({"state":"no_pool","hostId":HOST}))
        );
        source["upstream"].as_object_mut().unwrap().remove("pool");
        assert!(project(source.to_string().as_bytes(), HOST).is_none());
        let mut source = snapshot();
        source["upstream"]["targets"][0]["address"] = json!("http://example.test/secret");
        assert!(project(source.to_string().as_bytes(), HOST).is_none());
        let mut source = snapshot();
        source["upstream"]["targets"]
            .as_array_mut()
            .unwrap()
            .push(json!({"address":"example.test","port":443}));
        assert!(project(source.to_string().as_bytes(), HOST).is_none());
    }
}
