//! One Web Push message: RFC 8291 encryption and RFC 8292 server identification.
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use reqwest::{Client, StatusCode, Url};
use ring::{
    aead,
    agreement::{ECDH_P256, EphemeralPrivateKey, UnparsedPublicKey, agree_ephemeral},
    hkdf,
    rand::{SecureRandom, SystemRandom},
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
};
use serde_json::{Value, json};
use std::time::Duration;

/// Every message has this length, so its size does not tell a decline from a film.
const PADDED: usize = 1024;
/// How long a push service keeps a message for a device that is offline.
const TTL: &str = "259200";

pub enum Outcome {
    Sent,
    /// The browser unsubscribed or was removed.
    Gone,
    /// Worth another try.
    Busy,
    Refused(u16),
}

#[derive(Debug)]
pub struct Broken;
impl From<ring::error::Unspecified> for Broken {
    fn from(_: ring::error::Unspecified) -> Self {
        Broken
    }
}

/// Browsers choose the address, so only the push services they use are ever contacted.
pub fn endpoint(raw: &str) -> Option<Url> {
    let url = Url::parse(raw).ok().filter(|_| raw.len() <= 2048)?;
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return None;
    }
    // Compiled out of release builds, like the metadata provider overrides.
    #[cfg(debug_assertions)]
    if std::env::var("HAMSTER_PUSH_URL")
        .is_ok_and(|mock| !mock.is_empty() && url.origin().ascii_serialization() == mock)
    {
        return Some(url);
    }
    let host = url.host_str()?;
    let known = host == "fcm.googleapis.com"
        || [
            ".push.services.mozilla.com",
            ".push.apple.com",
            ".notify.windows.com",
        ]
        .iter()
        .any(|suffix| host.ends_with(suffix));
    (url.scheme() == "https" && url.port().is_none() && known).then_some(url)
}

/// The browser's public key and shared secret, decoded.
pub fn keys(p256dh: &str, auth: &str) -> Option<([u8; 65], [u8; 16])> {
    let key: [u8; 65] = B64
        .decode(p256dh.trim_end_matches('='))
        .ok()?
        .try_into()
        .ok()?;
    let auth = B64
        .decode(auth.trim_end_matches('='))
        .ok()?
        .try_into()
        .ok()?;
    (key[0] == 4).then_some((key, auth))
}

pub fn new_identity() -> Result<String, Broken> {
    let key = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())?;
    Ok(B64.encode(key))
}

pub struct Identity {
    pair: EcdsaKeyPair,
    contact: String,
}

impl Identity {
    pub fn new(key: &str, contact: String) -> Option<Self> {
        let pair = EcdsaKeyPair::from_pkcs8(
            &ECDSA_P256_SHA256_FIXED_SIGNING,
            &B64.decode(key).ok()?,
            &SystemRandom::new(),
        )
        .ok()?;
        Some(Self { pair, contact })
    }
    /// What a browser needs to subscribe to this server and no other.
    pub fn public(&self) -> String {
        B64.encode(self.pair.public_key())
    }
    fn authorization(&self, url: &Url, now: i64) -> Result<String, Broken> {
        let claims =
            json!({"aud":url.origin().ascii_serialization(),"exp":now+12*3600,"sub":self.contact});
        let head = B64.encode(r#"{"typ":"JWT","alg":"ES256"}"#);
        let signed = format!("{head}.{}", B64.encode(claims.to_string()));
        let signature = self.pair.sign(&SystemRandom::new(), signed.as_bytes())?;
        Ok(format!(
            "vapid t={signed}.{}, k={}",
            B64.encode(signature),
            self.public()
        ))
    }
}

struct Length(usize);
impl hkdf::KeyType for Length {
    fn len(&self) -> usize {
        self.0
    }
}
fn derive<const N: usize>(salt: &[u8], secret: &[u8], info: &[&[u8]]) -> Result<[u8; N], Broken> {
    let mut out = [0; N];
    hkdf::Salt::new(hkdf::HKDF_SHA256, salt)
        .extract(secret)
        .expand(info, Length(N))?
        .fill(&mut out)?;
    Ok(out)
}

pub fn encrypt(message: &[u8], key: &[u8; 65], auth: &[u8; 16]) -> Result<Vec<u8>, Broken> {
    let random = SystemRandom::new();
    let private = EphemeralPrivateKey::generate(&ECDH_P256, &random)?;
    let public = private.compute_public_key()?;
    let mut salt = [0; 16];
    random.fill(&mut salt)?;
    let peer = UnparsedPublicKey::new(&ECDH_P256, key);
    let secret: [u8; 32] = agree_ephemeral(private, &peer, |shared| {
        derive(auth, shared, &[b"WebPush: info\0", key, public.as_ref()])
    })??;
    let content: [u8; 16] = derive(&salt, &secret, &[b"Content-Encoding: aes128gcm\0"])?;
    let nonce: [u8; 12] = derive(&salt, &secret, &[b"Content-Encoding: nonce\0"])?;
    let mut body = message.to_vec();
    if body.len() >= PADDED {
        return Err(Broken);
    }
    body.push(2);
    body.resize(PADDED, 0);
    let cipher = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &content)?);
    cipher.seal_in_place_append_tag(
        aead::Nonce::assume_unique_for_key(nonce),
        aead::Aad::empty(),
        &mut body,
    )?;
    let mut out = salt.to_vec();
    out.extend(4096u32.to_be_bytes());
    out.push(65);
    out.extend(public.as_ref());
    out.extend(body);
    Ok(out)
}

