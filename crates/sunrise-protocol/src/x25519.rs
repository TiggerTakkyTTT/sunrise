//! Minecraft 26.4 RC1 online-mode X25519 key exchange, HKDF-SHA256 session key derivation,
//! HMAC-SHA256 integrity & Mojang authentication digests, and directional AES-128-CFB8 IVs.
//!
//! Matches Vanilla 26.4 RC1's `SessionKeyExchange`, `SessionKeys`, and `StreamCryptoUtils`.
use crate::{Error, Result};
use ring::{
    agreement::{self, EphemeralPrivateKey, UnparsedPublicKey, X25519},
    hkdf, hmac,
    rand::SystemRandom,
};
use subtle::ConstantTimeEq;

/// Maximum X.509 XDH public key wire length (`ByteBufCodecs.X509_XDH_PUBLIC_KEY` = `256 + 128`).
pub const MAX_X509_XDH_KEY_BYTES: usize = 384;

/// Standard ASN.1 DER SubjectPublicKeyInfo header for X25519 (OID `1.3.101.110`), followed by 32 raw bytes.
pub const X25519_SPKI_PREFIX: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6e, 0x03, 0x21, 0x00,
];

/// Vanilla `SessionKeyExchange.SALT` (three big-endian `i64`s:
/// `3195254534265565831L`, `8302438179253405948L`, `6794457759077931664L`).
const PROTOCOL_SALT: [u8; 24] = [
    0x2c, 0x57, 0xd3, 0x11, 0xd9, 0xda, 0xf2, 0x87, 0x73, 0x38, 0x2f, 0x89, 0x2c, 0x0a, 0x48, 0xfc,
    0x5e, 0x4a, 0xc3, 0x55, 0x53, 0x3c, 0x9a, 0x90,
];

/// Vanilla `SessionKeys.DIGEST_SEPARATOR` (`'+'`).
const DIGEST_SEPARATOR: u8 = b'+';

/// Vanilla `ServerLoginPacketListenerImpl` default `serverId` sent in `ClientboundKeyPacket`.
pub const DEFAULT_SERVER_ID: &str = "server";

