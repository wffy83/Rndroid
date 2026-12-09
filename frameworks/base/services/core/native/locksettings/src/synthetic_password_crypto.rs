// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/locksettings/SyntheticPasswordCrypto.java
// Copyright (C) 2017 The Android Open Source Project

//! AOSP SyntheticPasswordCrypto/SP800Derive narrow calls through the shared BoringSSL engine.
//! No key material is logged or persisted by this adapter.
use std::ffi::c_void;

extern "C" {
    fn native_lss_personalized_hash(personalization: *const u8, personalization_length: usize,
        data: *const u8, data_length: usize, result: *mut u8) -> bool;
    fn native_lss_sp800_derive(key: *const u8, key_length: usize, label: *const u8,
        label_length: usize, context: *const u8, context_length: usize,
        result: *mut u8) -> bool;
    fn native_lss_decrypt_software_sp_blob(protector_secret: *const u8,
        protector_secret_length: usize, blob: *const u8, blob_length: usize,
        output: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const u8, usize)) -> bool;
    fn native_lss_random_bytes(output: *mut u8, length: usize) -> bool;
    fn native_lss_scrypt(password: *const u8, password_length: usize, salt: *const u8,
        salt_length: usize, n: u64, r: u64, p: u64, output: *mut u8, output_length: usize) -> bool;
    fn native_lss_aes_gcm_seal(key: *const u8, key_length: usize, plaintext: *const u8,
        plaintext_length: usize, output: *mut u8, output_length: usize) -> bool;
}

#[derive(Debug)]
pub(in crate::locksettings_storage) struct CryptoFailure(&'static str);
impl std::fmt::Display for CryptoFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self.0) }
}
impl std::error::Error for CryptoFailure {}

