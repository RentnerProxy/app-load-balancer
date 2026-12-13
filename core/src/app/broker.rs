use std::{borrow::Cow, io, path::PathBuf, time::Duration};

use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    Method, Request, StatusCode,
    body::Bytes,
    client::conn::http1,
    header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HOST, HeaderValue},
};
use hyper_util::rt::TokioIo;
use rentnerproxy_app_runtime::{AppProblem, Bootstrap, BoxError};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{net::UnixStream, task::JoinHandle, time::timeout};

use crate::host_pool::project;

const READ_PATH: &str = "/platform/v1/proxy-hosts/upstream";
const MAX_RESPONSE: usize = 32 * 1024;

pub(super) struct PoolReader {
    socket: PathBuf,
    authorization: HeaderValue,
    installation: HeaderValue,
    generation: HeaderValue,
}

impl PoolReader {
    pub(super) fn new(bootstrap: &Bootstrap, verified_bytes: &[u8]) -> Result<Self, BoxError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct CoreCredential<'a> {
            #[serde(borrow)]
            core_credential: Cow<'a, str>,
        }
        let proof: CoreCredential<'_> = serde_json::from_slice(verified_bytes)
            .map_err(|_| io::Error::other("Invalid bootstrap credential"))?;
        let mut bearer = format!("Bearer {}", proof.core_credential).into_bytes();
        let authorization = HeaderValue::from_bytes(&bearer);
        bearer.fill(0);
        let mut authorization = authorization?;
        authorization.set_sensitive(true);
        Ok(Self {
            socket: bootstrap.core_socket().to_owned(),
            authorization,
            installation: bootstrap.installation_id().parse()?,
            generation: bootstrap.generation().to_string().parse()?,
        })
    }

    pub(super) async fn read(&self, host_id: &str) -> Result<Option<Value>, AppProblem> {
        timeout(Duration::from_secs(3), self.exchange(host_id))
            .await
            .map_err(|_| unavailable())?
    }

    async fn exchange(&self, host_id: &str) -> Result<Option<Value>, AppProblem> {
        let request = Request::builder()
            .method(Method::POST)
            .uri(READ_PATH)
            .header(HOST, "localhost")
            .header(ACCEPT, "application/json")
            .header(CONTENT_TYPE, "application/json")
            .header(AUTHORIZATION, self.authorization.clone())
            .header("x-app-installation", self.installation.clone())
            .header("x-app-generation", self.generation.clone())
            .body(Full::new(Bytes::from(
                json!({"hostId":host_id}).to_string(),
            )))
            .map_err(|_| AppProblem::internal())?;
        let stream = UnixStream::connect(&self.socket)
            .await
            .map_err(|_| unavailable())?;
        let (mut client, connection) = http1::handshake(TokioIo::new(stream))
            .await
            .map_err(|_| unavailable())?;
        let _connection = Connection(tokio::spawn(async move {
            let _ = connection.await;
        }));
        let response = client
            .send_request(request)
            .await
            .map_err(|_| unavailable())?;
        match response.status() {
            StatusCode::NOT_FOUND => return Ok(None),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::PRECONDITION_FAILED => {
                return Err(AppProblem::new(
                    403,
                    "scopeDenied",
                    "Proxy host is unavailable",
                ));
            }
            StatusCode::OK => {}
            _ => return Err(unavailable()),
        }
        let mut types = response.headers().get_all(CONTENT_TYPE).iter();
        let json = types
            .next()
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next())
            .is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json"));
        if !json || types.next().is_some() {
            return Ok(None);
        }
        let bytes = Limited::new(response.into_body(), MAX_RESPONSE)
            .collect()
            .await
            .map_err(|_| unavailable())?;
        Ok(project(&bytes.to_bytes(), host_id))
    }
}

struct Connection(JoinHandle<()>);
impl Drop for Connection {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn unavailable() -> AppProblem {
    AppProblem::unavailable("Pool configuration is unavailable")
}
