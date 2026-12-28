use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use futures_util::stream::{self, StreamExt};
use piron_relay_proto::Sealed;
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::Mutex;
use uuid::Uuid;
use web_push_native::Auth;
use web_push_native::p256::PublicKey;

use piron_json_file as json_file;

use crate::store;

const TTL_SECS: u64 = 24 * 3600;
const CONTACT: &str = "https://github.com/iyazerski/piron";
const VAPID_LIFETIME_SECS: u64 = 12 * 3600;
const PUSH_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_CONCURRENT_PUSHES: usize = 8;
const AUTH_SECRET_LEN: usize = 16;

#[derive(Clone, Serialize, Deserialize)]
pub struct Subscription {
    pub endpoint: String,
    pub keys: SubscriptionKeys,
    #[serde(default)]
    pub phones: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<Uuid>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SubscriptionKeys {
    pub p256dh: String,
    pub auth: String,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Payload {
    Test {
        title: String,
        body: String,
    },
    Notice {
        machine: String,
        mac: Option<String>,
        sealed: Sealed,
    },
}

pub struct Push {
    vapid: EcdsaKeyPair,
    rng: SystemRandom,
    http: reqwest::Client,
    store: PathBuf,
    subscriptions: Mutex<Vec<Subscription>>,
}

impl Push {
    pub fn open(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        let rng = SystemRandom::new();
        let key_file = dir.join("vapid.pk8");
        let pkcs8 = match std::fs::read(&key_file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let doc = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng)
                    .map_err(|_| anyhow!("generating the VAPID key"))?;
                json_file::save_bytes(&key_file, doc.as_ref())?;
                doc.as_ref().to_vec()
            }
            Err(e) => return Err(e).with_context(|| format!("reading {}", key_file.display())),
        };
        let vapid = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &pkcs8, &rng)
            .map_err(|e| anyhow!("bad VAPID key in {}: {e}", key_file.display()))?;
        let store = dir.join("subscriptions.json");
        let subscriptions = json_file::load(&store)?.unwrap_or_default();
        // The scratch image has no system roots; reqwest also leaves provider selection to us.
        #[expect(
            deprecated,
            reason = "relay builds statically for musl with ring to avoid aws-lc-sys"
        )]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let roots = webpki_root_certs::TLS_SERVER_ROOT_CERTS
            .iter()
            .map(|cert| reqwest::Certificate::from_der(cert))
            .collect::<reqwest::Result<Vec<_>>>()?;
        let http = reqwest::Client::builder()
            .timeout(PUSH_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .tls_certs_only(roots)
            .build()?;
        Ok(Self {
            vapid,
            rng,
            http,
            store,
            subscriptions: Mutex::new(subscriptions),
        })
    }

    pub fn public_key(&self) -> String {
        B64.encode(self.vapid.public_key().as_ref())
    }

    pub async fn subscribe(&self, user: Uuid, mut subscription: Subscription) -> Result<()> {
        parse_endpoint(&subscription.endpoint)?;
        decode_keys(&subscription.keys)?;
        subscription.user = Some(user);
        self.update(|subs| {
            subs.retain(|s| s.endpoint != subscription.endpoint);
            subs.push(subscription);
        })
        .await
    }

    pub async fn unsubscribe(&self, user: Uuid, endpoint: &str) -> Result<()> {
        self.update(|subs| {
            subs.retain(|s| !(s.endpoint == endpoint && s.user.is_none_or(|u| u == user)));
        })
        .await
    }

    async fn remove_expired(&self, endpoint: &str) -> Result<()> {
        self.update(|subs| subs.retain(|s| s.endpoint != endpoint))
            .await
    }

    /// Publish subscription changes only after saving their copy succeeds.
    async fn update(&self, change: impl FnOnce(&mut Vec<Subscription>)) -> Result<()> {
        let mut subs = self.subscriptions.lock().await;
        let mut next = subs.clone();
        change(&mut next);
        store::save(&self.store, &next)?;
        *subs = next;
        Ok(())
    }

    pub async fn send_to(&self, user: Uuid, endpoint: &str, payload: &Payload) -> Result<()> {
        let sub = self
            .subscriptions
            .lock()
            .await
            .iter()
            .find(|s| s.endpoint == endpoint && s.user.is_none_or(|u| u == user))
            .cloned()
            .context("this browser isn't subscribed")?;
        self.deliver(&sub, payload).await
    }

    pub async fn broadcast(&self, payload: impl Fn(&Subscription) -> Option<Payload>) {
        let deliveries: Vec<(Subscription, Payload)> = self
            .subscriptions
            .lock()
            .await
            .iter()
            .filter_map(|sub| payload(sub).map(|p| (sub.clone(), p)))
            .collect();
        stream::iter(deliveries)
            .for_each_concurrent(MAX_CONCURRENT_PUSHES, |(sub, payload)| async move {
                if let Err(e) = self.deliver(&sub, &payload).await {
                    eprintln!("push to {}: {e:#}", short_endpoint(&sub.endpoint));
                }
            })
            .await;
    }

    async fn deliver(&self, sub: &Subscription, payload: &Payload) -> Result<()> {
        let (ua_public, auth) = decode_keys(&sub.keys)?;
        let url = parse_endpoint(&sub.endpoint)?;
        let request = web_push_native::WebPushBuilder::new(url.as_str().parse()?, ua_public, auth)
            .with_valid_duration(Duration::from_secs(TTL_SECS))
            .build(serde_json::to_vec(payload)?)?;
        let (parts, body) = request.into_parts();
        // VAPID's audience must include a non-default endpoint port.
        let auth = self.vapid_header(&url.origin().ascii_serialization())?;
        let mut response = self
            .http
            .post(url)
            .header("Authorization", auth)
            .headers(parts.headers)
            .header("Urgency", "high")
            .body(body)
            .send()
            .await
            .map_err(reqwest::Error::without_url)?;
        let status = response.status();
        if status.is_success() {
            return Ok(());
        }
        if status == reqwest::StatusCode::NOT_FOUND || status == reqwest::StatusCode::GONE {
            self.remove_expired(&sub.endpoint).await?;
            bail!("subscription expired ({status}); removed it");
        }
        // The first chunk holds the reason, and an endless answer can't fill memory.
        let chunk = response.chunk().await.ok().flatten().unwrap_or_default();
        let reason = String::from_utf8_lossy(&chunk);
        bail!("push service answered {status}: {}", reason.trim())
    }

    fn vapid_header(&self, audience: &str) -> Result<String> {
        let exp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() + VAPID_LIFETIME_SECS;
        let header = B64.encode(br#"{"typ":"JWT","alg":"ES256"}"#);
        let claims = B64.encode(serde_json::to_vec(
            &json!({ "aud": audience, "exp": exp, "sub": CONTACT }),
        )?);
        let signing_input = format!("{header}.{claims}");
        let signature = self
            .vapid
            .sign(&self.rng, signing_input.as_bytes())
            .map_err(|_| anyhow!("signing the VAPID token"))?;
        Ok(format!(
            "vapid t={signing_input}.{}, k={}",
            B64.encode(signature.as_ref()),
            self.public_key()
        ))
    }
}

