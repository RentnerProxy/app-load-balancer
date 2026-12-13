mod broker;

use std::{
    env,
    fs::File,
    io::{self, Read},
};

use rentnerproxy_app_runtime::{
    ApiRequest, App, AppIdentity, AppProblem, AppServer, BOOTSTRAP_FD_VARIABLE, Bootstrap,
    BoxError, Capability, PlatformClient, Readiness, UiBridge,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::signal::unix::{SignalKind, signal};

use crate::pool::canonical_uuid;
use broker::PoolReader;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct HostSelector {
    pub(crate) host_id: String,
}

struct PoolApp(PoolReader);

impl App for PoolApp {
    async fn call(&self, request: ApiRequest) -> Result<Value, AppProblem> {
        if request.operation_id() != "get-host-pool" {
            return Err(AppProblem::not_found());
        }
        let selector: HostSelector = request.payload_as()?;
        if !canonical_uuid(&selector.host_id) {
            return Err(AppProblem::invalid_request("Invalid proxy host"));
        }
        Ok(self
            .0
            .read(&selector.host_id)
            .await?
            .unwrap_or_else(|| json!({"state":"unsupported"})))
    }
}

/// Serve the installed app until the manager stops this generation.
///
/// # Errors
///
/// Returns an error if startup verification, socket setup or serving fails.
pub async fn run() -> Result<(), BoxError> {
    let (bootstrap, broker) = read_bootstrap()?;
    let platform = PlatformClient::from_bootstrap(&bootstrap)?;
    platform
        .verify_context(
            &bootstrap,
            &[Capability::new("proxy.hosts.read.v1", "proxyHosts")],
        )
        .await?;
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    AppServer::bind(&bootstrap, Readiness::new(), PoolApp(broker))?
        .body_limit(256)
        .serve(async move {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = interrupt.recv() => {}
            }
        })
        .await?;
    Ok(())
}

fn read_bootstrap() -> Result<(Bootstrap, PoolReader), BoxError> {
    let source: Box<dyn Read> = match env::var(BOOTSTRAP_FD_VARIABLE).as_deref() {
        Ok("0") => Box::new(io::stdin().lock()),
        Err(env::VarError::NotPresent) if env::args_os().skip(1).eq(["serve"]) => {
            Box::new(File::open("/dev/fd/3")?)
        }
        _ => return Err(io::Error::other("Missing bootstrap").into()),
    };
    let mut bytes = Vec::new();
    let result = (|| {
        source.take(4097).read_to_end(&mut bytes)?;
        let identity = AppIdentity::new(
            "rentnerproxy.load-balancer",
            "rentnerproxy-linux-v1",
            UiBridge::Declared,
        );
        let bootstrap = Bootstrap::parse(&bytes, &identity)?;
        let reader = PoolReader::new(&bootstrap, &bytes)?;
        Ok((bootstrap, reader))
    })();
    bytes.fill(0);
    result
}
