use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use chacha20poly1305::{
    aead::{Aead, KeyInit},
    ChaCha20Poly1305, Nonce,
};
use sha2::{Digest, Sha256};
use thiserror::Error;
use x25519_dalek::{PublicKey, StaticSecret};

use crate::packet::{flags, PacketHeader};
use crate::HEADER_SIZE;

#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("invalid peer public key")]
    InvalidPublicKey,
    #[error("aead encryption/decryption failed")]
    AeadFailed,
    #[error("invalid pairing code")]
    InvalidPairingCode,
    #[error("packet buffer too short")]
    PacketTooShort,
}

pub struct SessionCipher {
    cipher: ChaCha20Poly1305,
}

impl SessionCipher {
    pub fn from_shared_secret(shared_secret: &[u8; 32], pin: &str) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(b"ULTRADISPLAY_V1_KEY");
        hasher.update(shared_secret);
        hasher.update(pin.as_bytes());
        let key: [u8; 32] = hasher.finalize().into();
        Self {
            cipher: ChaCha20Poly1305::new(&key.into()),
        }
    }

    pub fn encrypt(&self, seq: u64, dir_bit: u8, plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let nonce = make_nonce(seq, dir_bit, 0);
        self.cipher
            .encrypt(&nonce, plaintext)
            .map_err(|_| CryptoError::AeadFailed)
    }

    pub fn decrypt(&self, seq: u64, dir_bit: u8, ciphertext: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let nonce = make_nonce(seq, dir_bit, 0);
        self.cipher
            .decrypt(&nonce, ciphertext)
            .map_err(|_| CryptoError::AeadFailed)
    }

    pub fn encrypt_typed(
        &self,
        msg_type: u8,
        seq: u64,
        dir_bit: u8,
        plaintext: &[u8],
    ) -> Result<Vec<u8>, CryptoError> {
        let nonce = make_nonce(seq, dir_bit, msg_type);
        self.cipher
            .encrypt(&nonce, plaintext)
            .map_err(|_| CryptoError::AeadFailed)
    }

    pub fn decrypt_typed(
        &self,
        msg_type: u8,
        seq: u64,
        dir_bit: u8,
        ciphertext: &[u8],
    ) -> Result<Vec<u8>, CryptoError> {
        let nonce = make_nonce(seq, dir_bit, msg_type);
        self.cipher
            .decrypt(&nonce, ciphertext)
            .map_err(|_| CryptoError::AeadFailed)
    }
}

pub fn encrypt_packet_in_place(
    cipher: &SessionCipher,
    dir_bit: u8,
    packet: &mut Vec<u8>,
) -> Result<(), CryptoError> {
    if packet.len() < HEADER_SIZE {
        return Err(CryptoError::PacketTooShort);
    }
    let (hdr, payload) =
        PacketHeader::parse(&packet[..HEADER_SIZE]).map_err(|_| CryptoError::PacketTooShort)?;
    let _ = payload;
    let encrypted = cipher.encrypt_typed(
        hdr.msg_type as u8,
        hdr.seq as u64,
        dir_bit,
        &packet[HEADER_SIZE..],
    )?;
    packet[3] |= flags::ENCRYPTED;
    packet.truncate(HEADER_SIZE);
    packet.extend_from_slice(&encrypted);
    Ok(())
}

pub fn decrypt_packet_payload(
    cipher: &SessionCipher,
    dir_bit: u8,
    hdr: &PacketHeader,
    payload: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    if (hdr.flags & flags::ENCRYPTED) == 0 {
        return Ok(payload.to_vec());
    }
    cipher.decrypt_typed(hdr.msg_type as u8, hdr.seq as u64, dir_bit, payload)
}

#[derive(Clone)]
pub struct Keypair {
    secret: StaticSecret,
    pub public: PublicKey,
}

