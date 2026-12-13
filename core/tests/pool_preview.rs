use std::{
    io::Write,
    process::{Command, Stdio},
};

use rentnerproxy_app_load_balancer::{
    MAX_INPUT_BYTES, PreviewError, failover_defaults, preview_json,
};
use serde_json::{Value, json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

const HOST_ID: &str = "0193c005-0000-7000-8000-000000000021";
const POLICY_ID: &str = "0193c005-0000-7000-8000-000000000022";

fn revision(digit: char) -> String {
    format!("sha256:{}", digit.to_string().repeat(64))
}

fn desired() -> Value {
    json!({
        "version": 1,
        "platformRevision": revision('a'),
        "expectedPlatformRevision": revision('a'),
        "configuration": {
            "hostId": HOST_ID,
            "enabled": true,
            "forwardScheme": "https",
            "forwardHost": " Upstream.EXAMPLE. ",
            "forwardPort": 443,
            "accessPolicyId": POLICY_ID,
            "upstreamPool": {
                "policy": "first",
                "members": [
                    {"host": "upstream.example", "port": 443},
                    {"host": "backup.example", "port": 8443}
                ]
            }
        }
    })
}

fn preview(input: &Value) -> Result<Value, PreviewError> {
    let now = OffsetDateTime::parse("2026-01-02T03:04:05Z", &Rfc3339).unwrap();
    preview_json(&serde_json::to_vec(input).unwrap(), now)
        .map(|preview| serde_json::to_value(preview).unwrap())
}

#[test]
fn normalizes_the_import_without_implying_live_health_or_failover() {
    let input = desired();
    let result = preview(&input).unwrap();
    assert_eq!(result["platformRevision"], revision('a'));
    assert_eq!(result["configuration"]["forwardHost"], "upstream.example");
    assert_eq!(result["configuration"]["accessPolicyId"], POLICY_ID);
    assert_eq!(
        result["configuration"]["upstreamTls"],
        json!({"verify": true, "serverName": null, "trustedCaId": null})
    );
    assert!(
        result["configuration"]["upstreamPool"]
            .get("failover")
            .is_none()
    );
    assert_eq!(result["retryPolicy"], "disabled");
    assert!(result.get("passiveFailureStatuses").is_none());
    assert_eq!(result["health"]["state"], "unknown");
    assert_eq!(result["health"]["provenance"], "unverified_offline_import");
    let mut normalized = input;
    normalized["configuration"]["forwardHost"] = json!("upstream.example");
    assert_eq!(
        preview(&normalized).unwrap()["poolFingerprint"],
        result["poolFingerprint"]
    );
    let pool = &mut normalized["configuration"]["upstreamPool"];
    pool["members"].as_array_mut().unwrap().reverse();
    normalized["configuration"]["forwardHost"] = json!("backup.example");
    normalized["configuration"]["forwardPort"] = json!(8443);
    assert_ne!(
        preview(&normalized).unwrap()["poolFingerprint"],
        result["poolFingerprint"]
    );
}

#[test]
fn preserves_the_explicit_default_budgets_and_never_promises_a_replay() {
    let defaults = serde_json::to_value(failover_defaults()).unwrap();
    assert_eq!(
        defaults,
        json!({
            "active": {
                "path": "/health", "intervalSeconds": 10, "timeoutSeconds": 2,
                "fails": 2, "passes": 2, "expectedStatus": 200
            },
            "passive": { "failDurationSeconds": 30, "maxFails": 1 },
            "retries": { "maxRetries": 2, "tryDurationSeconds": 5, "tryIntervalMilliseconds": 250 }
        })
    );
    let mut input = desired();
    input["configuration"]["upstreamPool"]["failover"] = defaults.clone();
    let result = preview(&input).unwrap();
    assert_eq!(
        result["configuration"]["upstreamPool"]["failover"],
        defaults
    );
    assert_eq!(result["retryPolicy"], "before_connect_only");
    assert_eq!(result["passiveFailureStatuses"], json!([502, 503, 504]));
}

#[test]
fn rejects_duplicate_normalized_targets_primary_mismatch_and_invalid_members() {
    let mut input = desired();
    input["configuration"]["upstreamPool"]["members"][1] =
        json!({"host":"Upstream.EXAMPLE.", "port":443});
    assert!(matches!(
        preview(&input),
        Err(PreviewError::Invalid("duplicate or invalid pool member"))
    ));
    let mut input = desired();
    input["configuration"]["forwardPort"] = json!(444);
    assert!(matches!(
        preview(&input),
        Err(PreviewError::Invalid(
            "primary upstream differs from first pool member"
        ))
    ));
    for host in [
        "https://backup.example",
        "user@backup.example",
        "127.1",
        "fe80::1%eth0",
    ] {
        let mut input = desired();
        input["configuration"]["upstreamPool"]["members"][1]["host"] = json!(host);
        assert!(preview(&input).is_err(), "{host}");
    }
    for count in [0, 17] {
        let mut input = desired();
        input["configuration"]["upstreamPool"]["members"] =
            json!(vec![json!({"host":"backend", "port":80}); count]);
        assert!(matches!(
            preview(&input),
            Err(PreviewError::Invalid("pool member count"))
        ));
    }
}

#[test]
fn accepts_sixteen_ordered_members_and_normalizes_international_dns() {
    let mut input = desired();
    let mut members = vec![json!({"host":"B\u{fc}cher.example.", "port":443})];
    members
        .extend((1..16).map(|id| json!({"host": format!("backend-{id}.example"), "port":65535})));
    input["configuration"]["forwardHost"] = json!("xn--bcher-kva.example");
    input["configuration"]["upstreamPool"]["members"] = json!(members);
    let result = preview(&input).unwrap();
    let members = result["configuration"]["upstreamPool"]["members"]
        .as_array()
        .unwrap();
    assert_eq!(members.len(), 16);
    assert_eq!(
        members[0],
        json!({"host":"xn--bcher-kva.example", "port":443})
    );
    assert_eq!(
        members[15],
        json!({"host":"backend-15.example", "port":65535})
    );
}

#[test]
fn verified_ip_targets_require_a_dns_identity_and_custom_ca_requires_verification() {
    let mut input = desired();
    input["configuration"]["upstreamPool"]["members"][1]["host"] = json!("[2001:DB8::1]");
    assert!(matches!(
        preview(&input),
        Err(PreviewError::Invalid("upstream TLS policy"))
    ));
    input["configuration"]["upstreamTls"] = json!({
        "verify": true, "serverName": " Upstream.EXAMPLE. ", "trustedCaId": POLICY_ID
    });
    let result = preview(&input).unwrap();
    assert_eq!(
        result["configuration"]["upstreamPool"]["members"][1]["host"],
        "2001:db8::1"
    );
    assert_eq!(
        result["configuration"]["upstreamTls"]["serverName"],
        "upstream.example"
    );
    assert_eq!(
        result["configuration"]["upstreamTls"]["trustedCaId"],
        POLICY_ID
    );
    input["configuration"]["upstreamTls"]["serverName"] = json!("192.0.2.1");
    assert!(preview(&input).is_err());
    input["configuration"]["upstreamTls"]["serverName"] = json!("upstream.example");
    input["configuration"]["upstreamTls"]["verify"] = json!(false);
    assert!(preview(&input).is_err());
    input["configuration"]["upstreamTls"]["trustedCaId"] = Value::Null;
    assert_eq!(
        preview(&input).unwrap()["configuration"]["upstreamTls"]["verify"],
        false
    );
    input["configuration"]["forwardScheme"] = json!("http");
    assert!(matches!(
        preview(&input),
        Err(PreviewError::Invalid("TLS policy on an HTTP upstream"))
    ));
    input["configuration"]["upstreamTls"] = Value::Null;
    assert_eq!(
        preview(&input).unwrap()["configuration"]["upstreamTls"],
        Value::Null
    );
}

#[test]
fn accepts_legacy_v4_host_ids_but_requires_v7_ca_and_policy_references() {
    let v4 = "facad014-c638-4527-8cb9-e244c186da85";
    let mut input = desired();
    input["configuration"]["hostId"] = json!(v4);
    input["health"] = observed();
    input["health"]["hostId"] = json!(v4);
    let result = preview(&input).unwrap();
    assert_eq!(result["configuration"]["hostId"], v4);
    assert_eq!(result["health"]["state"], "available");
    assert_eq!(result["health"]["provenance"], "unverified_offline_import");
    input["configuration"]["accessPolicyId"] = json!(v4);
    assert!(matches!(
        preview(&input),
        Err(PreviewError::Invalid("host or access-policy reference"))
    ));
    input["configuration"]["accessPolicyId"] = json!(POLICY_ID);
    input["configuration"]["upstreamTls"] = json!({"verify": true, "trustedCaId": v4});
    assert!(matches!(
        preview(&input),
        Err(PreviewError::Invalid("upstream TLS policy"))
    ));
}

#[test]
fn rejects_unsafe_probe_paths_and_inconsistent_failover_budgets() {
    let mut input = desired();
    input["configuration"]["upstreamPool"]["failover"] =
        serde_json::to_value(failover_defaults()).unwrap();
    for path in [
        "https://example.test/health",
        "//elsewhere/health",
        "/path#fragment",
        "/path with spaces",
        "/%GG",
        "/bad\\path",
        "/{placeholder}",
        "",
    ] {
        input["configuration"]["upstreamPool"]["failover"]["active"]["path"] = json!(path);
        assert!(preview(&input).is_err(), "{path:?}");
    }
    input["configuration"]["upstreamPool"]["failover"]["active"]["path"] =
        json!("/health?service=api%20v1");
    assert!(preview(&input).is_ok());
    for (pointer, value) in [
        ("/active/intervalSeconds", json!(4)),
        ("/active/timeoutSeconds", json!(11)),
        ("/active/expectedStatus", json!(400)),
        ("/passive/maxFails", json!(3)),
        ("/retries/maxRetries", json!(16)),
        ("/retries/tryIntervalMilliseconds", json!(99)),
    ] {
        let mut unsafe_input = input.clone();
        let failover = &mut unsafe_input["configuration"]["upstreamPool"]["failover"];
        *failover.pointer_mut(pointer).unwrap() = value;
        assert!(preview(&unsafe_input).is_err(), "{pointer}");
    }
    input["configuration"]["upstreamPool"]["failover"]
        .as_object_mut()
        .unwrap()
        .remove("passive");
    assert!(matches!(
        preview(&input),
        Err(PreviewError::Invalid("retries without passive health"))
    ));
}

fn observed() -> Value {
    json!({
        "hostId": HOST_ID,
        "revision": revision('a'),
        "observedAt": "2026-01-02T03:04:00Z",
        "state": "available",
        "members": [
            {"index": 0, "host": "upstream.example", "port": 443, "state": "unavailable"},
            {"index": 1, "host": "backup.example", "port": 8443, "state": "available"}
        ]
    })
}

#[test]
fn health_requires_fresh_revision_bound_consistent_ordered_observation() {
    let mut input = desired();
    input["health"] = observed();
    let mut expected = observed();
    expected["provenance"] = json!("unverified_offline_import");
    assert_eq!(preview(&input).unwrap()["health"], expected);
    input["health"]["provenance"] = json!("live");
    let forged = preview(&input).unwrap();
    assert_eq!(forged["health"]["state"], "unknown");
    assert_eq!(forged["health"]["provenance"], "unverified_offline_import");
    input["health"] = observed();
    for (pointer, value) in [
        ("/hostId", json!(POLICY_ID)),
        ("/revision", json!(revision('b'))),
        ("/members/0/index", json!(1)),
        ("/members/1/port", json!(443)),
        ("/state", json!("all_unavailable")),
        ("/state", json!("healthy")),
        ("/observedAt", json!("2026-01-02T03:03:34Z")),
        ("/observedAt", json!("2026-01-02T03:04:11Z")),
        ("/observedAt", Value::Null),
    ] {
        let mut mismatched = input.clone();
        *mismatched["health"].pointer_mut(pointer).unwrap() = value;
        let result = preview(&mismatched).unwrap();
        assert_eq!(result["health"]["state"], "unknown", "{pointer}");
        assert_eq!(result["health"]["revision"], Value::Null);
        assert_eq!(result["health"]["members"][1]["state"], "unknown");
    }
    input["configuration"]["enabled"] = json!(false);
    assert_eq!(preview(&input).unwrap()["health"]["state"], "unknown");
}

#[test]
fn rejects_bad_envelopes_and_stale_imports() {
    let mut input = desired();
    input["expectedPlatformRevision"] = json!(revision('b'));
    assert!(matches!(
        preview(&input),
        Err(PreviewError::RevisionMismatch)
    ));
    input["expectedPlatformRevision"] = json!("not a revision");
    assert!(matches!(
        preview(&input),
        Err(PreviewError::Invalid("Platform revision"))
    ));
    input = desired();
    input["version"] = json!(2);
    assert!(matches!(
        preview(&input),
        Err(PreviewError::UnsupportedVersion)
    ));
    input = desired();
    input["configuration"]["upstreamPool"]["members"][0]["tls"] = json!("private");
    let error = preview(&input).err().unwrap().to_string();
    assert!(!error.contains("private") && !error.contains("tls"));
    assert!(matches!(
        preview_json(&vec![b' '; MAX_INPUT_BYTES + 1], OffsetDateTime::UNIX_EPOCH),
        Err(PreviewError::InputTooLarge)
    ));
}

#[test]
fn executable_reads_stdin_and_produces_preview_json() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rentnerproxy-app-load-balancer"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(&desired()).unwrap())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["configuration"]["hostId"], HOST_ID);
    assert_eq!(result["health"]["state"], "unknown");
    assert_eq!(result["health"]["provenance"], "unverified_offline_import");
}