/// Wrap a raw 32-byte X25519 public key into standard 44-byte X.509 SubjectPublicKeyInfo DER.
pub fn encode_x25519_spki(raw_public: &[u8; 32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(44);
    out.extend_from_slice(&X25519_SPKI_PREFIX);
    out.extend_from_slice(raw_public);
    out
}

/// Validate an X.509 SubjectPublicKeyInfo DER buffer for X25519 and extract the 32-byte raw key.
///
/// Rejects oversized buffers (> 384 bytes), non-X25519 curves (such as X448 or RSA), and
/// truncated or trailing DER bytes.
pub fn decode_x25519_spki(der: &[u8]) -> Result<[u8; 32]> {
    if der.len() > MAX_X509_XDH_KEY_BYTES {
        return Err(Error::new(format!(
            "X509 XDH public key length {} exceeds limit {}",
            der.len(),
            MAX_X509_XDH_KEY_BYTES
        )));
    }
    if der.len() != 44 || der[..12] != X25519_SPKI_PREFIX {
        return Err(Error::new(
            "Malformed or unsupported X25519 SPKI public key",
        ));
    }
    let mut raw = [0u8; 32];
    raw.copy_from_slice(&der[12..44]);
    Ok(raw)
}

/// Ephemeral X25519 key pair backed by `ring::agreement::X25519`.
pub struct X25519KeyPair {
    private: EphemeralPrivateKey,
    public_der: Vec<u8>,
}

impl X25519KeyPair {
    /// Generate a fresh ephemeral X25519 key pair using the OS CSPRNG.
    pub fn generate() -> Result<Self> {
        let rng = SystemRandom::new();
        let private = EphemeralPrivateKey::generate(&X25519, &rng)
            .map_err(|_| Error::new("X25519 key generation failed"))?;
        let pub_bytes = private
            .compute_public_key()
            .map_err(|_| Error::new("X25519 public key derivation failed"))?;
        let raw: [u8; 32] = pub_bytes
            .as_ref()
            .try_into()
            .map_err(|_| Error::new("unexpected X25519 public key length"))?;
        Ok(Self {
            private,
            public_der: encode_x25519_spki(&raw),
        })
    }

    /// Standard 44-byte X.509 SPKI DER public key for wire transmission and digest hashing.
    pub fn public_der(&self) -> &[u8] {
        &self.public_der
    }

    /// Complete X25519 ECDH with a peer's X.509 SPKI DER public key, returning the 32-byte shared secret.
    pub fn agree(self, peer_spki_der: &[u8]) -> Result<[u8; 32]> {
        let peer_raw = decode_x25519_spki(peer_spki_der)?;
        let peer_key = UnparsedPublicKey::new(&X25519, peer_raw);
        agreement::agree_ephemeral(self.private, &peer_key, |shared| {
            let mut secret = [0u8; 32];
            secret.copy_from_slice(shared);
            secret
        })
        .map_err(|_| Error::new("X25519 key agreement failed"))
    }
}

/// Fixed-length output adapter for `ring::hkdf::Prk::expand`.
struct FixedLen<const N: usize>;
impl<const N: usize> hkdf::KeyType for FixedLen<N> {
    fn len(&self) -> usize {
        N
    }
}

fn hkdf_expand<const N: usize>(prk: &hkdf::Prk, info: &[u8]) -> Result<[u8; N]> {
    let mut out = [0u8; N];
    prk.expand(&[info], FixedLen::<N>)
        .map_err(|_| Error::new("HKDF-SHA256 expand failed"))?
        .fill(&mut out)
        .map_err(|_| Error::new("HKDF-SHA256 fill failed"))?;
    Ok(out)
}

/// Directional AES-128-CFB8 keys and IVs ready to install on a `Connection`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionCipherPair {
    /// Server -> Client AES-128 key (`streamAToB`).
    pub server_to_client_key: [u8; 16],
    /// Server -> Client 16-byte IV (`IVGenerator.generatePair` first element).
    pub server_to_client_iv: [u8; 16],
    /// Client -> Server AES-128 key (`streamBToA`).
    pub client_to_server_key: [u8; 16],
    /// Client -> Server 16-byte IV (`IVGenerator.generatePair` second element).
    pub client_to_server_iv: [u8; 16],
}

/// Derived 26.4 session keys (`SessionKeys`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionKeys {
    pub stream_a_to_b: [u8; 16],
    pub stream_b_to_a: [u8; 16],
    pub auth_signature: [u8; 32],
    pub integrity_signature: [u8; 32],
}

impl SessionKeys {
    /// `SessionKeyExchange.createSessionKeys`: HKDF-SHA256 over the 32-byte X25519 shared secret
    /// and 32-byte salt (`salt_be_8 || PROTOCOL_SALT`).
    pub fn derive(
        shared_secret: &[u8; 32],
        salt: i64,
        protocol_version: i32,
        server_name: &str,
        client_name: &str,
    ) -> Result<Self> {
        let mut hkdf_salt = [0u8; 32];
        hkdf_salt[..8].copy_from_slice(&salt.to_be_bytes());
        hkdf_salt[8..].copy_from_slice(&PROTOCOL_SALT);

        let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, &hkdf_salt).extract(shared_secret);

        let conn_params = format!("a={server_name};b={client_name};protocol={protocol_version}");
        let auth_params = format!("a={server_name};b={client_name}");

        let info_a_to_b = format!("a_to_b;{conn_params}");
        let info_b_to_a = format!("b_to_a;{conn_params}");
        let info_auth = format!("authenticate;{auth_params}");
        let info_verify = format!("verify;{auth_params}");