impl Keypair {
    pub fn generate() -> Self {
        let mut bytes = [0u8; 32];
        let _ = getrandom::getrandom(&mut bytes);
        Self::from_bytes(bytes)
    }

    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        let secret = StaticSecret::from(bytes);
        let public = PublicKey::from(&secret);
        Self { secret, public }
    }

    pub fn public_b64(&self) -> String {
        B64.encode(self.public.as_bytes())
    }

    pub fn diffie_hellman_b64(&self, peer_pub_b64: &str) -> Result<[u8; 32], CryptoError> {
        let raw = B64
            .decode(peer_pub_b64)
            .map_err(|_| CryptoError::InvalidPublicKey)?;
        if raw.len() != 32 {
            return Err(CryptoError::InvalidPublicKey);
        }
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&raw);
        let peer_pub = PublicKey::from(arr);
        Ok(*self.secret.diffie_hellman(&peer_pub).as_bytes())
    }

    pub fn derive_cipher(&self, peer_pub_b64: &str, pin: &str) -> Result<SessionCipher, CryptoError> {
        let shared = self.diffie_hellman_b64(peer_pub_b64)?;
        Ok(SessionCipher::from_shared_secret(&shared, pin))
    }

    pub fn derive_session(
        &self,
        peer_pub_b64: &str,
        pin: &str,
        client_pub_b64: &str,
        host_pub_b64: &str,
    ) -> Result<(SessionCipher, String), CryptoError> {
        let shared = self.diffie_hellman_b64(peer_pub_b64)?;
        let cipher = SessionCipher::from_shared_secret(&shared, pin);
        let proof = compute_pin_proof(&shared, pin, client_pub_b64, host_pub_b64);
        Ok((cipher, proof))
    }
}

pub fn compute_pin_proof(
    shared_secret: &[u8; 32],
    pin: &str,
    client_pub_b64: &str,
    host_pub_b64: &str,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"ULTRADISPLAY_V1_PIN_PROOF");
    hasher.update(shared_secret);
    hasher.update(pin.as_bytes());
    hasher.update(client_pub_b64.as_bytes());
    hasher.update(host_pub_b64.as_bytes());
    let digest: [u8; 32] = hasher.finalize().into();
    B64.encode(digest)
}

