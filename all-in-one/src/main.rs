//! Runs the API and the administration app in a single program, for containers:
//! if one fails, both stop, and the container can be restarted.
//!
//! With the argument `health`, checks instead that they both answer.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::process::ExitCode;
use std::time::Duration;

use engine::BoxError;

const HEALTH_TIMEOUT: Duration = Duration::from_secs(3);

#[tokio::main]
async fn main() -> ExitCode {
    let result = match std::env::args().nth(1).as_deref() {
        None => run().await,
        Some("health") => check_health(),
        Some(other) => Err(format!("unknown argument: {other}").into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Error: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), BoxError> {
    server::load_env()?;
    tracing_subscriber::fmt().init();

    let api = api::Config::from_env()?;
    let admin = admin::Config::from_env()?;
    let admin = async { Ok(admin::serve(&admin).await?) };
    tokio::try_join!(api::serve(api), admin)?;
    Ok(())
}

fn check_health() -> Result<(), BoxError> {
    let config = admin::Config::from_env()?;
    let admin = server::connect_address(&config.address.to_string())?;
    check(config.api_address, "/health")?;
    check(admin, "/")
}

/// Fails unless the answer is a success.
fn check(address: SocketAddr, path: &str) -> Result<(), BoxError> {
    let mut stream = TcpStream::connect_timeout(&address, HEALTH_TIMEOUT)?;
    stream.set_read_timeout(Some(HEALTH_TIMEOUT))?;
    stream.set_write_timeout(Some(HEALTH_TIMEOUT))?;
    write!(stream, "GET {path} HTTP/1.0\r\nHost: localhost\r\n\r\n")?;

    // Such as `HTTP/1.0 204`.
    let mut status = [0; 12];
    stream.read_exact(&mut status)?;
    if status[8..].starts_with(b" 2") {
        Ok(())
    } else {
        let status = String::from_utf8_lossy(&status);
        Err(format!("{address}{path} answered {status}").into())
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::thread;

    use super::*;

    #[test]
    fn only_successes_are_healthy() {
        for (answer, is_healthy) in [
            ("HTTP/1.0 200 OK", true),
            ("HTTP/1.0 204 No Content", true),
            ("HTTP/1.0 503 Service Unavailable", false),
            ("", false),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let server = thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0; 256];
                let _ = stream.read(&mut request).unwrap();
                write!(stream, "{answer}\r\n\r\n").unwrap();
            });
            assert_eq!(check(address, "/").is_ok(), is_healthy, "{answer}");
            server.join().unwrap();
        }
    }
}
