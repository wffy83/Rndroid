// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless client of StorageManager's original static helper and shared mount cache.
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
extern "C" {
    fn native_storage_manager_is_user_key_unlocked(user_id: i32, output: *mut bool) -> *mut c_void;
    fn native_storage_manager_compute_storage_cache_bytes(
        threshold_percent_high: i32,
        reserve_percent_high: i32,
        reserve_percent_low: i32,
        total_bytes: i64,
        usable_bytes: i64,
        threshold_low_bytes: i64,
    ) -> i64;
    fn native_storage_manager_get_volume_list(user_id: i32, flags: i32, context: *mut c_void,
        item: unsafe extern "C" fn(*mut c_void, bool, *const u8, usize,
            *const native_file_path_client::FileReference),
        finish: unsafe extern "C" fn(*mut c_void, bool, *mut c_void));
}

/// The two `StorageVolume` fields consumed by ExtServices after the complete original
/// Parcelable has been decoded by the one Framework StorageManager owner.
#[derive(Clone, Debug)]
pub struct StorageVolume {
    uuid: Option<String>,
    directory: Option<native_file_path_client::FilePath>,
}
impl StorageVolume {
    /// Original `StorageVolume.getUuid` (nullable).
    pub fn uuid(&self) -> Option<&str> { self.uuid.as_deref() }
    /// Original `StorageVolume.getDirectory` (null unless mounted or mounted read-only).
    pub fn directory(&self) -> Option<&native_file_path_client::FilePath> { self.directory.as_ref() }
}

/// Original static `StorageManager.getVolumeList(userId,flags)`: fresh mount lookup followed by
/// the current Application operation package or UID-package fallback, then transaction 29.
/// This is not the cached manager's Binder and it does not coerce remote failure to an empty list.
pub fn get_volume_list(user_id: i32, flags: i32)
    -> Result<Option<Vec<Option<StorageVolume>>>, CallbackFailure> {
    struct Output { volumes: Vec<Option<StorageVolume>>,
        result: Option<Result<bool, CallbackFailure>> }
    // API: M:android.os.storage.StorageManager#getStorageVolumes()
    unsafe extern "C" fn item(context: *mut c_void, present: bool, uuid: *const u8, uuid_len: usize,
        directory: *const native_file_path_client::FileReference) {
        let output = &mut *context.cast::<Output>();
        if !present { output.volumes.push(None); return; }
        // Both slices originate in live Rust Strings in the owner during this synchronous call.
        let text = |bytes: *const u8, length: usize| {
            (!bytes.is_null()).then(|| std::str::from_utf8_unchecked(
                std::slice::from_raw_parts(bytes, length)).to_owned())
        };
        output.volumes.push(Some(StorageVolume {
            uuid: text(uuid, uuid_len),
            directory: directory.as_ref().map(|reference|
                native_file_path_client::FilePath::from_borrowed_reference(reference)),
        }));
    }
    // API: M:android.os.storage.StorageManager#getStorageVolumes()
    unsafe extern "C" fn finish(context: *mut c_void, present: bool, original: *mut c_void) {
        let output = &mut *context.cast::<Output>();
        output.result = Some(if original.is_null() { Ok(present) }
            else { Err(CallbackFailure::from_owned_handle(original)) });
    }
    let mut output = Output { volumes: Vec::new(), result: None };
    unsafe { native_storage_manager_get_volume_list(user_id, flags,
        (&mut output as *mut Output).cast(), item, finish); }
    let present = output.result.expect("synchronous StorageManager volume result")?;
    Ok(present.then_some(output.volumes))
}

/// Values read live from the caller's Context in API-34 evaluation order.
#[derive(Clone, Copy, Debug)]
pub struct StorageCacheBytesSnapshot {
    /// `storage_threshold_percent_high` from DeviceConfig.
    pub threshold_percent_high: i32,
    /// `cache_reserve_percent_high` from DeviceConfig.
    pub reserve_percent_high: i32,
    /// `cache_reserve_percent_low` from DeviceConfig.
    pub reserve_percent_low: i32,
    /// `File.getTotalSpace` for the requested path.
    pub total_bytes: i64,
    /// `File.getUsableSpace` for the requested path.
    pub usable_bytes: i64,
    /// `StorageManager.getStorageLowBytes` for the same path.
    pub threshold_low_bytes: i64,
}

/// Calculates the original reserve without another owner caching or reordering live inputs.
pub fn compute_storage_cache_bytes(snapshot: StorageCacheBytesSnapshot) -> i64 {
    unsafe {
        native_storage_manager_compute_storage_cache_bytes(
            snapshot.threshold_percent_high,
            snapshot.reserve_percent_high,
            snapshot.reserve_percent_low,
            snapshot.total_bytes,
            snapshot.usable_bytes,
            snapshot.threshold_low_bytes,
        )
    }
}
/// Reads live Storage key state through the original Framework helper, including identity scope.
pub fn is_user_key_unlocked(user_id: i32) -> Result<bool, CallbackFailure> {
    let mut value = false;
    let error = unsafe { native_storage_manager_is_user_key_unlocked(user_id, &mut value) };
    if error.is_null() { Ok(value) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}