pub fn generate_pin_6_digits() -> String {
    let mut bytes = [0u8; 4];
    let _ = getrandom::getrandom(&mut bytes);
    let val = u32::from_le_bytes(bytes) % 1_000_000;
    format!("{val:06}")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingCode {
    pub ip: String,
    pub port: u16,
    pub pin: String,
    pub host_pubkey_b64: String,
}

pub fn format_pairing_code(ip: &str, port: u16, pin: &str, host_pubkey_b64: &str) -> String {
    format!("UD1:{ip}:{port}:{pin}:{host_pubkey_b64}")
}

pub fn parse_pairing_code(uri: &str) -> Result<PairingCode, CryptoError> {
    let trimmed = uri.trim();
    let parts: Vec<&str> = trimmed.splitn(5, ':').collect();
    if parts.len() != 5 || parts[0] != "UD1" {
        return Err(CryptoError::InvalidPairingCode);
    }
    let ip = parts[1].trim();
    let port: u16 = parts[2]
        .trim()
        .parse()
        .map_err(|_| CryptoError::InvalidPairingCode)?;
    let pin = parts[3].trim();
    let pubkey = parts[4].trim();
    if ip.is_empty() || pin.len() != 6 || !pin.chars().all(|c| c.is_ascii_digit()) {
        return Err(CryptoError::InvalidPairingCode);
    }
    let decoded = B64
        .decode(pubkey)
        .map_err(|_| CryptoError::InvalidPairingCode)?;
    if decoded.len() != 32 {
        return Err(CryptoError::InvalidPairingCode);
    }
    Ok(PairingCode {
        ip: ip.to_string(),
        port,
        pin: pin.to_string(),
        host_pubkey_b64: pubkey.to_string(),
    })
}

#[inline]
fn make_nonce(seq: u64, dir_bit: u8, msg_type: u8) -> Nonce {
    let mut n = [0u8; 12];
    n[0] = dir_bit;
    n[1] = msg_type;
    n[4..12].copy_from_slice(&seq.to_le_bytes());
    Nonce::from(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packet::{CursorPos, MsgType};

    #[test]
    fn x25519_chacha20_roundtrip() {
        let host = Keypair::generate();
        let client = Keypair::generate();
        let (host_cipher, host_proof) = host
            .derive_session(&client.public_b64(), "482910", &client.public_b64(), &host.public_b64())
            .unwrap();
        let (client_cipher, client_proof) = client
            .derive_session(&host.public_b64(), "482910", &client.public_b64(), &host.public_b64())
            .unwrap();
        assert_eq!(host_proof, client_proof);

        let msg = b"ultra-low-latency-frame-payload";
        let ct = host_cipher.encrypt(42, 0, msg).unwrap();
        let pt = client_cipher.decrypt(42, 0, &ct).unwrap();
        assert_eq!(pt, msg);
        assert!(client_cipher.decrypt(43, 0, &ct).is_err());

        let mut pkt = CursorPos {
            norm_x: 1234,
            norm_y: 5678,
            visible: true,
            shape_id: 99,
        }
        .encode_packet(7, 1000);
        encrypt_packet_in_place(&host_cipher, 0, &mut pkt).unwrap();
        let (hdr, body) = PacketHeader::parse(&pkt).unwrap();
        assert_ne!(hdr.flags & flags::ENCRYPTED, 0);
        assert_eq!(hdr.msg_type, MsgType::CursorPos);
        let dec = decrypt_packet_payload(&client_cipher, 0, &hdr, body).unwrap();
        assert_eq!(CursorPos::parse_payload(&dec).unwrap().shape_id, 99);
    }

    #[test]
    fn pairing_code_roundtrip() {
        let kp = Keypair::generate();
        let code = format_pairing_code("192.168.42.10", 47990, "123456", &kp.public_b64());
        let parsed = parse_pairing_code(&code).unwrap();
        assert_eq!(parsed.ip, "192.168.42.10");
        assert_eq!(parsed.port, 47990);
        assert_eq!(parsed.pin, "123456");
        assert_eq!(parsed.host_pubkey_b64, kp.public_b64());
        assert!(parse_pairing_code("UD1:192.168.1.1:47990:123:bad").is_err());
    }

    #[test]
    fn cross_language_crypto_vector() {
        let host_sk = [
            0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d,
            0x1e, 0x1f, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x2b,
            0x2c, 0x2d, 0x2e, 0x2f,
        ];
        let client_sk = [
            0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x4b, 0x4c, 0x4d,
            0x4e, 0x4f, 0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x5b,
            0x5c, 0x5d, 0x5e, 0x5f,
        ];
        let host = Keypair::from_bytes(host_sk);
        let client = Keypair::from_bytes(client_sk);
        let host_pub = host.public_b64();
        let client_pub = client.public_b64();
        let (cipher, proof) = host
            .derive_session(&client_pub, "482910", &client_pub, &host_pub)
            .unwrap();
        let ct = cipher
            .encrypt_typed(0x01, 7, 0, b"UltraDisplay-AEAD-Vector")
            .unwrap();
        let ct_hex: String = ct.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(host_pub, "2J47rXlDfb7Z+ENBgwT0YP8Fx/6B/kqVd6gEy5Nn/2Y=");
        assert_eq!(client_pub, "eaYx7t4b+cmPEgMs3q3Q56B5OY/HhriMyEbsia+FpRo=");
        assert_eq!(proof, "q8Fyj2lRRnfV0qgGK+oc+Vn33IQ9u/7l6E8zWd2pyMY=");
        assert_eq!(
            ct_hex,
            "e1f2929932520c1766a43f29f98ff634b6f1ede52177bff2b4ada73240f914f37c2399ff1850e0b8"
        );
        let dec = client
            .derive_cipher(&host_pub, "482910")
            .unwrap()
            .decrypt_typed(0x01, 7, 0, &ct)
            .unwrap();
        assert_eq!(dec, b"UltraDisplay-AEAD-Vector");
    }
}
