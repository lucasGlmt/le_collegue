use crate::Error;

/// The version of this client. The app and the server are released together, with the same
/// number.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Whether a client can use a server. Their versions are like `1.4.2`: only those that start
/// with the same number understand each other.
///
/// # Errors
///
/// [`Error::Incompatible`].
pub(crate) fn check(client: &str, server: &str) -> Result<(), Error> {
    let incompatible = |is_older| Error::Incompatible {
        server: server.into(),
        is_older,
    };
    match (parse(client), parse(server)) {
        (Some(client), Some(server)) if client.0 == server.0 => Ok(()),
        (Some(client), Some(server)) => Err(incompatible(server.0 < client.0)),
        // It is not written as those of today.
        _ => Err(incompatible(false)),
    }
}

/// Whether a server that can be used lacks what later versions brought, such as this one.
pub fn is_outdated(server: &str) -> bool {
    is_older(server, VERSION)
}

/// Fixes, which only change the last number, bring nothing that a client relies on.
pub(crate) fn is_older(server: &str, client: &str) -> bool {
    matches!((parse(server), parse(client)), (Some(server), Some(client)) if server < client)
}

/// All numbers of a stable version, such as `1.4.2`.
pub(crate) fn numbers(version: &str) -> Option<[u64; 3]> {
    let is_plain = |c: char| c.is_ascii_digit() || c == '.';
    let numbers = version.split('.').map(|number| number.parse().ok());
    let numbers: Vec<u64> = numbers.collect::<Option<_>>()?;
    numbers
        .try_into()
        .ok()
        .filter(|_| version.chars().all(is_plain))
}

/// The two first numbers.
fn parse(version: &str) -> Option<(u64, u64)> {
    let mut numbers = version.split('.').map(|number| number.parse().ok());
    Some((numbers.next()??, numbers.next()??))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_number_must_be_the_same() {
        for server in ["1.4.2", "1.0.0", "1.12.0", "1.4.2-beta.1"] {
            assert_eq!(check("1.4.2", server), Ok(()), "{server}");
        }
        for (server, expected) in [("0.9.0", true), ("2.0.0", false), ("?", false)] {
            let Err(Error::Incompatible { is_older, .. }) = check("1.4.2", server) else {
                panic!("{server}");
            };
            assert_eq!(is_older, expected, "{server}");
        }
    }

    #[test]
    fn older_servers_lack_something() {
        assert!(is_older("1.3.9", "1.4.0"));
        assert!(is_older("1.9.0", "1.10.0"));
        for server in ["1.4.0", "1.4.7", "1.5.0"] {
            assert!(!is_older(server, "1.4.2"), "{server}");
        }
    }
}
