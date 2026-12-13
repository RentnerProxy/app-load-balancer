use std::process::ExitCode;

#[cfg(unix)]
#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    if rentnerproxy_app_load_balancer::run().await.is_err() {
        eprintln!("Load Balancer could not serve its app socket.");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[cfg(not(unix))]
fn main() -> ExitCode {
    eprintln!("The installable app requires Unix sockets.");
    ExitCode::FAILURE
}
