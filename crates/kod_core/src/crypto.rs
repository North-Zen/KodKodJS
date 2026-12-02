//! Native cryptographic primitives for `node:crypto` and `globalThis.crypto`.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes128Gcm, Aes256Gcm, Nonce};
use cbc::cipher::{
    block_padding::{NoPadding, Pkcs7},
    BlockDecryptMut, BlockEncryptMut, KeyIvInit,
};
use hmac::{Hmac, Mac};
use md5::Md5;
use sha1::Sha1;
use sha2::digest::Digest;
use sha2::{Sha256, Sha384, Sha512};

type Aes128CbcEnc = cbc::Encryptor<aes::Aes128>;
type Aes128CbcDec = cbc::Decryptor<aes::Aes128>;
type Aes256CbcEnc = cbc::Encryptor<aes::Aes256>;
type Aes256CbcDec = cbc::Decryptor<aes::Aes256>;

pub fn hash_hex(algo: &str, data_hex: &str) -> Result<String, String> {
    let data = hex::decode(data_hex).map_err(|e| format!("Invalid hex data: {}", e))?;
    let digest = match algo.to_lowercase().as_str() {
        "sha256" => hex::encode(Sha256::digest(&data)),
        "sha512" => hex::encode(Sha512::digest(&data)),
        "sha384" => hex::encode(Sha384::digest(&data)),
        "sha1" => hex::encode(Sha1::digest(&data)),
        "md5" => hex::encode(Md5::digest(&data)),
        other => return Err(format!("Unsupported hash algorithm: {}", other)),
    };
    Ok(digest)
}

pub fn hmac_hex(algo: &str, key_hex: &str, data_hex: &str) -> Result<String, String> {
    let key = hex::decode(key_hex).map_err(|e| format!("Invalid hex key: {}", e))?;
    let data = hex::decode(data_hex).map_err(|e| format!("Invalid hex data: {}", e))?;

    let result = match algo.to_lowercase().as_str() {
        "sha256" => {
            let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&key)
                .map_err(|e| format!("HMAC key error: {}", e))?;
            mac.update(&data);
            hex::encode(mac.finalize().into_bytes())
        }
        "sha512" => {
            let mut mac = <Hmac<Sha512> as Mac>::new_from_slice(&key)
                .map_err(|e| format!("HMAC key error: {}", e))?;
            mac.update(&data);
            hex::encode(mac.finalize().into_bytes())
        }
        "sha384" => {
            let mut mac = <Hmac<Sha384> as Mac>::new_from_slice(&key)
                .map_err(|e| format!("HMAC key error: {}", e))?;
            mac.update(&data);
            hex::encode(mac.finalize().into_bytes())
        }
        "sha1" => {
            let mut mac = <Hmac<Sha1> as Mac>::new_from_slice(&key)
                .map_err(|e| format!("HMAC key error: {}", e))?;
            mac.update(&data);
            hex::encode(mac.finalize().into_bytes())
        }
        "md5" => {
            let mut mac = <Hmac<Md5> as Mac>::new_from_slice(&key)
                .map_err(|e| format!("HMAC key error: {}", e))?;
            mac.update(&data);
            hex::encode(mac.finalize().into_bytes())
        }
        other => return Err(format!("Unsupported HMAC algorithm: {}", other)),
    };

    Ok(result)
}

pub fn pbkdf2_hex(
    password_hex: &str,
    salt_hex: &str,
    iterations: u32,
    keylen: usize,
    digest: &str,
) -> Result<String, String> {
    let password = hex::decode(password_hex).map_err(|e| format!("Invalid password hex: {}", e))?;
    let salt = hex::decode(salt_hex).map_err(|e| format!("Invalid salt hex: {}", e))?;
    let mut out = vec![0u8; keylen];

    match digest.to_lowercase().as_str() {
        "sha256" => pbkdf2::pbkdf2_hmac::<Sha256>(&password, &salt, iterations, &mut out),
        "sha512" => pbkdf2::pbkdf2_hmac::<Sha512>(&password, &salt, iterations, &mut out),
        "sha384" => pbkdf2::pbkdf2_hmac::<Sha384>(&password, &salt, iterations, &mut out),
        "sha1" => pbkdf2::pbkdf2_hmac::<Sha1>(&password, &salt, iterations, &mut out),
        "md5" => pbkdf2::pbkdf2_hmac::<Md5>(&password, &salt, iterations, &mut out),
        other => return Err(format!("Unsupported PBKDF2 digest: {}", other)),
    }

    Ok(hex::encode(out))
}

