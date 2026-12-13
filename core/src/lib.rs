#[cfg(unix)]
mod app;
#[cfg(any(unix, test))]
mod host_pool;

#[cfg(unix)]
pub use app::run;

mod health;
mod pool;

use std::fmt::{self, Write};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;

use health::{Observation, preview_health};
use pool::Configuration;

pub const MAX_INPUT_BYTES: usize = 128 * 1024;

#[derive(Debug)]
pub enum PreviewError {
    InputTooLarge,
    InvalidJson(serde_json::Error),
    UnsupportedVersion,
    Invalid(&'static str),
    RevisionMismatch,
}

impl fmt::Display for PreviewError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InputTooLarge => output.write_str("Pool import exceeds 128 KiB"),
            Self::InvalidJson(error) => {
                write!(
                    output,
                    "Invalid pool import at line {}, column {}",
                    error.line(),
                    error.column()
                )
            }
            Self::UnsupportedVersion => output.write_str("Unsupported pool import version"),
            Self::Invalid(field) => write!(output, "Invalid {field}"),
            Self::RevisionMismatch => {
                output.write_str("Platform revision does not match the import")
            }
        }
    }
}

impl std::error::Error for PreviewError {}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Import {
    version: u8,
    platform_revision: String,
    expected_platform_revision: String,
    configuration: Configuration,
    health: Option<Box<serde_json::value::RawValue>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolPreview {
    platform_revision: String,
    pool_fingerprint: String,
    configuration: Configuration,
    retry_policy: RetryPolicy,
    #[serde(skip_serializing_if = "Option::is_none")]
    passive_failure_statuses: Option<[u16; 3]>,
    health: HealthPreview,
}

#[derive(Serialize)]
struct HealthPreview {
    provenance: &'static str,
    #[serde(flatten)]
    observation: Observation,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum RetryPolicy {
    Disabled,
    BeforeConnectOnly,
}

/// Validates one explicit host-pool projection and returns an offline preview.
/// The fingerprint covers normalized pool configuration. The supplied revisions and
/// observation can be checked for consistency, but do not establish live Platform state.
///
/// # Errors
///
/// Returns an error for an oversized, unsupported, stale-revision or invalid configuration import.
pub fn preview_json(input: &[u8], now: OffsetDateTime) -> Result<PoolPreview, PreviewError> {
    if input.len() > MAX_INPUT_BYTES {
        return Err(PreviewError::InputTooLarge);
    }

    let Import {
        version,
        platform_revision,
        expected_platform_revision,
        mut configuration,
        health,
    } = serde_json::from_slice(input).map_err(PreviewError::InvalidJson)?;
    if version != 1 {
        return Err(PreviewError::UnsupportedVersion);
    }
    if !valid_revision(&platform_revision) || !valid_revision(&expected_platform_revision) {
        return Err(PreviewError::Invalid("Platform revision"));
    }
    if platform_revision != expected_platform_revision {
        return Err(PreviewError::RevisionMismatch);
    }
    configuration.validate()?;
    let retry_policy = if configuration.pool.retries_enabled() {
        // Caddy may retry a failed dial, but must never replay a request after connecting.
        RetryPolicy::BeforeConnectOnly
    } else {
        RetryPolicy::Disabled
    };
    let health = HealthPreview {
        provenance: "unverified_offline_import",
        observation: preview_health(health.as_deref(), &configuration, &platform_revision, now),
    };
    let canonical = serde_json::to_vec(&configuration).map_err(PreviewError::InvalidJson)?;
    let mut hash = Sha256::new();
    hash.update(b"rentnerproxy-load-balancer-pool-v1\n");
    hash.update(canonical);
    let mut pool_fingerprint = String::with_capacity(71);
    pool_fingerprint.push_str("sha256:");
    for byte in hash.finalize() {
        write!(pool_fingerprint, "{byte:02x}").expect("writing to a String cannot fail");
    }
    let passive_failure_statuses = configuration
        .pool
        .passive_health_enabled()
        .then_some([502, 503, 504]);
    Ok(PoolPreview {
        platform_revision,
        pool_fingerprint,
        configuration,
        retry_policy,
        passive_failure_statuses,
        health,
    })
}

fn valid_revision(value: &str) -> bool {
    value.strip_prefix("sha256:").is_some_and(|digest| {
        digest.len() == 64
            && digest
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// The Platform editor uses these recommendations only when a user enables the corresponding blocks.
pub use pool::{Failover, failover_defaults};
