use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use engine::BoxError;

const TIMEOUT: Duration = Duration::from_secs(3);

/// Checks that the API listening where the settings say answers. Meant for
/// containers, whose image has no other program to do it.
///
/// # Errors
///
/// If `API_ADDRESS` is invalid, or the API does not answer well.
pub fn check_health() -> Result<(), BoxError> {
    let address = std::env::var("API_ADDRESS")
        .ok()
        .filter(|address| !address.is_empty())
        .unwrap_or_else(|| "127.0.0.1:3000".into());
    check(server::connect_address(&address)?)
}

fn check(address: SocketAddr) -> Result<(), BoxError> {
    let mut stream = TcpStream::connect_timeout(&address, TIMEOUT)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    write!(stream, "GET /health HTTP/1.0\r\nHost: localhost\r\n\r\n")?;

    // Such as `HTTP/1.0 204`.
    let mut status = [0; 12];
    stream.read_exact(&mut status)?;
    if status[8..].starts_with(b" 2") {
        Ok(())
    } else {
        let status = String::from_utf8_lossy(&status);
        Err(format!("{address} answered {status}").into())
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
                // At once: the client leaves as soon as it knows the status.
                let answer = format!("{answer}\r\n\r\n");
                stream.write_all(answer.as_bytes()).unwrap();
            });
            assert_eq!(check(address).is_ok(), is_healthy, "{answer}");
            server.join().unwrap();
        }
    }
}
