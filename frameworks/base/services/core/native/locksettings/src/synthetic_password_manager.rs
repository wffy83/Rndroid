// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/locksettings/SyntheticPasswordManager.java
// Copyright (C) 2017 The Android Open Source Project

//! Original SyntheticPasswordManager and LSKF protectors.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::locksettings_storage::{LockSettingsStorage, password_slot_manager::PasswordSlotManager};
use crate::locksettings_storage::credential_response::CredentialVerification;
use crate::locksettings_storage::synthetic_password_crypto::{self as crypto, Secret};
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextUserManager};
use native_monitor_client::Monitor;
use native_framework::native_remote_callback_list::RemoteCallbackList;
use std::{collections::BTreeMap, sync::{Arc, Mutex}};

#[path = "weaver.rs"]
mod weaver;

const PROTECTOR_KEY_NAMESPACE: i32 = 103;
const HEX: &[u8; 16] = b"0123456789ABCDEF";

// No token producer yet: uninhabited entries prevent dummy secret/callback construction.
// This supplies no constant-empty query API.
enum PendingToken {}
/// Original SP references and object monitor, without crypto/hardware/database I/O.
pub struct SyntheticPasswordManager {
    _monitor: Monitor,
    _context: NativeApplicationContext,
    _storage: Arc<LockSettingsStorage>,
    _user_manager: Option<NativeContextUserManager>,
    password_slots: Mutex<PasswordSlotManager>,
    weaver: Mutex<Option<Arc<weaver::Weaver>>>,
    _listeners: Arc<RemoteCallbackList>,
    _tokens: BTreeMap<i32, BTreeMap<i64, PendingToken>>,
}
#[derive(Debug)]
pub(in crate::locksettings_storage) enum SpUnlockError {
    Original(native_framework::native_handler_runtime::CallbackFailure),
    Storage(native_framework::native_environment_root::Failure),
    KeyStore(native_framework::native_android_keystore_client::DecryptError),
    Crypto(crypto::CryptoFailure),
    Malformed(&'static str),
    Missing(&'static str),
    Pending(&'static str),
}
impl std::fmt::Display for SpUnlockError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Original(original) => std::fmt::Display::fmt(original, output),
            _ => std::fmt::Debug::fmt(self, output) }
    }
}
impl std::error::Error for SpUnlockError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Original(error) => Some(error),
            Self::Storage(error) => Some(error), Self::KeyStore(error) => Some(error),
            Self::Crypto(error) => Some(error), _ => None,
        }
    }
}

impl SpUnlockError {
    pub(in crate::locksettings_storage) fn into_callback_failure(self) -> native_framework::native_handler_runtime::CallbackFailure {
        match self { Self::Original(original) => original,
            other => native_framework::native_handler_runtime::CallbackFailure::new(other) }
    }
}

struct PasswordData {
    credential: i32,
    scrypt_cost: [u8; 3],
    salt: Vec<u8>,
    handle: Option<Vec<u8>>,
    pin_length: Option<i32>,
}