        Ok(Self {
            stream_a_to_b: hkdf_expand(&prk, info_a_to_b.as_bytes())?,
            stream_b_to_a: hkdf_expand(&prk, info_b_to_a.as_bytes())?,
            auth_signature: hkdf_expand(&prk, info_auth.as_bytes())?,
            integrity_signature: hkdf_expand(&prk, info_verify.as_bytes())?,
        })
    }

    /// `SessionKeys.computeIntegrityDigest`: 32-byte HMAC-SHA256 sent in `ServerboundKeyPacket.signature`.
    #[allow(clippy::too_many_arguments)]
    pub fn integrity_digest(
        &self,
        protocol_version: i32,
        salt: i64,
        authentication_requested: bool,
        server_name: &str,
        server_spki_der: &[u8],
        client_name: &str,
        client_spki_der: &[u8],
    ) -> [u8; 32] {
        let key = hmac::Key::new(hmac::HMAC_SHA256, &self.integrity_signature);
        let mut ctx = hmac::Context::with_key(&key);
        ctx.update(&protocol_version.to_be_bytes());
        ctx.update(&[DIGEST_SEPARATOR]);
        ctx.update(&salt.to_be_bytes());
        ctx.update(&[DIGEST_SEPARATOR]);
        ctx.update(&[if authentication_requested { 0x01 } else { 0x02 }]);
        ctx.update(&[DIGEST_SEPARATOR]);
        ctx.update(server_name.as_bytes());
        ctx.update(&[DIGEST_SEPARATOR]);
        ctx.update(server_spki_der);
        ctx.update(&[DIGEST_SEPARATOR]);
        ctx.update(client_name.as_bytes());
        ctx.update(&[DIGEST_SEPARATOR]);
        ctx.update(client_spki_der);
        let tag = ctx.sign();
        let mut out = [0u8; 32];
        out.copy_from_slice(tag.as_ref());
        out
    }

    /// Constant-time comparison of expected vs received `ServerboundKeyPacket.signature`.
    pub fn verify_integrity_digest(expected: &[u8; 32], received: &[u8; 32]) -> bool {
        bool::from(expected.ct_eq(received))
    }

    /// `SessionKeys.computeKeysAuthenticationDigest`: 40-char uppercase RFC 4648 Base32hex string
    /// passed as `serverId` to Mojang's `joinServer` / `hasJoined`.
    pub fn auth_digest(&self, server_spki_der: &[u8], client_spki_der: &[u8]) -> String {
        let key = hmac::Key::new(hmac::HMAC_SHA256, &self.auth_signature);
        let mut ctx = hmac::Context::with_key(&key);
        ctx.update(server_spki_der);
        ctx.update(&[DIGEST_SEPARATOR]);
        ctx.update(client_spki_der);
        let tag = ctx.sign();
        base32hex_encode_25(&tag.as_ref()[..25])
    }

    /// Build the directional AES-128-CFB8 key + IV pair from the verified `integrity_digest`.
    pub fn cipher_pair(&self, integrity_digest: &[u8; 32]) -> SessionCipherPair {
        let (server_to_client_iv, client_to_server_iv) = iv_pair(integrity_digest);
        SessionCipherPair {
            server_to_client_key: self.stream_a_to_b,
            server_to_client_iv,
            client_to_server_key: self.stream_b_to_a,
            client_to_server_iv,
        }
    }
}