pub fn client() -> Result<Client, reqwest::Error> {
    Client::builder()
        .user_agent("Hamster/2")
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
}

pub struct Device {
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
}

/// `topic` replaces an earlier message that the device has not received yet.
pub async fn send(
    client: &Client,
    identity: &Identity,
    device: &Device,
    topic: &str,
    message: &Value,
) -> Outcome {
    let (Some(url), Some((key, auth))) = (
        endpoint(&device.endpoint),
        keys(&device.p256dh, &device.auth),
    ) else {
        return Outcome::Gone;
    };
    let now = chrono::Utc::now().timestamp();
    let (Ok(body), Ok(authorization)) = (
        encrypt(message.to_string().as_bytes(), &key, &auth),
        identity.authorization(&url, now),
    ) else {
        return Outcome::Gone;
    };
    let reply = client
        .post(url)
        .header("Authorization", authorization)
        .header("Content-Type", "application/octet-stream")
        .header("Content-Encoding", "aes128gcm")
        .header("TTL", TTL)
        .header("Topic", topic)
        .body(body)
        .send()
        .await;
    match reply.map(|r| r.status()) {
        Ok(status) if status.is_success() => Outcome::Sent,
        Ok(StatusCode::NOT_FOUND | StatusCode::GONE) => Outcome::Gone,
        Ok(StatusCode::TOO_MANY_REQUESTS) => Outcome::Busy,
        Ok(status) if status.is_server_error() => Outcome::Busy,
        Ok(status) => Outcome::Refused(status.as_u16()),
        Err(_) => Outcome::Busy,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Decrypt as a browser does, with the other half of the key agreement.
    #[test]
    fn a_browser_can_read_the_message() {
        let random = SystemRandom::new();
        let private = EphemeralPrivateKey::generate(&ECDH_P256, &random).unwrap();
        let public: [u8; 65] = private
            .compute_public_key()
            .unwrap()
            .as_ref()
            .try_into()
            .unwrap();
        let auth = [7; 16];
        let body = encrypt(b"{\"body\":\"hello\"}", &public, &auth).unwrap();
        assert_eq!(body.len(), 86 + PADDED + 16);
        let (salt, server) = (&body[..16], &body[21..86]);
        let peer = UnparsedPublicKey::new(&ECDH_P256, server);
        let secret: [u8; 32] = agree_ephemeral(private, &peer, |shared| {
            derive(&auth, shared, &[b"WebPush: info\0", &public, server])
        })
        .unwrap()
        .unwrap();
        let content: [u8; 16] = derive(salt, &secret, &[b"Content-Encoding: aes128gcm\0"]).unwrap();
        let nonce: [u8; 12] = derive(salt, &secret, &[b"Content-Encoding: nonce\0"]).unwrap();
        let key =
            aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &content).unwrap());
        let mut sealed = body[86..].to_vec();
        let plain = key
            .open_in_place(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::empty(),
                &mut sealed,
            )
            .unwrap();
        assert!(plain.starts_with(b"{\"body\":\"hello\"}\x02\0"));
        assert!(encrypt(&[b'a'; PADDED], &public, &auth).is_err());
    }

    #[test]
    fn only_known_push_services_are_contacted() {
        for url in [
            "https://fcm.googleapis.com/fcm/send/abc",
            "https://updates.push.services.mozilla.com/wpush/v2/abc",
            "https://web.push.apple.com/abc",
            "https://wns2-par02p.notify.windows.com/w/?token=abc",
        ] {
            assert!(endpoint(url).is_some(), "{url}");
        }
        for url in [
            "http://fcm.googleapis.com/fcm/send/abc",
            "https://fcm.googleapis.com:8443/abc",
            "https://user@fcm.googleapis.com/abc",
            "https://fcm.googleapis.com.example.test/abc",
            "https://evilpush.apple.com/abc",
            "https://127.0.0.1/abc",
            "http://hamster:3333/api/v1/logout",
            "file:///etc/passwd",
        ] {
            assert!(endpoint(url).is_none(), "{url}");
        }
    }
}
