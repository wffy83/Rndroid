// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Thin C-ABI ownership of the shared Framework AndroidKeyStore; no copied cache or retry state.
use std::{ffi::c_void, ptr::NonNull};
extern "C" {
    fn native_android_keystore_load(namespace: i32) -> *mut c_void;
    fn native_android_keystore_release(store: *mut c_void);
    fn native_android_keystore_delete(store: *const c_void, alias: *const u16, length: usize) -> *mut c_void;
    fn native_android_keystore_decrypt(store: *const c_void, alias: *const u16,
        alias_length: usize, blob: *const u8, blob_length: usize, output: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize)) -> *mut c_void;
    fn native_android_keystore_import_unsecured_sp_key(store: *const c_void,
        alias: *const u16, alias_len: usize, material: *const u8, material_len: usize,
        rollback_resistant: bool, checked_exception: *mut bool) -> *mut c_void;
    fn native_android_keystore_decrypt_failure_release(error: *mut c_void);
    fn native_android_keystore_decrypt_failure_describe(error: *const c_void,
        output: *mut c_void, emit: unsafe extern "C" fn(*mut c_void, *const u8, usize));
    fn native_android_keystore_failure_is_key_store(error: *const c_void) -> bool;
    fn native_android_keystore_failure_message(error: *const c_void, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> bool;
    fn native_android_keystore_failure_release(error: *mut c_void);
    fn native_android_keystore_failure_cause_message(error: *const c_void, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> bool;
    fn native_android_keystore_failure_cause_code(error: *const c_void) -> i32;
}
/// One already-loaded AndroidKeyStore and its original per-instance KeyStore2.
pub struct AndroidKeyStore(NonNull<c_void>);
// Owner's namespace is immutable; its only mutable field uses the original getService monitor.
unsafe impl Send for AndroidKeyStore {}
unsafe impl Sync for AndroidKeyStore {}
impl AndroidKeyStore {
    /// engineLoad(null) selects -1; explicit AndroidKeyStoreLoadStoreParameter selects its value.
    /// Construction does not contact the daemon or start a thread.
    pub fn load(namespace: i32) -> Self {
        Self(NonNull::new(unsafe { native_android_keystore_load(namespace) }).expect("KeyStore allocation"))
    }
    /// Original initialized KeyStore.deleteEntry -> AndroidKeyStoreSpi.engineDeleteEntry.
    pub fn delete_entry(&self, alias: &[u16]) -> Result<(), DeleteError> {
        match NonNull::new(unsafe { native_android_keystore_delete(self.0.as_ptr(), alias.as_ptr(), alias.len()) }) {
            Some(error) => {
                let cause = unsafe { native_android_keystore_failure_is_key_store(error.as_ptr()) }
                    .then_some(KeyStoreCause(error));
                Err(DeleteError { raw: error, cause })
            },
            None => Ok(()),
        }
    }
    /// Same loaded namespace and KeyStore2 retry owner as deleteEntry. The outer SP blob
    /// layer is a Keystore AES/GCM operation; plaintext is copied before owner return.
    pub fn decrypt_sp_blob_outer(&self, alias: &[u16], blob: &[u8])
        -> Result<Vec<u8>, DecryptError> {
        unsafe extern "C" fn receive(output: *mut c_void, bytes: *const u8, length: usize) {
            *output.cast::<Vec<u8>>() = if length == 0 { Vec::new() }
                else { std::slice::from_raw_parts(bytes, length).to_vec() };
        }
        let mut plaintext = Vec::new();
        let error = unsafe { native_android_keystore_decrypt(self.0.as_ptr(), alias.as_ptr(),
            alias.len(), blob.as_ptr(), blob.len(), (&mut plaintext as *mut Vec<u8>).cast(),
            receive) };
        match NonNull::new(error) {
            Some(error) => Err(DecryptError(error)),
            None => Ok(plaintext),
        }
    }

    /// Sets the original decrypt-only SP key entry in this store's namespace.
    /// The Boolean on a failure identifies the original checked KeyStoreException catch.
    pub fn import_unsecured_sp_key(&self, alias: &[u16], material: &[u8], rollback_resistant: bool)
        -> Result<(), (bool, DecryptError)> {
        let mut checked = false;
        let failure = unsafe { native_android_keystore_import_unsecured_sp_key(self.0.as_ptr(),
            alias.as_ptr(), alias.len(), material.as_ptr(), material.len(), rollback_resistant,
            &mut checked) };
        match NonNull::new(failure) {
            None => Ok(()),
            Some(failure) => Err((checked, DecryptError(failure))),
        }
    }
}
/// Retains the producer-owned KeyStore2 failure through the caller's catch boundary.
#[derive(Debug)]
pub struct DecryptError(NonNull<c_void>);
unsafe impl Send for DecryptError {}
unsafe impl Sync for DecryptError {}
impl std::fmt::Display for DecryptError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        unsafe extern "C" fn receive(context: *mut c_void, bytes: *const u8, length: usize) {
            if length != 0 { (*context.cast::<Vec<u8>>()).extend_from_slice(
                std::slice::from_raw_parts(bytes, length)); }
        }
        let mut bytes = Vec::new();
        unsafe { native_android_keystore_decrypt_failure_describe(self.0.as_ptr(),
            (&mut bytes as *mut Vec<u8>).cast(), receive); }
        output.write_str(&String::from_utf8_lossy(&bytes))
    }
}
impl std::error::Error for DecryptError {}
impl Drop for DecryptError {
    fn drop(&mut self) { unsafe { native_android_keystore_decrypt_failure_release(self.0.as_ptr()); } }
}
impl Drop for AndroidKeyStore {
    fn drop(&mut self) { unsafe { native_android_keystore_release(self.0.as_ptr()); } }
}
/// Opaque original failure and causes retained in their allocating shared owner.
#[derive(Debug)]
pub struct DeleteError { raw: NonNull<c_void>, cause: Option<KeyStoreCause> }
// Immutable failure data; retained Thread failure payloads expressly support concurrent ownership.
unsafe impl Send for DeleteError {}
unsafe impl Sync for DeleteError {}
impl DeleteError {
    /// Only the checked java.security.KeyStoreException reaches ApplicationKeyStorage's catch.
    pub fn is_key_store_exception(&self) -> bool {
        self.cause.is_some()
    }
    /// Nullable original outer exception message, not a replacement rendering of its cause.
    pub fn message(&self) -> Option<Vec<u16>> {
        unsafe extern "C" fn receive(context: *mut c_void, text: *const u16, length: usize) {
            *context.cast::<Vec<u16>>() = std::slice::from_raw_parts(text, length).to_vec();
        }
        let mut message = Vec::new();
        if unsafe { native_android_keystore_failure_message(self.raw.as_ptr(),
            (&mut message as *mut Vec<u16>).cast(), receive) } { Some(message) } else { None }
    }
}
impl std::fmt::Display for DeleteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.message() {
            Some(message) => f.write_str(&String::from_utf16_lossy(&message)),
            None => f.write_str("AndroidKeyStore runtime failure (original cause retained)"),
        }
    }
}
impl std::error::Error for DeleteError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.cause.as_ref().map(|cause| cause as &(dyn std::error::Error + 'static))
    }
}
impl Drop for DeleteError {
    fn drop(&mut self) { unsafe { native_android_keystore_failure_release(self.raw.as_ptr()); } }
}

