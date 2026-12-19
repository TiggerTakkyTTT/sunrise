//! Bit-for-bit verifier comparing Sunrise's `x25519` + `Cfb8` implementation against Vanilla 26.4 RC1's
//! `VanillaX25519CryptoOracle` JSON vector.
use serde::Deserialize;
use sunrise_protocol::{
    crypto::Cfb8,
    packets::login::{self, Clientbound, Serverbound},
    x25519::{SessionKeys, decode_x25519_spki},
};

#[derive(Deserialize)]
struct Vector {
    protocol_version: i32,
    salt: i64,
    server_id: String,
    client_name: String,
    auth_requested: bool,
    server_spki_hex: String,
    client_spki_hex: String,
    shared_secret_hex: String,
    stream_a_to_b_hex: String,
    stream_b_to_a_hex: String,
    integrity_digest_hex: String,
    auth_digest: String,
    s2c_iv_hex: String,
    c2s_iv_hex: String,
    plaintext_hex: String,
    s2c_ct_hex: String,
    c2s_ct_hex: String,
}

fn unhex(s: &str) -> Vec<u8> {
    assert!(s.len().is_multiple_of(2));
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn main() {
    let path = std::env::args().nth(1).expect("path to oracle json");
    let v: Vector = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();

    let server_spki = unhex(&v.server_spki_hex);
    let client_spki = unhex(&v.client_spki_hex);
    assert!(decode_x25519_spki(&server_spki).is_ok());
    assert!(decode_x25519_spki(&client_spki).is_ok());

    let shared: [u8; 32] = unhex(&v.shared_secret_hex).try_into().unwrap();
    let keys = SessionKeys::derive(
        &shared,
        v.salt,
        v.protocol_version,
        &v.server_id,
        &v.client_name,
    )
    .unwrap();

    assert_eq!(keys.stream_a_to_b.as_slice(), unhex(&v.stream_a_to_b_hex));
    assert_eq!(keys.stream_b_to_a.as_slice(), unhex(&v.stream_b_to_a_hex));

    let sig = keys.integrity_digest(
        v.protocol_version,
        v.salt,
        v.auth_requested,
        &v.server_id,
        &server_spki,
        &v.client_name,
        &client_spki,
    );
    assert_eq!(sig.as_slice(), unhex(&v.integrity_digest_hex));

    let auth = keys.auth_digest(&server_spki, &client_spki);
    assert_eq!(auth, v.auth_digest);

    let ciphers = keys.cipher_pair(&sig);
    assert_eq!(ciphers.server_to_client_iv.as_slice(), unhex(&v.s2c_iv_hex));
    assert_eq!(ciphers.client_to_server_iv.as_slice(), unhex(&v.c2s_iv_hex));

    let plaintext = unhex(&v.plaintext_hex);
    let mut s2c = plaintext.clone();
    Cfb8::new(&ciphers.server_to_client_key, &ciphers.server_to_client_iv).encrypt(&mut s2c);
    assert_eq!(s2c, unhex(&v.s2c_ct_hex));
    Cfb8::new(&ciphers.server_to_client_key, &ciphers.server_to_client_iv).decrypt(&mut s2c);
    assert_eq!(s2c, plaintext);

    let mut c2s = plaintext.clone();
    Cfb8::new(&ciphers.client_to_server_key, &ciphers.client_to_server_iv).encrypt(&mut c2s);
    assert_eq!(c2s, unhex(&v.c2s_ct_hex));
    Cfb8::new(&ciphers.client_to_server_key, &ciphers.client_to_server_iv).decrypt(&mut c2s);
    assert_eq!(c2s, plaintext);

    // Wire round-trip of ClientboundKeyPacket & ServerboundKeyPacket with Vanilla SPKI bytes.
    let cb = Clientbound::Hello(login::Hello {
        salt: v.salt,
        server_id: v.server_id,
        public_key: server_spki,
        should_authenticate: v.auth_requested,
    });
    let cb_wire = cb.encode();
    assert_eq!(
        Clientbound::decode(cb_wire[0] as i32, &cb_wire[1..]).unwrap(),
        cb
    );

    let sb = Serverbound::Key(login::Key {
        public_key: client_spki,
        signature: sig,
    });
    let sb_wire = sb.encode();
    assert_eq!(
        Serverbound::decode(sb_wire[0] as i32, &sb_wire[1..]).unwrap(),
        sb
    );

    println!("X25519 parity verified bit-for-bit against Vanilla 26.4 RC1");
}