pub fn timing_safe_equal_hex(a_hex: &str, b_hex: &str) -> Result<bool, String> {
    let a = hex::decode(a_hex).map_err(|e| format!("Invalid hex a: {}", e))?;
    let b = hex::decode(b_hex).map_err(|e| format!("Invalid hex b: {}", e))?;
    if a.len() != b.len() {
        return Err(
            "ERR_CRYPTO_TIMING_SAFE_EQUAL_LENGTH: Input buffers must have the same byte length"
                .to_string(),
        );
    }
    let mut diff: u8 = 0;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    Ok(diff == 0)
}

#[derive(serde::Serialize)]
struct CipherResult {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    data_hex: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tag_hex: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

pub fn cipher_op(
    algo: &str,
    key_hex: &str,
    iv_hex: &str,
    data_hex: &str,
    aad_hex: &str,
    tag_hex: &str,
    is_encrypt: bool,
) -> String {
    cipher_op_with_padding(
        algo, key_hex, iv_hex, data_hex, aad_hex, tag_hex, is_encrypt, true,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn cipher_op_with_padding(
    algo: &str,
    key_hex: &str,
    iv_hex: &str,
    data_hex: &str,
    aad_hex: &str,
    tag_hex: &str,
    is_encrypt: bool,
    padded: bool,
) -> String {
    let res = cipher_op_inner(
        algo, key_hex, iv_hex, data_hex, aad_hex, tag_hex, is_encrypt, padded,
    );
    let payload = match res {
        Ok((data, tag)) => CipherResult {
            ok: true,
            data_hex: Some(hex::encode(data)),
            tag_hex: tag.map(hex::encode),
            error: None,
        },
        Err(err) => CipherResult {
            ok: false,
            data_hex: None,
            tag_hex: None,
            error: Some(err),
        },
    };
    serde_json::to_string(&payload)
        .unwrap_or_else(|_| r#"{"ok":false,"error":"Serialization error"}"#.to_string())
}

#[allow(clippy::too_many_arguments)]
fn cipher_op_inner(
    algo: &str,
    key_hex: &str,
    iv_hex: &str,
    data_hex: &str,
    aad_hex: &str,
    tag_hex: &str,
    is_encrypt: bool,
    padded: bool,
) -> Result<(Vec<u8>, Option<Vec<u8>>), String> {
    let key = hex::decode(key_hex).map_err(|e| format!("Invalid key hex: {}", e))?;
    let iv = hex::decode(iv_hex).map_err(|e| format!("Invalid iv hex: {}", e))?;
    let data = hex::decode(data_hex).map_err(|e| format!("Invalid data hex: {}", e))?;
    let aad = if aad_hex.is_empty() {
        Vec::new()
    } else {
        hex::decode(aad_hex).map_err(|e| format!("Invalid aad hex: {}", e))?
    };

    match algo.to_lowercase().as_str() {
        "aes-256-gcm" => {
            if key.len() != 32 {
                return Err(format!(
                    "Invalid key length for aes-256-gcm: expected 32, got {}",
                    key.len()
                ));
            }
            if iv.len() != 12 {
                return Err(format!(
                    "Invalid IV length for aes-256-gcm: expected 12, got {}",
                    iv.len()
                ));
            }
            let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
            let nonce = Nonce::from_slice(&iv);
            if is_encrypt {
                let ciphertext_with_tag = cipher
                    .encrypt(
                        nonce,
                        Payload {
                            msg: &data,
                            aad: &aad,
                        },
                    )
                    .map_err(|_| "AES-256-GCM encryption failed".to_string())?;
                let split = ciphertext_with_tag.len() - 16;
                let ct = ciphertext_with_tag[..split].to_vec();
                let tag = ciphertext_with_tag[split..].to_vec();
                Ok((ct, Some(tag)))
            } else {
                let tag =
                    hex::decode(tag_hex).map_err(|e| format!("Invalid auth tag hex: {}", e))?;
                if tag.len() != 16 {
                    return Err("Invalid auth tag length: expected 16 bytes".to_string());
                }
                let mut combined = Vec::with_capacity(data.len() + 16);
                combined.extend_from_slice(&data);
                combined.extend_from_slice(&tag);
                let pt = cipher
                    .decrypt(
                        nonce,
                        Payload {
                            msg: &combined,
                            aad: &aad,
                        },
                    )
                    .map_err(|_| "Unsupported state or unable to authenticate data".to_string())?;
                Ok((pt, None))
            }
        }
        "aes-128-gcm" => {
            if key.len() != 16 {
                return Err(format!(
                    "Invalid key length for aes-128-gcm: expected 16, got {}",
                    key.len()
                ));
            }
            if iv.len() != 12 {
                return Err(format!(
                    "Invalid IV length for aes-128-gcm: expected 12, got {}",
                    iv.len()
                ));
            }
            let cipher = Aes128Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
            let nonce = Nonce::from_slice(&iv);
            if is_encrypt {
                let ciphertext_with_tag = cipher
                    .encrypt(
                        nonce,
                        Payload {
                            msg: &data,
                            aad: &aad,
                        },
                    )
                    .map_err(|_| "AES-128-GCM encryption failed".to_string())?;
                let split = ciphertext_with_tag.len() - 16;
                let ct = ciphertext_with_tag[..split].to_vec();
                let tag = ciphertext_with_tag[split..].to_vec();
                Ok((ct, Some(tag)))
            } else {
                let tag =
                    hex::decode(tag_hex).map_err(|e| format!("Invalid auth tag hex: {}", e))?;
                if tag.len() != 16 {
                    return Err("Invalid auth tag length: expected 16 bytes".to_string());
                }
                let mut combined = Vec::with_capacity(data.len() + 16);
                combined.extend_from_slice(&data);
                combined.extend_from_slice(&tag);
                let pt = cipher
                    .decrypt(
                        nonce,
                        Payload {
                            msg: &combined,
                            aad: &aad,
                        },
                    )
                    .map_err(|_| "Unsupported state or unable to authenticate data".to_string())?;
                Ok((pt, None))
            }
        }
        "aes-256-cbc" => {
            if key.len() != 32 {
                return Err(format!(
                    "Invalid key length for aes-256-cbc: expected 32, got {}",
                    key.len()
                ));
            }
            if iv.len() != 16 {
                return Err(format!(
                    "Invalid IV length for aes-256-cbc: expected 16, got {}",
                    iv.len()
                ));
            }
            if is_encrypt {
                let enc = Aes256CbcEnc::new_from_slices(&key, &iv).map_err(|e| e.to_string())?;
                if padded {
                    let mut buf = vec![0u8; data.len() + 16];
                    buf[..data.len()].copy_from_slice(&data);
                    let ct = enc
                        .encrypt_padded_mut::<Pkcs7>(&mut buf, data.len())
                        .map_err(|e| format!("AES-256-CBC encrypt failed: {:?}", e))?;
                    Ok((ct.to_vec(), None))
                } else {
                    let mut buf = data;
                    let len = buf.len();
                    let ct = enc
                        .encrypt_padded_mut::<NoPadding>(&mut buf, len)
                        .map_err(|e| format!("AES-256-CBC block encrypt failed: {:?}", e))?;
                    Ok((ct.to_vec(), None))
                }
            } else {
                let dec = Aes256CbcDec::new_from_slices(&key, &iv).map_err(|e| e.to_string())?;
                let mut buf = data;
                if padded {
                    let pt = dec
                        .decrypt_padded_mut::<Pkcs7>(&mut buf)
                        .map_err(|e| format!("AES-256-CBC decrypt failed: {:?}", e))?;
                    Ok((pt.to_vec(), None))
                } else {
                    let pt = dec
                        .decrypt_padded_mut::<NoPadding>(&mut buf)
                        .map_err(|e| format!("AES-256-CBC block decrypt failed: {:?}", e))?;
                    Ok((pt.to_vec(), None))
                }
            }
        }
        "aes-128-cbc" => {
            if key.len() != 16 {
                return Err(format!(
                    "Invalid key length for aes-128-cbc: expected 16, got {}",
                    key.len()
                ));
            }
            if iv.len() != 16 {
                return Err(format!(
                    "Invalid IV length for aes-128-cbc: expected 16, got {}",
                    iv.len()
                ));
            }
            if is_encrypt {
                let enc = Aes128CbcEnc::new_from_slices(&key, &iv).map_err(|e| e.to_string())?;
                if padded {
                    let mut buf = vec![0u8; data.len() + 16];
                    buf[..data.len()].copy_from_slice(&data);
                    let ct = enc
                        .encrypt_padded_mut::<Pkcs7>(&mut buf, data.len())
                        .map_err(|e| format!("AES-128-CBC encrypt failed: {:?}", e))?;
                    Ok((ct.to_vec(), None))
                } else {
                    let mut buf = data;
                    let len = buf.len();
                    let ct = enc
                        .encrypt_padded_mut::<NoPadding>(&mut buf, len)
                        .map_err(|e| format!("AES-128-CBC block encrypt failed: {:?}", e))?;
                    Ok((ct.to_vec(), None))
                }
            } else {
                let dec = Aes128CbcDec::new_from_slices(&key, &iv).map_err(|e| e.to_string())?;
                let mut buf = data;
                if padded {
                    let pt = dec
                        .decrypt_padded_mut::<Pkcs7>(&mut buf)
                        .map_err(|e| format!("AES-128-CBC decrypt failed: {:?}", e))?;
                    Ok((pt.to_vec(), None))
                } else {
                    let pt = dec
                        .decrypt_padded_mut::<NoPadding>(&mut buf)
                        .map_err(|e| format!("AES-128-CBC block decrypt failed: {:?}", e))?;
                    Ok((pt.to_vec(), None))
                }
            }
        }
        other => Err(format!("Unsupported cipher algorithm: {}", other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_hash_hex_matches_known_vector() {
        let input_hex = hex::encode(b"hello");
        let digest = hash_hex("sha256", &input_hex).expect("sha256 should succeed");
        assert_eq!(
            digest,
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
    }

    #[test]
    fn hmac_sha256_produces_expected_mac() {
        let key_hex = hex::encode(b"secret");
        let data_hex = hex::encode(b"message");
        let mac = hmac_hex("sha256", &key_hex, &data_hex).expect("hmac should succeed");
        assert_eq!(
            mac,
            "8b5f48702995c1598c573db1e21866a9b825d4a794d169d7060a03605796360b"
        );
    }

    #[test]
    fn timing_safe_equal_checks_length_and_content() {
        assert!(timing_safe_equal_hex("aabb", "aabb").unwrap());
        assert!(!timing_safe_equal_hex("aabb", "aacc").unwrap());
        let err = timing_safe_equal_hex("aabb", "aa").unwrap_err();
        assert!(err.contains("ERR_CRYPTO_TIMING_SAFE_EQUAL_LENGTH"));
    }

    #[test]
    fn aes_256_gcm_roundtrip() {
        let key_hex = "00".repeat(32);
        let iv_hex = "11".repeat(12);
        let pt_hex = hex::encode(b"KodKodJS secret payload");
        let (ct, tag) = cipher_op_inner(
            "aes-256-gcm",
            &key_hex,
            &iv_hex,
            &pt_hex,
            "",
            "",
            true,
            true,
        )
        .expect("encrypt should succeed");
        let ct_hex = hex::encode(&ct);
        let tag_hex = hex::encode(tag.expect("gcm tag"));
        let (dec, _) = cipher_op_inner(
            "aes-256-gcm",
            &key_hex,
            &iv_hex,
            &ct_hex,
            "",
            &tag_hex,
            false,
            true,
        )
        .expect("decrypt should succeed");
        assert_eq!(dec, b"KodKodJS secret payload");
    }
}