/// `StreamCryptoUtils.IVGenerator.generatePair`: seeds `java.util.Random` with
/// `(long) Arrays.hashCode(integrity_digest)` and draws two 16-byte IVs via `Random.nextBytes`.
pub fn iv_pair(integrity_digest: &[u8; 32]) -> ([u8; 16], [u8; 16]) {
    let mut hash: i32 = 1;
    for &b in integrity_digest {
        hash = hash.wrapping_mul(31).wrapping_add(i32::from(b as i8));
    }
    let mut state: u64 = ((i64::from(hash) as u64) ^ 0x5DEECE66D) & ((1u64 << 48) - 1);
    let mut next_bytes = || -> [u8; 16] {
        let mut out = [0u8; 16];
        for chunk in out.chunks_exact_mut(4) {
            state = (state.wrapping_mul(0x5DEECE66D).wrapping_add(0xB)) & ((1u64 << 48) - 1);
            let r = (state >> 16) as u32;
            chunk.copy_from_slice(&r.to_le_bytes());
        }
        out
    };
    (next_bytes(), next_bytes())
}

/// Encode exactly 25 bytes (200 bits) as 40 uppercase RFC 4648 Base32hex characters (no padding).
fn base32hex_encode_25(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHIJKLMNOPQRSTUV";
    debug_assert_eq!(bytes.len(), 25);
    let mut out = String::with_capacity(40);
    for chunk in bytes.chunks_exact(5) {
        let v: u64 = (u64::from(chunk[0]) << 32)
            | (u64::from(chunk[1]) << 24)
            | (u64::from(chunk[2]) << 16)
            | (u64::from(chunk[3]) << 8)
            | u64::from(chunk[4]);
        for shift in (0..8).rev() {
            let idx = ((v >> (shift * 5)) & 0x1F) as usize;
            out.push(ALPHABET[idx] as char);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x25519_key_exchange_agrees_on_both_sides() {
        let server = X25519KeyPair::generate().unwrap();
        let client = X25519KeyPair::generate().unwrap();
        let server_der = server.public_der().to_vec();
        let client_der = client.public_der().to_vec();
        assert_eq!(server_der.len(), 44);
        assert_eq!(client_der.len(), 44);

        let server_secret = server.agree(&client_der).unwrap();
        let client_secret = client.agree(&server_der).unwrap();
        assert_eq!(server_secret, client_secret);

        let salt = 0x1234_5678_9abc_def0_u64 as i64;
        let server_keys =
            SessionKeys::derive(&server_secret, salt, 778, DEFAULT_SERVER_ID, "Steve").unwrap();
        let client_keys =
            SessionKeys::derive(&client_secret, salt, 778, DEFAULT_SERVER_ID, "Steve").unwrap();
        assert_eq!(server_keys, client_keys);

        let sig_client = client_keys.integrity_digest(
            778,
            salt,
            true,
            DEFAULT_SERVER_ID,
            &server_der,
            "Steve",
            &client_der,
        );
        let sig_server = server_keys.integrity_digest(
            778,
            salt,
            true,
            DEFAULT_SERVER_ID,
            &server_der,
            "Steve",
            &client_der,
        );
        assert!(SessionKeys::verify_integrity_digest(
            &sig_server,
            &sig_client
        ));

        let mut tampered = sig_client;
        tampered[0] ^= 0x01;
        assert!(!SessionKeys::verify_integrity_digest(
            &sig_server,
            &tampered
        ));

        let auth_client = client_keys.auth_digest(&server_der, &client_der);
        let auth_server = server_keys.auth_digest(&server_der, &client_der);
        assert_eq!(auth_client, auth_server);
        assert_eq!(auth_client.len(), 40);
        assert!(
            auth_client
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'V'))
        );
    }

    #[test]
    fn malformed_spki_keys_are_rejected() {
        // Empty, truncated, wrong OID (X448 = 2b 65 6f), oversized (> 384).
        assert!(decode_x25519_spki(&[]).is_err());
        assert!(decode_x25519_spki(&[0u8; 32]).is_err());
        let mut x448 = encode_x25519_spki(&[7u8; 32]);
        x448[8] = 0x6f; // OID 1.3.101.111 (X448)
        assert!(decode_x25519_spki(&x448).is_err());
        assert!(decode_x25519_spki(&vec![0u8; MAX_X509_XDH_KEY_BYTES + 1]).is_err());
    }
}