// Borrowed original android.security.KeyStoreException, strictly nested in DeleteError's
// lifetime. No Clone/ownership-transfer API: only the outer error releases the shared allocation.
#[derive(Debug)]
struct KeyStoreCause(NonNull<c_void>);
unsafe impl Send for KeyStoreCause {}
unsafe impl Sync for KeyStoreCause {}
impl std::fmt::Display for KeyStoreCause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        unsafe extern "C" fn receive(context: *mut c_void, text: *const u16, length: usize) {
            *context.cast::<Vec<u16>>() = std::slice::from_raw_parts(text, length).to_vec();
        }
        let mut message = Vec::new();
        let present = unsafe { native_android_keystore_failure_cause_message(self.0.as_ptr(),
            (&mut message as *mut Vec<u16>).cast(), receive) };
        if present { f.write_str(&String::from_utf16_lossy(&message)) } else { Ok(()) }
    }
}
// KeyStore2 does not chain its caught RemoteException/ServiceSpecificException.
impl std::error::Error for KeyStoreCause {}
impl DeleteError {
    /// Original inner android.security.KeyStoreException.getErrorCode, if this SPI failure
    /// wraps one. This is a platform internal code, not the public numeric error category.
    pub fn key_store_cause_code(&self) -> Option<i32> {
        self.cause.as_ref().map(|_| unsafe {
            native_android_keystore_failure_cause_code(self.raw.as_ptr())
        })
    }
}