fn parse_endpoint(endpoint: &str) -> Result<reqwest::Url> {
    let url = reqwest::Url::parse(endpoint).context("bad push endpoint")?;
    if url.scheme() != "https" || url.host_str().is_none() {
        bail!("push endpoint must be an https URL");
    }
    Ok(url)
}

fn decode_keys(keys: &SubscriptionKeys) -> Result<(PublicKey, Auth)> {
    // Browsers send unpadded base64url; tolerate padding anyway.
    let decode = |s: &str| B64.decode(s.trim_end_matches('='));
    let public = PublicKey::from_sec1_bytes(&decode(&keys.p256dh).context("bad p256dh key")?)
        .context("bad p256dh key")?;
    let auth: Auth = decode(&keys.auth)
        .context("bad auth secret")?
        .try_into()
        .map_err(|_| anyhow!("the auth secret isn't {AUTH_SECRET_LEN} bytes"))?;
    Ok((public, auth))
}

/// The push service's host, for log lines (the full endpoint is a secret).
fn short_endpoint(endpoint: &str) -> String {
    reqwest::Url::parse(endpoint)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_else(|| "push service".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn vapid_tokens_verify_with_the_public_key() {
        let dir = tempfile::tempdir().unwrap();
        let push = Push::open(dir.path()).unwrap();
        let header = push.vapid_header("https://fcm.googleapis.com").unwrap();
        let token = header
            .strip_prefix("vapid t=")
            .and_then(|r| r.split(", k=").next())
            .unwrap();
        let (input, signature) = token.rsplit_once('.').unwrap();
        let public = B64.decode(push.public_key()).unwrap();
        ring::signature::UnparsedPublicKey::new(&ring::signature::ECDSA_P256_SHA256_FIXED, public)
            .verify(input.as_bytes(), &B64.decode(signature).unwrap())
            .unwrap();
        let claims: Value =
            serde_json::from_slice(&B64.decode(input.split('.').nth(1).unwrap()).unwrap()).unwrap();
        assert_eq!(claims["aud"], "https://fcm.googleapis.com");
        assert_eq!(
            Push::open(dir.path()).unwrap().public_key(),
            push.public_key()
        );
    }

    #[tokio::test]
    async fn push_requires_https_and_keeps_endpoints_out_of_transport_errors() {
        let dir = tempfile::tempdir().unwrap();
        let mut push = Push::open(dir.path()).unwrap();
        push.http = reqwest::Client::builder().no_proxy().build().unwrap();
        let keys = SubscriptionKeys {
            p256dh: push.public_key(),
            auth: B64.encode([7u8; AUTH_SECRET_LEN]),
        };
        let user = Uuid::new_v4();
        for bad in ["http://127.0.0.1:8080/push", "not a url", "https://"] {
            let sub = Subscription {
                endpoint: bad.into(),
                keys: keys.clone(),
                phones: Vec::new(),
                user: None,
            };
            assert!(push.subscribe(user, sub).await.is_err(), "accepted {bad:?}");
        }

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("https://{}/private-path", listener.local_addr().unwrap());
        let good = Subscription {
            endpoint: endpoint.clone(),
            keys,
            phones: Vec::new(),
            user: None,
        };
        push.subscribe(user, good).await.unwrap();
        tokio::spawn(async move { drop(listener.accept().await.unwrap()) });
        let payload = Payload::Test {
            title: "Test".into(),
            body: String::new(),
        };
        let error = push.send_to(user, &endpoint, &payload).await.unwrap_err();
        assert!(error.is::<reqwest::Error>());
        assert!(!format!("{error:#}").contains("private-path"));
    }
}
