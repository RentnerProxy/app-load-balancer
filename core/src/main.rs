use std::{
    io::{self, Read, Write},
    process::ExitCode,
};

use rentnerproxy_app_load_balancer::{MAX_INPUT_BYTES, preview_json};
use time::OffsetDateTime;

fn main() -> ExitCode {
    if std::env::args_os().len() != 1 {
        eprintln!("Usage: rentnerproxy-app-load-balancer < pool-import.json");
        return ExitCode::FAILURE;
    }
    let mut input = Vec::new();
    if io::stdin()
        .lock()
        .take((MAX_INPUT_BYTES + 1) as u64)
        .read_to_end(&mut input)
        .is_err()
    {
        eprintln!("Could not read the pool import");
        return ExitCode::FAILURE;
    }
    let preview = match preview_json(&input, OffsetDateTime::now_utc()) {
        Ok(preview) => preview,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let mut output = io::stdout().lock();
    if serde_json::to_writer(&mut output, &preview).is_err() || output.write_all(b"\n").is_err() {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