// The original PasswordData.fromBytes, including the Android 14 beta short
// cast and forwards-compatible optional pin field.
fn read_password_data(data: &[u8])
    -> Result<PasswordData, native_framework::native_handler_runtime::CallbackFailure> {
    use native_framework::native_throwable_sdk as throwable;
    use native_framework::native_handler_runtime::CallbackFailure;
    fn take<'a>(data: &mut &'a [u8], size: usize) -> Result<&'a [u8], CallbackFailure> {
        if data.len() < size { return Err(throwable::buffer_underflow_failure()); }
        let (value, rest) = data.split_at(size);
        *data = rest;
        Ok(value)
    }
    fn integer(data: &mut &[u8]) -> Result<i32, CallbackFailure> {
        let bytes = take(data, 4)?;
        Ok(i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }
    fn array(data: &mut &[u8], size: i32) -> Result<Vec<u8>, CallbackFailure> {
        if size < 0 {
            return Err(throwable::negative_array_size_message(Some(
                &size.to_string().to_utf16_vec())));
        }
        // Original array allocation precedes ByteBuffer.get(dst), including a malformed
        // length that exceeds the remaining buffer. Preserve allocation/read failure order.
        let size = size as usize;
        let mut value = Vec::new();
        value.try_reserve_exact(size).map_err(|_| throwable::out_of_memory_failure())?;
        value.resize(size, 0);
        value.copy_from_slice(take(data, size)?);
        Ok(value)
    }
    let mut data = data;
    let credential = integer(&mut data)? as i16 as i32;
    let scrypt_cost = [take(&mut data, 1)?[0], take(&mut data, 1)?[0], take(&mut data, 1)?[0]];
    let salt_length = integer(&mut data)?;
    let salt = array(&mut data, salt_length)?;
    let handle_length = integer(&mut data)?;
    // Original non-positive handle length is null, not a NegativeArraySizeException.
    let handle = if handle_length > 0 { Some(array(&mut data, handle_length)?) }
        else { None };
    let pin_length = if data.len() >= 4 { Some(integer(&mut data)?) } else { None };
    Ok(PasswordData { credential, scrypt_cost, salt, handle, pin_length })
}

impl PasswordData {
    fn encode(&self) -> Result<Vec<u8>, SpUnlockError> {
        let salt_length = i32::try_from(self.salt.len()).map_err(|_| SpUnlockError::Malformed("salt length"))?;
        let handle = self.handle.as_deref().unwrap_or_default();
        let handle_length = i32::try_from(handle.len()).map_err(|_| SpUnlockError::Malformed("handle length"))?;
        let mut result = Vec::new();
        result.extend_from_slice(&self.credential.to_be_bytes());
        result.extend_from_slice(&self.scrypt_cost);
        result.extend_from_slice(&salt_length.to_be_bytes());
        result.extend_from_slice(&self.salt);
        result.extend_from_slice(&handle_length.to_be_bytes());
        result.extend_from_slice(handle);
        result.extend_from_slice(&self.pin_length.unwrap_or(-1).to_be_bytes());
        Ok(result)
    }

    fn stretch_empty_credential(&self) -> Result<Secret, SpUnlockError> {
        if self.credential != -1 {
            return Err(SpUnlockError::Malformed("credential type does not match an empty LSKF"));
        }
        crypto::scrypt(b"default-password", &self.salt, self.scrypt_cost).map_err(SpUnlockError::Crypto)
    }
}

struct GateKeeperResponse {
    code: i32,
    timeout_ms: i32,
    needs_reenrollment: bool,
    payload: Option<Secret>,
}