/// Clears each temporary raw secret as its original Java finally/credential cleanup does.
pub(in crate::locksettings_storage) struct Secret(Vec<u8>);
impl Secret {
    pub(in crate::locksettings_storage) fn new(bytes: Vec<u8>) -> Self { Self(bytes) }
    pub(in crate::locksettings_storage) fn bytes(&self) -> &[u8] { &self.0 }
    pub(in crate::locksettings_storage) fn extend_from_slice(&mut self, bytes: &[u8]) { self.0.extend_from_slice(bytes); }
    pub(in crate::locksettings_storage) fn random(length: usize) -> Result<Self, CryptoFailure> {
        let mut secret = Self(vec![0; length]);
        if unsafe { native_lss_random_bytes(secret.0.as_mut_ptr(), length) } { Ok(secret) }
        else { Err(CryptoFailure("SyntheticPassword secure random failed")) }
    }
}
impl Drop for Secret {
    fn drop(&mut self) {
        // Volatile writes prevent elision of the explicit cleanup at this security boundary.
        for byte in &mut self.0 { unsafe { std::ptr::write_volatile(byte, 0); } }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}

pub(in crate::locksettings_storage) fn personalized_hash(personalization: &[u8], data: &[u8])
    -> Result<[u8; 64], CryptoFailure> {
    let mut hash = [0; 64];
    if unsafe { native_lss_personalized_hash(personalization.as_ptr(), personalization.len(),
        data.as_ptr(), data.len(), hash.as_mut_ptr()) } { Ok(hash) }
    else { Err(CryptoFailure("SyntheticPassword personalized SHA-512 failed")) }
}

pub(in crate::locksettings_storage) fn derive_v3_subkey(secret: &[u8], label: &[u8])
    -> Result<Secret, CryptoFailure> {
    const CONTEXT: &[u8] = b"android-synthetic-password-personalization-context";
    let mut key = vec![0; 32];
    if unsafe { native_lss_sp800_derive(secret.as_ptr(), secret.len(), label.as_ptr(), label.len(),
        CONTEXT.as_ptr(), CONTEXT.len(), key.as_mut_ptr()) } { Ok(Secret::new(key)) }
    else { Err(CryptoFailure("SyntheticPassword SP800-108 derivation failed")) }
}

pub(in crate::locksettings_storage) fn decrypt_software(protector_secret: &[u8], blob: &[u8])
    -> Result<Secret, CryptoFailure> {
    unsafe extern "C" fn receive(output: *mut c_void, bytes: *const u8, length: usize) {
        *output.cast::<Vec<u8>>() = if length == 0 { Vec::new() }
            else { std::slice::from_raw_parts(bytes, length).to_vec() };
    }
    let mut plaintext = Vec::new();
    let success = unsafe { native_lss_decrypt_software_sp_blob(protector_secret.as_ptr(),
        protector_secret.len(), blob.as_ptr(), blob.len(),
        (&mut plaintext as *mut Vec<u8>).cast(), receive) };
    if success { Ok(Secret::new(plaintext)) }
    else { Err(CryptoFailure("SyntheticPassword AES-GCM authentication/decryption failed")) }
}

/// Original nonce-prefixed AES-256-GCM ciphertext, including its 128-bit tag.
pub(in crate::locksettings_storage) fn encrypt(key: &[u8], cleartext: &[u8]) -> Result<Vec<u8>, CryptoFailure> {
    let length = cleartext.len().checked_add(12 + 16)
        .ok_or(CryptoFailure("SyntheticPassword AES-GCM ciphertext is too large"))?;
    let mut output = vec![0; length];
    if unsafe { native_lss_aes_gcm_seal(key.as_ptr(), key.len(), cleartext.as_ptr(),
        cleartext.len(), output.as_mut_ptr(), output.len()) } {
        Ok(output)
    } else { Err(CryptoFailure("SyntheticPassword AES-GCM encryption failed")) }
}

pub(in crate::locksettings_storage) fn encrypt_personalized(secret: &[u8], label: &[u8], cleartext: &[u8])
    -> Result<Vec<u8>, CryptoFailure> {
    let mut key = personalized_hash(label, secret)?;
    let result = encrypt(&key[..32], cleartext);
    for byte in &mut key {
        unsafe { std::ptr::write_volatile(byte, 0); }
    }
    result
}

pub(in crate::locksettings_storage) fn scrypt(password: &[u8], salt: &[u8], log_cost: [u8; 3])
    -> Result<Secret, CryptoFailure> {
    // Java shifts int values, then widens them for the original native scrypt.
    let [n, r, p] = log_cost.map(|cost| 1i32.wrapping_shl(u32::from(cost)) as u64);
    let mut output = Secret::new(vec![0; 32]);
    if unsafe { native_lss_scrypt(password.as_ptr(), password.len(), salt.as_ptr(), salt.len(),
        n, r, p, output.0.as_mut_ptr(), output.0.len()) } { Ok(output) }
    else { Err(CryptoFailure("SyntheticPassword scrypt failed")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protector_ciphertext_preserves_nonce_and_rejects_modified_tag() {
        let secret = [0x5a; 96];
        let original = b"synthetic-password-format-sample";
        let mut blob = encrypt_personalized(&secret, b"application-id", original).unwrap();
        assert_eq!(blob.len(), original.len() + 28);
        assert_eq!(decrypt_software(&secret, &blob).unwrap().bytes(), original);
        *blob.last_mut().unwrap() ^= 1;
        assert!(decrypt_software(&secret, &blob).is_err());
    }

    #[test]
    fn legacy_empty_lskf_derives_the_saved_scrypt_format() {
        assert_eq!(scrypt(b"default-password", b"salt", [4, 0, 0]).unwrap().bytes(), &[
            0x99, 0x13, 0x92, 0x76, 0xa9, 0x4b, 0xed, 0x5b,
            0x37, 0x6c, 0x5b, 0xaa, 0xbc, 0x17, 0xd6, 0xac,
            0x10, 0x51, 0xe2, 0x50, 0x4e, 0x55, 0x6e, 0x7c,
            0x14, 0x56, 0x01, 0x02, 0xc3, 0xa0, 0xfd, 0x0b,
        ]);
    }
}
