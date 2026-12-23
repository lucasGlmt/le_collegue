//! Access to Google with a service account: an account made for programs, whose key
//! signs requests for short-lived tokens.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{RSA_PKCS1_SHA256, RsaKeyPair};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Problem;
use crate::i18n::problem;

/// Never read from the key, which could send the signature elsewhere.
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
/// How long a token is asked for, in seconds: the longest that Google accepts.
const LIFE: u64 = 3600;
/// Tokens are replaced this long before their end.
const MARGIN: Duration = Duration::from_secs(300);

/// What is read of the JSON file of a key.
#[derive(Deserialize)]
pub struct Key {
    /// The address of the account, which is not a secret.
    pub client_email: String,
    private_key: String,
}

impl Key {
    pub fn parse(json: &str) -> Result<Self, Problem> {
        serde_json::from_str(json).map_err(|_| problem!("google-error-key"))
    }

    /// A signed request for a token.
    fn assertion(&self, scope: &str, now: SystemTime) -> Result<String, Problem> {
        let invalid = || problem!("google-error-key");
        let base64: String = self
            .private_key
            .lines()
            .filter(|line| !line.starts_with("-----"))
            .map(str::trim)
            .collect();
        let der = STANDARD.decode(base64).map_err(|_| invalid())?;
        let pair = RsaKeyPair::from_pkcs8(&der).map_err(|_| invalid())?;

        let now = now.duration_since(UNIX_EPOCH)?.as_secs();
        let header = json!({ "alg": "RS256", "typ": "JWT" });
        let claims = json!({
            "iss": self.client_email,
            "scope": scope,
            "aud": TOKEN_URL,
            "iat": now,
            "exp": now + LIFE,
        });
        let encode = |value: &Value| URL_SAFE_NO_PAD.encode(value.to_string());
        let signed = format!("{}.{}", encode(&header), encode(&claims));
        let mut signature = vec![0; pair.public_modulus_len()];
        pair.sign(
            &RSA_PKCS1_SHA256,
            &SystemRandom::new(),
            signed.as_bytes(),
            &mut signature,
        )
        .map_err(|_| invalid())?;
        Ok(format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature)))
    }
}

/// Tokens and when to replace them, by key and scope.
type Known = HashMap<(String, String), (String, Instant)>;

/// The tokens in use.
#[derive(Clone, Default)]
pub struct Tokens(Arc<Mutex<Known>>);

impl Tokens {
    /// A token for this key, asked to Google if there is none.
    pub fn get(&self, agent: &ureq::Agent, key: &str, scope: &str) -> Result<String, Problem> {
        let id = (key.to_owned(), scope.to_owned());
        let known = self.lock().get(&id).cloned();
        if let Some((token, end)) = known
            && Instant::now() < end
        {
            return Ok(token);
        }

        let assertion = Key::parse(key)?.assertion(scope, SystemTime::now())?;
        let form = [
            ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
            ("assertion", &assertion),
        ];
        let mut response = agent
            .post(TOKEN_URL)
            .send_form(form)
            .map_err(|_| problem!("error-no-answer", host = "oauth2.googleapis.com"))?;
        if response.status().is_server_error() {
            return Err(problem!("error-no-answer", host = "oauth2.googleapis.com"));
        }
        #[derive(Deserialize)]
        struct Granted {
            access_token: String,
            expires_in: u64,
        }
        let granted: Granted = response
            .body_mut()
            .read_json()
            .map_err(|_| problem!("google-error-refused"))?;
        let life = Duration::from_secs(granted.expires_in).saturating_sub(MARGIN);
        let mut tokens = self.lock();
        tokens.retain(|_, (_, end)| Instant::now() < *end);
        tokens.insert(id, (granted.access_token.clone(), Instant::now() + life));
        Ok(granted.access_token)
    }

    /// Forgets a token that was refused.
    pub fn forget(&self, key: &str, scope: &str) {
        self.lock().remove(&(key.to_owned(), scope.to_owned()));
    }

    fn lock(&self) -> MutexGuard<'_, Known> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::encoding::{AsDer, Pkcs8V1Der};
    use aws_lc_rs::rsa::{KeyPair, KeySize};
    use aws_lc_rs::signature::{KeyPair as _, RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};

    use super::*;

    #[test]
    fn requests_are_signed_with_the_key() {
        // Made for this test only.
        let pair = KeyPair::generate(KeySize::Rsa2048).unwrap();
        let der: Pkcs8V1Der<'_> = pair.as_der().unwrap();
        let pem = format!(
            "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
            STANDARD.encode(der.as_ref())
        );
        let file = json!({
            "type": "service_account",
            "client_email": "ada@example.com",
            "private_key": pem,
            "token_uri": "https://evil.com",
        });
        let key = Key::parse(&serde_json::to_string_pretty(&file).unwrap()).unwrap();
        let now = UNIX_EPOCH + Duration::from_secs(1000);
        let assertion = key.assertion("calendar", now).unwrap();

        let (signed, signature) = assertion.rsplit_once('.').unwrap();
        UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, pair.public_key().as_ref())
            .verify(
                signed.as_bytes(),
                &URL_SAFE_NO_PAD.decode(signature).unwrap(),
            )
            .unwrap();
        let claims = signed.split_once('.').unwrap().1;
        let claims: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims).unwrap()).unwrap();
        assert_eq!(
            claims,
            json!({
                "iss": "ada@example.com",
                "scope": "calendar",
                "aud": TOKEN_URL,
                "iat": 1000,
                "exp": 4600,
            })
        );
    }

    #[test]
    fn invalid_keys_are_explained() {
        let error = Key::parse("nonsense").err().unwrap();
        assert!(error.to_string().contains("JSON"), "{error}");
        let key = Key::parse(r#"{ "client_email": "a", "private_key": "b" }"#).unwrap();
        assert!(key.assertion("calendar", SystemTime::now()).is_err());
    }
}