fn gatekeeper_call(binder: &binder::SpIBinder, code: u32,
    write: impl FnOnce(binder::binder_impl::BorrowedParcel<'_>) -> Result<(), binder::StatusCode>)
    -> Result<GateKeeperResponse, SpUnlockError> {
    use binder::binder_impl::{FIRST_CALL_TRANSACTION, FLAG_CLEAR_BUF};
    use native_framework::native_binder_death::{failure::status_to_callback_failure, proxy};
    let descriptor = "android.service.gatekeeper.IGateKeeperService".to_utf16_vec();
    let reply = proxy::transact_with_descriptor(binder, &descriptor, FIRST_CALL_TRANSACTION + code,
        FLAG_CLEAR_BUF, true, write)
        .map_err(|error| SpUnlockError::Original(status_to_callback_failure(error)))?;
    if !reply.handled {
        return Err(SpUnlockError::Original(status_to_callback_failure(
            binder::StatusCode::UNKNOWN_TRANSACTION.into())));
    }
    let data = reply.parcel.as_ref().ok_or(SpUnlockError::Missing("GateKeeper reply"))?;
    proxy::read_native_aidl_exception(data.borrowed_ref())
        .map_err(|error| SpUnlockError::Original(status_to_callback_failure(error)))?;
    let parse = |error: binder::StatusCode|
        SpUnlockError::Original(status_to_callback_failure(error.into()));
    if data.read::<i32>().map_err(parse)? == 0 {
        return Err(SpUnlockError::Missing("GateKeeperResponse"));
    }
    let code = data.read::<i32>().map_err(parse)?;
    let mut response = GateKeeperResponse { code, timeout_ms: 0, needs_reenrollment: false, payload: None };
    match code {
        0 => {
            response.needs_reenrollment = data.read::<i32>().map_err(parse)? != 0;
            let length = data.read::<i32>().map_err(parse)?;
            if length > 0 {
                let value: Vec<u8> = data.read().map_err(parse)?;
                if value.len() != length as usize {
                    return Err(SpUnlockError::Malformed("GateKeeperResponse payload"));
                }
                response.payload = Some(Secret::new(value));
            }
        }
        1 => { response.timeout_ms = data.read::<i32>().map_err(parse)?; }
        _ => {}
    }
    Ok(response)
}

fn verify_gatekeeper_challenge(gatekeeper: &binder::SpIBinder, user: i32, challenge: i64,
    handle: &[u8], password: &Secret) -> Result<Option<GateKeeperResponse>, SpUnlockError> {
    let result = gatekeeper_call(gatekeeper, 2, |mut parcel| {
        parcel.write(&user)?;
        parcel.write(&challenge)?;
        parcel.write(handle)?;
        parcel.write(password.bytes())
    });
    match result {
        Err(SpUnlockError::Original(error))
            if native_framework::native_binder_death::is_remote_callback_failure(&error) => {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                "SyntheticPasswordManager", &format!("GateKeeper verification failed for user {user}: {error}"));
            Ok(None)
        }
        result => result.map(Some),
    }
}

/// The original raw SP and version remain paired until all dependent subkeys are derived.
pub(in crate::locksettings_storage) struct SyntheticPassword { pub(in crate::locksettings_storage) version: u8, secret: Secret }
pub(in crate::locksettings_storage) type CredentialUnlock = CredentialVerification<VerifiedCredential>;

pub(in crate::locksettings_storage) struct VerifiedCredential {
    pub(in crate::locksettings_storage) password: SyntheticPassword,
    // LockSettings retains the token only for this verification; it stays off the UI Binder.
    _hat: Secret,
}

pub(in crate::locksettings_storage) enum LskfCredential<'a> {
    Pattern(&'a [u8]),
    Pin(&'a [u8]),
    Password(&'a [u8]),
}

impl<'a> LskfCredential<'a> {
    fn type_and_bytes(&self) -> (i32, &'a [u8]) {
        match self {
            Self::Pattern(bytes) => (1, bytes),
            Self::Pin(bytes) => (3, bytes),
            Self::Password(bytes) => (4, bytes),
        }
    }
}

impl SyntheticPassword {
    pub(in crate::locksettings_storage) fn derive_subkey(&self, label: &[u8]) -> Result<Secret, SpUnlockError> {
        if self.version == 3 {
            crypto::derive_v3_subkey(self.secret.bytes(), label).map_err(SpUnlockError::Crypto)
        } else {
            crypto::personalized_hash(label, self.secret.bytes())
                .map(|bytes| Secret::new(bytes.to_vec())).map_err(SpUnlockError::Crypto)
        }
    }
    pub(in crate::locksettings_storage) fn raw(&self) -> &[u8] { self.secret.bytes() }

    fn create_with_escrow() -> Result<(Self, Vec<u8>, Secret), SpUnlockError> {
        let first = Secret::random(32).map_err(SpUnlockError::Crypto)?;
        let second = Secret::random(32).map_err(SpUnlockError::Crypto)?;
        let mut input = Secret::new(Vec::with_capacity(64));
        input.extend_from_slice(first.bytes());
        input.extend_from_slice(second.bytes());
        let mut raw = crypto::personalized_hash(b"sp-split", input.bytes())
            .map_err(SpUnlockError::Crypto)?;
        let mut encoded = Vec::with_capacity(raw.len() * 2);
        for byte in &mut raw {
            encoded.push(HEX[(*byte >> 4) as usize]);
            encoded.push(HEX[(*byte & 15) as usize]);
            unsafe { std::ptr::write_volatile(byte, 0); }
        }
        let sp = Self { version: 3, secret: Secret::new(encoded) };
        let encrypted = crypto::encrypt_personalized(sp.raw(), b"e0-encryption", first.bytes())
            .map_err(SpUnlockError::Crypto)?;
        Ok((sp, encrypted, second))
    }
}
impl SyntheticPasswordManager {
    pub(in crate::locksettings_storage) fn new(context: NativeApplicationContext, storage: Arc<LockSettingsStorage>,
        user_manager: Option<NativeContextUserManager>, password_slots: PasswordSlotManager) -> Self {
        Self { _monitor: Monitor::new(), _context: context, _storage: storage,
            _user_manager: user_manager, password_slots: Mutex::new(password_slots),
            weaver: Mutex::new(None),
            _listeners: RemoteCallbackList::new(), _tokens: BTreeMap::new() }
    }
    pub(in crate::locksettings_storage) fn monitor(&self) -> &Monitor { &self._monitor }

    pub(in crate::locksettings_storage) fn protector_alias(protector: i64) -> String {
        // Unlike the state filename, the original Keystore alias is unpadded.
        format!("synthetic_password_{:x}", protector as u64)
    }

    fn stretch_default_password() -> Secret {
        let mut password = vec![0; 32];
        password[..b"default-password".len()].copy_from_slice(b"default-password");
        Secret::new(password)
    }

    fn secret_from_secdiscardable(password: &Secret, secdiscardable: &[u8])
        -> Result<Secret, SpUnlockError> {
        let mut stretched = vec![0; 32 + 64];
        stretched[..32].copy_from_slice(password.bytes());
        let mut hashed = crypto::personalized_hash(b"secdiscardable-transform", secdiscardable)
            .map_err(SpUnlockError::Crypto)?;
        stretched[32..].copy_from_slice(&hashed);
        for byte in &mut hashed {
            unsafe { std::ptr::write_volatile(byte, 0); }
        }
        Ok(Secret::new(stretched))
    }

    fn verify_legacy_lskf(&self, gatekeeper: &binder::SpIBinder, protector: i64,
        user: i32, data: &mut PasswordData, stretched: &Secret)
        -> Result<(), SpUnlockError> {
        let handle = data.handle.as_deref().ok_or(SpUnlockError::Missing("GateKeeper handle"))?;
        let mut digest = crypto::personalized_hash(b"user-gk-authentication", stretched.bytes())
            .map_err(SpUnlockError::Crypto)?;
        let password = Secret::new(digest.to_vec());
        for byte in &mut digest {
            unsafe { std::ptr::write_volatile(byte, 0); }
        }
        let fake_user = user.wrapping_add(100_000);
        let verified = gatekeeper_call(gatekeeper, 2, |mut parcel| {
            parcel.write(&fake_user)?;
            parcel.write(&0i64)?;
            parcel.write(handle)?;
            parcel.write(password.bytes())
        })?;
        if verified.code != 0 {
            return Err(SpUnlockError::Malformed("GateKeeper rejected the old empty LSKF"));
        }
        if !verified.needs_reenrollment {
            return Ok(());
        }
        // An available FRP owner participates in the original enrollment update.
        // Keep using the already verified handle until that consumer is paired.
        if native_framework::native_framework_service_manager::get_service("persistent_data_block")
            .map_err(|error| SpUnlockError::Original(
                native_framework::native_handler_runtime::CallbackFailure::new(error)))?.is_some() {
            log_info("Keeping the verified GateKeeper handle pending FRP synchronization");
            return Ok(());
        }
        let enrolled = gatekeeper_call(gatekeeper, 0, |mut parcel| {
            parcel.write(&fake_user)?;
            parcel.write(handle)?;
            parcel.write(password.bytes())?;
            parcel.write(password.bytes())
        });
        if let Ok(GateKeeperResponse { code: 0, payload: Some(payload), .. }) = enrolled {
            data.handle = Some(payload.bytes().to_vec());
            self._storage.write_synthetic_password_state(user, protector, "pwd", &data.encode()?)
                .map_err(SpUnlockError::Original)?;
            self._storage.sync_synthetic_password_state(user).map_err(SpUnlockError::Original)?;
        } else {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                "SyntheticPasswordManager", &format!("Fail to re-enroll user password for user {user}"));
        }
        Ok(())
    }

    /// Creates the original v3 synthetic password, escrow files and no-LSKF
    /// protector. Must be called only with the same SP monitor held and no
    /// current protector ID. The returned ID is safe to publish after directory fsync.
    pub(in crate::locksettings_storage) fn create_unsecured_protector(&self, user: i32)
        -> Result<(i64, SyntheticPassword), SpUnlockError> {
        let (sp, encrypted_split, public_split) = SyntheticPassword::create_with_escrow()?;
        let protector = loop {
            let random = Secret::random(8).map_err(SpUnlockError::Crypto)?;
            let protector = i64::from_be_bytes(random.bytes().try_into().expect("8-byte protector ID"));
            if protector != 0 && self.load(user, protector, "spblob")?.is_none() {
                break protector;
            }
        };
        let stretched = Self::stretch_default_password();
        if let Some(hal) = self.weaver()? {
            let (slot, value) = self.enroll_weaver(&hal, &stretched)?;
            let result = weaver::protector_secret(&stretched, &value).and_then(|secret|
                self.store_unsecured_protector(user, protector, &sp, &encrypted_split, &public_split,
                    (weaver::STATE, &weaver::slot_record(slot)), &secret));
            if let Err(error) = result {
                // Preserve ownership if a failed file cleanup left an on-disk reference.
                if matches!(self._storage.read_weaver_slot_record(user, protector), Ok(None)) {
                    self.discard_weaver_slot(&hal, slot);
                }
                return Err(error);
            }
        } else {
            let secdiscardable = Secret::random(16 * 1024).map_err(SpUnlockError::Crypto)?;
            let secret = Self::secret_from_secdiscardable(&stretched, secdiscardable.bytes())?;
            self.store_unsecured_protector(user, protector, &sp, &encrypted_split, &public_split,
                ("secdis", secdiscardable.bytes()), &secret)?;
        }
        Ok((protector, sp))
    }

    #[allow(clippy::too_many_arguments)] // The protector commit uses this exact escrow, state and key.
    fn store_unsecured_protector(&self, user: i32, protector: i64, sp: &SyntheticPassword,
        encrypted_split: &[u8], public_split: &Secret, state: (&str, &[u8]),
        protector_secret: &Secret) -> Result<(), SpUnlockError> {
        let plaintext = Secret::new(crypto::encrypt_personalized(
            protector_secret.bytes(), b"application-id", sp.raw()).map_err(SpUnlockError::Crypto)?);
        let key = Secret::random(32).map_err(SpUnlockError::Crypto)?;
        let ciphertext = crypto::encrypt(key.bytes(), plaintext.bytes()).map_err(SpUnlockError::Crypto)?;
        let mut blob = Vec::with_capacity(ciphertext.len() + 2);
        blob.extend_from_slice(&[sp.version, 0]); // LSKF-based protector
        blob.extend_from_slice(&ciphertext);

        let key_store = native_framework::native_android_keystore_client::AndroidKeyStore::load(
            PROTECTOR_KEY_NAMESPACE);
        let alias = Self::protector_alias(protector).to_utf16_vec();
        match key_store.import_unsecured_sp_key(&alias, key.bytes(), true) {
            Ok(()) => log_info("Using rollback-resistant key"),
            Err((true, _checked)) => {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                    "SyntheticPasswordCrypto",
                    "Rollback-resistant keys unavailable. Falling back to non-rollback-resistant key");
                key_store.import_unsecured_sp_key(&alias, key.bytes(), false)
                    .map_err(|(_, error)| SpUnlockError::KeyStore(error))?;
            }
            Err((false, original)) => return Err(SpUnlockError::KeyStore(original)),
        }
        let storage = &self._storage;
        let store = (|| {
            storage.delete_synthetic_password_state(user, 0, "handle")?;
            storage.write_synthetic_password_state(user, 0, "e0", encrypted_split)?;
            storage.write_synthetic_password_state(user, 0, "p1", public_split.bytes())?;
            storage.write_synthetic_password_state(user, protector, state.0, state.1)?;
            storage.write_synthetic_password_state(user, protector, "spblob", &blob)?;
            storage.sync_synthetic_password_state(user)
        })();
        if let Err(original) = store {
            for name in ["spblob", state.0] {
                if let Err(error) = storage.delete_synthetic_password_state(user, protector, name) {
                    log_cleanup(user, &error);
                }
            }
            if let Err(error) = key_store.delete_entry(&alias) {
                log_cleanup(user, &error);
            }
            return Err(SpUnlockError::Original(original));
        }
        Ok(())
    }

    fn load(&self, user: i32, protector: i64, name: &str)
        -> Result<Option<Vec<u8>>, SpUnlockError> {
        self._storage.read_synthetic_password_state(user, protector, name)
            .map_err(SpUnlockError::Storage)
    }

    /// Original getCredentialType reads the nullable .pwd state. This method does not infer
    /// security from a lockscreen setting or from the presence of the encrypted SP blob.
    pub(in crate::locksettings_storage) fn credential_type(&self, protector: i64, user: i32)
        -> Result<i32, SpUnlockError> {
        if protector == 0 { return Ok(-1); }
        let Some(data) = self.load(user, protector, "pwd")? else { return Ok(-1); };
        read_password_data(&data).map(|data| data.credential).map_err(SpUnlockError::Original)
    }

    /// Unlock the persisted no-LSKF protector through its selected factor.
    pub(in crate::locksettings_storage) fn unlock_lskf_none(&self, gatekeeper: Option<&binder::SpIBinder>,
        protector: i64, user: i32)
        -> Result<SyntheticPassword, SpUnlockError> {
        if protector == 0 { return Err(SpUnlockError::Missing("LSKF protector id")); }
        let mut data = self.load(user, protector, "pwd")?.as_deref().map(read_password_data)
            .transpose().map_err(SpUnlockError::Original)?;
        let stretched = match &data {
            Some(data) => data.stretch_empty_credential()?,
            None => Self::stretch_default_password(),
        };
        let protector_secret = match self.verify_weaver(user, protector, &stretched)? {
            Some(weaver::Verification::Verified(value)) => weaver::protector_secret(&stretched, &value)?,
            Some(_) => return Err(SpUnlockError::Missing("Weaver rejected the empty LSKF")),
            None => {
                if let Some(data) = data.as_mut().filter(|data| data.handle.is_some()) {
                    let gatekeeper = gatekeeper.ok_or(SpUnlockError::Missing("GateKeeper interface"))?;
                    self.verify_legacy_lskf(gatekeeper, protector, user, data, &stretched)?;
                }
                let secdiscardable = Secret::new(self.load(user, protector, "secdis")?
                    .ok_or(SpUnlockError::Missing("secdiscardable"))?);
                Self::secret_from_secdiscardable(&stretched, secdiscardable.bytes())?
            }
        };
        let password = self.unwrap_lskf_blob(protector, user, &protector_secret)?;
        if self.load(user, 0, "handle")?.is_some() {
            return Err(SpUnlockError::Pending("SP GateKeeper verifyChallenge/re-enroll"));
        }
        Ok(password)
    }

    /// Gatekeeper authenticates the user's LSKF first. The real user's challenge
    /// is verified only after both layers of the same persisted SP decrypt.
    /// The caller serializes this with protector updates under the SP monitor.
    pub(in crate::locksettings_storage) fn unlock_secured_lskf(
        &self, gatekeeper: &binder::SpIBinder, protector: i64, user: i32,
        credential: LskfCredential<'_>, challenge: i64,
        progress: impl FnOnce() -> Result<(), SpUnlockError>,
    ) -> Result<CredentialUnlock, SpUnlockError> {
        if protector == 0 {
            return Ok(CredentialUnlock::Rejected);
        }
        let Some(bytes) = self.load(user, protector, "pwd")? else {
            return Ok(CredentialUnlock::Rejected);
        };
        let mut data = read_password_data(&bytes).map_err(SpUnlockError::Original)?;
        let (credential_type, credential) = credential.type_and_bytes();
        let legacy_matches = data.credential == 2 && matches!(credential_type, 3 | 4);
        if data.credential != credential_type && !legacy_matches {
            return Ok(CredentialUnlock::Rejected);
        }
        let stretched = crypto::scrypt(credential, &data.salt, data.scrypt_cost)
            .map_err(SpUnlockError::Crypto)?;
        if let Some(verification) = self.verify_weaver(user, protector, &stretched)? {
            let value = match verification {
                weaver::Verification::Verified(value) => value,
                weaver::Verification::Retry(timeout) => return Ok(CredentialUnlock::Retry(timeout)),
                weaver::Verification::Rejected => return Ok(CredentialUnlock::Rejected),
            };
            progress()?;
            let protector_secret = weaver::protector_secret(&stretched, &value)?;
            let password = self.unwrap_lskf_blob(protector, user, &protector_secret)?;
            return self.verify_sp_challenge(gatekeeper, user, challenge, password);
        }
        let Some(handle) = data.handle.as_deref() else {
            return Ok(CredentialUnlock::Rejected);
        };
        let mut digest = crypto::personalized_hash(b"user-gk-authentication", stretched.bytes())
            .map_err(SpUnlockError::Crypto)?;
        let secret = Secret::new(digest.to_vec());
        for byte in &mut digest {
            unsafe { std::ptr::write_volatile(byte, 0); }
        }
        let fake_user = user.wrapping_add(100_000);
        let Some(response) = verify_gatekeeper_challenge(gatekeeper, fake_user, 0, handle, &secret)? else {
            return Ok(CredentialUnlock::Rejected);
        };
        match response.code {
            0 => (),
            1 => return Ok(CredentialUnlock::Retry(response.timeout_ms)),
            _ => return Ok(CredentialUnlock::Rejected),
        }
        if response.needs_reenrollment {
            self.reenroll_lskf(gatekeeper, protector, user, credential_type, &mut data, &secret)?;
        }
        let Some(secdiscardable) = self.load(user, protector, "secdis")? else {
            return Ok(CredentialUnlock::Rejected);
        };
        let secdiscardable = Secret::new(secdiscardable);
        progress()?;
        let protector_secret = Self::secret_from_secdiscardable(&stretched, secdiscardable.bytes())?;
        let password = self.unwrap_lskf_blob(protector, user, &protector_secret)?;
        self.verify_sp_challenge(gatekeeper, user, challenge, password)
    }

    fn reenroll_lskf(
        &self, gatekeeper: &binder::SpIBinder, protector: i64, user: i32,
        credential_type: i32, data: &mut PasswordData, password: &Secret,
    ) -> Result<(), SpUnlockError> {
        // The original FRP owner must be paired before changing the active
        // handle on products where this protector has a second consumer.
        if native_framework::native_framework_service_manager::get_service("persistent_data_block")
            .map_err(|error| SpUnlockError::Original(
                native_framework::native_handler_runtime::CallbackFailure::new(error)))?.is_some() {
            return Err(SpUnlockError::Pending("FRP credential reenrollment synchronization"));
        }
        let handle = data.handle.as_deref().ok_or(SpUnlockError::Missing("GateKeeper handle"))?;
        let enrolled = gatekeeper_call(gatekeeper, 0, |mut parcel| {
            parcel.write(&user.wrapping_add(100_000))?;
            parcel.write(handle)?;
            parcel.write(password.bytes())?;
            parcel.write(password.bytes())
        });
        if let Ok(GateKeeperResponse { code: 0, payload: Some(payload), .. }) = enrolled {
            data.handle = Some(payload.bytes().to_vec());
            data.credential = credential_type;
            self._storage.write_synthetic_password_state(user, protector, "pwd", &data.encode()?)
                .map_err(SpUnlockError::Original)?;
            self._storage.sync_synthetic_password_state(user).map_err(SpUnlockError::Original)?;
        } else {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                "SyntheticPasswordManager", &format!("Fail to re-enroll user password for user {user}"));
        }
        Ok(())
    }

    pub(in crate::locksettings_storage) fn verify_sp_challenge(
        &self, gatekeeper: &binder::SpIBinder, user: i32, challenge: i64,
        password: SyntheticPassword,
    ) -> Result<CredentialUnlock, SpUnlockError> {
        let gatekeeper_password = password.derive_subkey(b"sp-gk-authentication")?;
        loop {
            let Some(handle) = self.load(user, 0, "handle")? else {
                return Err(SpUnlockError::Missing("secured user synthetic-password handle"));
            };
            let Some(response) = verify_gatekeeper_challenge(gatekeeper, user, challenge,
                &handle, &gatekeeper_password)? else { return Ok(CredentialUnlock::Rejected); };
            match response.code {
                0 => (),
                1 => return Ok(CredentialUnlock::Retry(response.timeout_ms)),
                _ => {
                    native_framework::native_log_output::error(
                        native_framework::native_log_output::SYSTEM, "LockSettingsService",
                        "verifyChallenge with SP failed");
                    return Ok(CredentialUnlock::Rejected);
                }
            }
            if response.needs_reenrollment {
                let enrolled = gatekeeper_call(gatekeeper, 0, |mut parcel| {
                    parcel.write(&user)?;
                    parcel.write(&handle)?;
                    parcel.write(&handle)?;
                    parcel.write(gatekeeper_password.bytes())
                });
                if let Ok(GateKeeperResponse { code: 0, payload: Some(payload), .. }) = enrolled {
                    self._storage.write_synthetic_password_state(user, 0, "handle", payload.bytes())
                        .map_err(SpUnlockError::Original)?;
                    self._storage.sync_synthetic_password_state(user).map_err(SpUnlockError::Original)?;
                    continue;
                }
            }
            let hat = response.payload.ok_or(SpUnlockError::Missing("GateKeeper authentication token"))?;
            return Ok(CredentialUnlock::Verified(VerifiedCredential { password, _hat: hat }));
        }
    }

    fn unwrap_lskf_blob(&self, protector: i64, user: i32, protector_secret: &Secret)
        -> Result<SyntheticPassword, SpUnlockError> {
        let blob = self.load(user, protector, "spblob")?
            .ok_or(SpUnlockError::Missing("synthetic password blob"))?;
        if blob.len() < 2 { return Err(SpUnlockError::Malformed("synthetic password blob header")); }
        let version = blob[0];
        if !(1..=3).contains(&version) {
            return Err(SpUnlockError::Malformed("unknown synthetic password blob version"));
        }
        if blob[1] != 0 {
            return Err(SpUnlockError::Malformed("invalid LSKF protector type"));
        }
        if version == 1 {
            return Err(SpUnlockError::Pending("v1 SP blob reverse encryption/upgrade"));
        }
        // SyntheticPasswordCrypto.getKeyStore creates a fresh loaded namespace-103 instance.
        // It does not use LSS's distinct constructor-held AndroidKeyStore reference.
        let key_store = native_framework::native_android_keystore_client::AndroidKeyStore::load(
            PROTECTOR_KEY_NAMESPACE);
        let alias = Self::protector_alias(protector).to_utf16_vec();
        let outer = Secret::new(key_store.decrypt_sp_blob_outer(&alias, &blob[2..])
            .map_err(SpUnlockError::KeyStore)?);
        let secret = crypto::decrypt_software(protector_secret.bytes(), outer.bytes())
            .map_err(SpUnlockError::Crypto)?;
        Ok(SyntheticPassword { version, secret })
    }
}

fn log_info(message: &str) {
    native_framework::native_log_output::info(
        native_framework::native_log_output::SYSTEM, "SyntheticPasswordCrypto", message);
}

fn log_cleanup(user: i32, error: &dyn std::fmt::Display) {
    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
        "SyntheticPasswordManager", &format!("Could not remove incomplete protector for user {user}: {error}"));
}
