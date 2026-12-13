#![cfg(unix)]

use std::{convert::Infallible, env, path::PathBuf, process::Stdio, time::Duration};

use http_body_util::{BodyExt, Full};
use hyper::{
    Method, Request, Response, StatusCode,
    body::Bytes,
    client::conn::http1,
    header::{AUTHORIZATION, CONTENT_TYPE},
    server,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::{
    io::AsyncWriteExt,
    net::{UnixListener, UnixStream},
    process::{Child, Command},
    time::{sleep, timeout},
};

const HOST: &str = "550e8400-e29b-41d4-a716-446655440000";
const FOREIGN: &str = "550e8400-e29b-41d4-a716-446655440001";
const INSTALLATION: &str = "load-balancer-test";
const APP_AUTH: &str = "Bearer synthetic-app-access-000000000000";
const CORE_AUTH: &str = "Bearer synthetic-core-access-00000000000";
const READ: &str = "/app/v1/api/get-host-pool";
const BROKER: &str = "/platform/v1/proxy-hosts/upstream";
const WAIT: Duration = Duration::from_secs(8);

struct Fixture {
    _directory: TempDir,
    app: PathBuf,
    core: UnixListener,
    _child: Child,
}

impl Fixture {
    async fn start(inherited: bool) -> Self {
        let directory = tempfile::Builder::new()
            .prefix("pool-")
            .tempdir_in("/tmp")
            .unwrap();
        let app = directory.path().join("app.sock");
        let socket = directory.path().join("core.sock");
        let core = UnixListener::bind(&socket).unwrap();
        let context = json!({
            "appId":"rentnerproxy.load-balancer","installationId":INSTALLATION,"generation":7,
            "runtimeProfile":"rentnerproxy-linux-v1",
            "versions":{"appProtocol":"1.1.0","platformApi":"1.3.0","uiBridge":"1.3.0"},
            "capabilities":[{"id":"proxy.hosts.read.v1","scope":"proxyHosts"}],
        });
        let mut descriptor = context.clone();
        descriptor.as_object_mut().unwrap().remove("capabilities");
        descriptor["formatVersion"] = json!(1);
        descriptor["appSocket"] = json!(app);
        descriptor["coreSocket"] = json!(socket);
        descriptor["appCredential"] = json!(APP_AUTH.trim_start_matches("Bearer "));
        descriptor["coreCredential"] = json!(CORE_AUTH.trim_start_matches("Bearer "));
        let binary =
            env::var_os("APP_POOL_EXECUTABLE").unwrap_or_else(|| env!("CARGO_BIN_EXE_app").into());
        let fd = rentnerproxy_app_runtime::BOOTSTRAP_FD_VARIABLE;
        let mut command = if inherited {
            let mut command = Command::new("sh");
            command
                .args(["-c", r#"exec 3<&0; exec "$1" serve"#, "pool-fixture"])
                .arg(binary)
                .env_remove(fd);
            command
        } else {
            let mut command = Command::new(binary);
            command.env(fd, "0");
            command
        };
        let mut child = command
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin
            .write_all(descriptor.to_string().as_bytes())
            .await
            .unwrap();
        drop(stdin);

        let fixture = Self {
            _directory: directory,
            app,
            core,
            _child: child,
        };
        timeout(
            WAIT,
            fixture.reply("/platform/v1/context", None, StatusCode::OK, context),
        )
        .await
        .expect("app must verify the Platform context");
        timeout(WAIT, async {
            while UnixStream::connect(&fixture.app).await.is_err() {
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("app must bind its socket after verification");
        fixture
    }

    async fn reply(&self, path: &str, body: Option<Value>, status: StatusCode, reply: Value) {
        let (stream, _) = self.core.accept().await.unwrap();
        let service = service_fn(|request: Request<hyper::body::Incoming>| {
            let reply = reply.clone();
            let body = body.as_ref();
            async move {
                assert_eq!(request.uri(), path);
                assert_eq!(request.headers()[AUTHORIZATION], CORE_AUTH);
                assert_eq!(request.headers()["x-app-installation"], INSTALLATION);
                assert_eq!(request.headers()["x-app-generation"], "7");
                assert_eq!(
                    request.method(),
                    if body.is_some() {
                        Method::POST
                    } else {
                        Method::GET
                    }
                );
                let bytes = request.into_body().collect().await.unwrap().to_bytes();
                if let Some(body) = body {
                    assert_eq!(&serde_json::from_slice::<Value>(&bytes).unwrap(), body);
                } else {
                    assert!(bytes.is_empty());
                }
                Ok::<_, Infallible>(
                    Response::builder()
                        .status(status)
                        .header(CONTENT_TYPE, "application/json")
                        .header("connection", "close")
                        .body(Full::new(Bytes::from(reply.to_string())))
                        .unwrap(),
                )
            }
        });
        let _ = server::conn::http1::Builder::new()
            .serve_connection(TokioIo::new(stream), service)
            .await;
    }

    async fn request(
        &self,
        path: &str,
        payload: Option<Value>,
        generation: &str,
    ) -> (StatusCode, Value) {
        let (mut client, connection) =
            http1::handshake(TokioIo::new(UnixStream::connect(&self.app).await.unwrap()))
                .await
                .unwrap();
        let connection = tokio::spawn(connection);
        let request = Request::builder()
            .uri(path)
            .method(if payload.is_some() {
                Method::POST
            } else {
                Method::GET
            })
            .header("host", "localhost")
            .header(AUTHORIZATION, APP_AUTH)
            .header("x-app-installation", INSTALLATION)
            .header("x-app-generation", generation)
            .header("idempotency-key", "synthetic-pool-read")
            .header(CONTENT_TYPE, "application/json")
            .body(Full::new(payload.map_or_else(Bytes::new, |value| {
                Bytes::from(value.to_string())
            })))
            .unwrap();
        let response = client.send_request(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        connection.abort();
        (status, serde_json::from_slice(&bytes).unwrap())
    }

    async fn read(&self, status: StatusCode, response: Value) -> (StatusCode, Value) {
        let request = self.request(READ, Some(json!({"hostId":HOST})), "7");
        let broker = self.reply(BROKER, Some(json!({"hostId":HOST})), status, response);
        timeout(WAIT, async { tokio::join!(request, broker).0 })
            .await
            .unwrap()
    }
}

fn snapshot(host: &str) -> Value {
    json!({"hostId":host,"enabled":true,"revision":"a".repeat(64),
        "upstream":{"scheme":"https","targets":[{"address":"primary.test","port":443},
            {"address":"standby.test","port":8443}],"pool":{"policy":"first","activeHealth":false,"passiveHealth":true,"retries":true}}})
}

#[tokio::test]
async fn verifies_bootstrap_and_projects_only_the_exact_pool() {
    for inherited in [false, true] {
        let fixture = Fixture::start(inherited).await;
        let (status, body) = timeout(WAIT, fixture.request("/app/v1/ready", None, "7"))
            .await
            .unwrap();
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["ready"], true);
        assert!(
            body.get("providers")
                .is_none_or(|value| value == &json!([]))
        );
        let (status, body) = fixture.read(StatusCode::OK, snapshot(HOST)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["state"], "pool");
        assert_eq!(body["hostId"], HOST);
        assert_eq!(
            body["members"],
            json!([{"host":"primary.test","port":443},{"host":"standby.test","port":8443}])
        );
        assert_eq!(body["activeHealth"], false);
        assert_eq!(body["passiveHealth"], true);
        assert_eq!(body["retries"], true);
        assert!(body.get("revision").is_none());
    }
}

#[tokio::test]
async fn fails_closed_on_incompatible_or_unauthorized_evidence() {
    let fixture = Fixture::start(false).await;
    let mut legacy = snapshot(HOST);
    legacy["upstream"]["pool"]["failover"] = json!({"active":{"path":"/health?token=synthetic"}});
    for (status, payload) in [
        (StatusCode::NOT_FOUND, json!({})),
        (StatusCode::OK, legacy),
        (StatusCode::OK, snapshot(FOREIGN)),
    ] {
        let (status, body) = fixture.read(status, payload).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, json!({"state":"unsupported"}));
    }
    let mut no_pool = snapshot(HOST);
    no_pool["upstream"]["pool"] = Value::Null;
    no_pool["upstream"]["targets"]
        .as_array_mut()
        .unwrap()
        .truncate(1);
    assert_eq!(
        fixture.read(StatusCode::OK, no_pool).await.1,
        json!({"state":"no_pool","hostId":HOST})
    );
    let (status, body) = fixture
        .read(
            StatusCode::FORBIDDEN,
            json!({"detail":"synthetic private data"}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(!body.to_string().contains("synthetic private data"));

    for (generation, payload) in [
        ("6", json!({"hostId":HOST})),
        ("7", json!({"hostId":HOST,"scope":"all"})),
    ] {
        let (status, _) = timeout(WAIT, fixture.request(READ, Some(payload), generation))
            .await
            .unwrap();
        assert!(status.is_client_error());
    }
    let (status, _) = timeout(
        WAIT,
        fixture.request("/app/v1/api/write-pool", Some(json!({"hostId":HOST})), "7"),
    )
    .await
    .unwrap();
    assert_eq!(status, StatusCode::NOT_FOUND);
}
