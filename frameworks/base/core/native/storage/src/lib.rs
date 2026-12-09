// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StorageManager's listener client and the existing API-34 listener-registration Binder wire.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_storage_listener_client;
#[cfg(not(native_framework_libcore))]
extern crate native_bundle;

#[cfg(native_framework_libcore)]
use crate::{native_binder_failure_sdk, native_binder_death};
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{
    Binder, BorrowedParcel, IBinderInternal, InterfaceClass, Remotable, TransactionCode,
    FIRST_CALL_TRANSACTION, Proxy,
};
use binder::{
    declare_binder_interface, BinderFeatures, FromIBinder, Interface, SpIBinder, Status,
    StatusCode, Strong,
};
use native_handler_runtime::HandlerExecutor;
use native_handler_runtime::CallbackFailure;
use native_file_path_client::FilePath;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_monitor_client::Monitor;
use std::ffi::CStr;
use std::fs::File;
use std::sync::{Arc, Mutex, Once};

mod storage_volume_build;
pub use storage_volume_build::{FrameworkVolumeBuildFacts, FrameworkVolumeDescriptionFacts,
    build_framework_storage_volume};
pub use storage_volume_build::{disk_description as storage_disk_description,
    volume_description as volume_info_description, environment_state as volume_environment_state};

/// API-34 DiskInfo value snapshot; the Storage service owns its shared mutable object.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct StorageDiskInfo {
    pub id: String,
    pub flags: i32,
    pub size: i64,
    pub label: Option<String>,
    pub volume_count: i32,
    pub sys_path: Option<String>,
}

impl StorageDiskInfo {
    /// The existing DiskInfo Parcelable layout used by IStorageEventListener.
    pub fn write_typed_object(&self, data: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        data.write(&1i32)?;
        data.write(&self.id)?;
        data.write(&self.flags)?;
        data.write(&self.size)?;
        data.write(&self.label)?;
        data.write(&self.volume_count)?;
        data.write(&self.sys_path)
    }
}

/// Native action-owner payload for DISK_SCANNED's EXTRA_DISK_ID and EXTRA_VOLUME_COUNT.
/// This is not a Java Bundle or a generic extras store; consumers use this same codec.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StorageDiskScanned {
    pub disk_id: String,
    pub volume_count: i32,
}

/// The StorageVolume fields observed by CacheQuotaServiceImpl, decoded from the complete
/// API-34 StorageVolume Parcelable returned by IStorageManager.getVolumeList.
#[derive(Clone, Debug)]
pub struct FrameworkStorageVolume {
    fs_uuid: Option<String>,
    path: FilePath,
    state: Option<String>,
}

/// Original `StorageVolume` value written by `IStorageManager.getVolumeList`. The Storage
/// service builds every field from its live `VolumeInfo` while holding its existing owner lock;
/// this shared Framework owner only serializes that value in the original Parcelable order.
#[derive(Clone, Debug)]
pub struct FrameworkStorageVolumeValue {
    pub id: Option<String>,
    pub path: FilePath,
    pub internal_path: FilePath,
    pub description: Option<String>,
    pub primary: bool,
    pub removable: bool,
    pub emulated: bool,
    pub externally_managed: bool,
    pub allow_mass_storage: bool,
    pub max_file_size: i64,
    pub owner_user_id: i32,
    /// Outer presence is mUuid; inner nullable String is `StorageManager.convert(mUuid)`.
    /// UUID_DEFAULT is present but converts to a null String8, unlike an absent mUuid.
    pub converted_uuid: Option<Option<String>>,
    pub fs_uuid: Option<String>,
    pub state: Option<String>,
}

impl FrameworkStorageVolumeValue {
    /// AIDL typed-array element presence followed by `StorageVolume.writeToParcel`.
    pub fn write_typed_object(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        native_binder_failure_sdk::write_int(parcel, 1)?;
        self.write_to_parcel(parcel)
    }

    /// The same StorageVolume Parcelable body, without AIDL's typed-object presence.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        let status = native_binder_failure_sdk::status_to_callback_failure;
        let string = |parcel: &mut BorrowedParcel<'_>, value: Option<&str>| {
            native_binder_death::proxy::write_string8_utf16(parcel,
                value.map(|value| value.to_utf16_vec()).as_deref())
                .map_err(status)
        };
        string(parcel, self.id.as_deref())?;
        native_binder_death::proxy::write_string8_utf16(parcel, Some(self.path.as_utf16()))
            .map_err(status)?;
        native_binder_death::proxy::write_string8_utf16(parcel, Some(self.internal_path.as_utf16()))
            .map_err(status)?;
        string(parcel, self.description.as_deref())?;
        for value in [self.primary, self.removable, self.emulated,
            self.externally_managed, self.allow_mass_storage] {
            native_binder_failure_sdk::write_int(parcel, i32::from(value))?;
        }
        native_binder_death::proxy::write_long(parcel, self.max_file_size).map_err(status)?;
        native_binder_death::proxy::write_string16(parcel,
            Some(&"android.os.UserHandle".to_utf16_vec())).map_err(status)?;
        native_binder_failure_sdk::write_int(parcel, self.owner_user_id)?;
        match self.converted_uuid.as_ref() {
            Some(uuid) => {
                native_binder_failure_sdk::write_int(parcel, 1)?;
                string(parcel, uuid.as_deref())?;
            }
            None => native_binder_failure_sdk::write_int(parcel, 0)?,
        }
        string(parcel, self.fs_uuid.as_deref())?;
        string(parcel, self.state.as_deref())
    }

    /// H_VOLUME_BROADCAST puts this exact immutable value into one original extras Bundle.
    /// StorageVolume has no Binder/FD fields, so the existing owner payload may carry its
    /// original Parcel bytes; this is not a replacement Bundle or Parcelable registry.
    pub fn broadcast_bundle_payload(&self) -> Result<Vec<u8>, CallbackFailure> {
        let failure = std::cell::RefCell::new(None);
        let write = |parcel: &mut BorrowedParcel<'_>| match self.write_to_parcel(parcel) {
            Ok(()) => Ok(()),
            Err(error) => { *failure.borrow_mut() = Some(error); Err(StatusCode::UNKNOWN_ERROR) },
        };
        let result = crate::native_bundle::Bundle::from_original_typed_entries(&[
            crate::native_bundle::BundleWriteEntry {
                key: "android.os.storage.extra.STORAGE_VOLUME",
                value: crate::native_bundle::BundleWriteValue::Parcelable {
                    class_name: "android.os.storage.StorageVolume", write: &write,
                },
            },
        ]);
        if let Some(error) = failure.into_inner() { return Err(error); }
        let bundle = result?;
        let mut parcel = binder::binder_impl::Parcel::new();
        crate::native_bundle::Bundle::write_nullable(&mut parcel.borrowed(), Some(&bundle))
            .map_err(|error| native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        let bytes = parcel.marshal().map_err(|error|
            native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        let mut payload = Vec::with_capacity(bytes.len() + 4);
        payload.extend_from_slice(b"NSVB");
        payload.extend_from_slice(&bytes);
        Ok(payload)
    }
}

/// VolumeInfo.getBroadcastForEnvironment, API-34's original environment/action mapping.
pub fn volume_broadcast_action(environment: &str) -> Option<&'static str> {
    match environment {
        "unmounted" => Some("android.intent.action.MEDIA_UNMOUNTED"),
        "checking" => Some("android.intent.action.MEDIA_CHECKING"),
        "mounted" | "mounted_ro" => Some("android.intent.action.MEDIA_MOUNTED"),
        "ejecting" => Some("android.intent.action.MEDIA_EJECT"),
        "unmountable" => Some("android.intent.action.MEDIA_UNMOUNTABLE"),
        "removed" => Some("android.intent.action.MEDIA_REMOVED"),
        "bad_removal" => Some("android.intent.action.MEDIA_BAD_REMOVAL"),
        _ => None,
    }
}

/// Only H_VOLUME_BROADCAST's actual MEDIA actions use this original Bundle payload.
pub fn volume_broadcast_extras(action: Option<&str>, payload: &[u8])
    -> Result<Option<crate::native_bundle::Bundle>, CallbackFailure> {
    let admitted = ["unmounted", "checking", "mounted", "mounted_ro", "ejecting",
        "unmountable", "removed", "bad_removal"].iter()
        .any(|environment| volume_broadcast_action(environment) == action);
    if !admitted || !payload.starts_with(b"NSVB") { return Ok(None); }
    let code = |error: StatusCode| native_binder_failure_sdk::status_to_callback_failure(error.into());
    let parcel = binder::binder_impl::Parcel::unmarshal(&payload[4..]).map_err(code)?;
    let bundle = crate::native_bundle::Bundle::read_nullable(parcel.borrowed_ref()).map_err(code)?;
    if parcel.get_data_position() != parcel.get_data_size() {
        return Err(code(StatusCode::BAD_VALUE));
    }
    Ok(bundle)
}

impl FrameworkStorageVolume {
    /// StorageVolume.getUuid returns mFsUuid, not the converted mUuid.
    pub fn uuid(&self) -> Option<&str> { self.fs_uuid.as_deref() }

    /// StorageVolume.getDirectory returns null unless the original state is mounted/read-only.
    pub fn directory(&self) -> Option<&FilePath> {
        matches!(self.state.as_deref(), Some("mounted" | "mounted_ro")).then_some(&self.path)
    }

    /// Original hidden getPathFile is unconditional, unlike getDirectory.
    pub fn path_file(&self) -> &FilePath { &self.path }
}

impl StorageDiskScanned {
    pub fn encode(&self) -> Result<Vec<u8>, StatusCode> {
        let mut parcel = binder::binder_impl::Parcel::new();
        parcel.write(&self.disk_id)?;
        parcel.write(&self.volume_count)?;
        parcel.marshal()
    }

    pub fn decode(payload: &[u8]) -> Result<Self, StatusCode> {
        let parcel = binder::binder_impl::Parcel::unmarshal(payload)?;
        let result = Self {
            disk_id: parcel.read()?,
            volume_count: parcel.read()?,
        };
        if parcel.get_data_position() != parcel.get_data_size() {
            return Err(StatusCode::BAD_VALUE);
        }
        Ok(result)
    }
}

/// Original reached mount transactions: listener/user-key/checkpoint queries and the
/// cloud-provider update producer. Other transactions remain unknown, never fake successes.
pub trait StorageListenerRegistrar: Interface {
    fn get_volume_list(&self, user_id: i32, calling_package: Option<&str>, flags: i32)
        -> Result<Option<Vec<Option<FrameworkStorageVolumeValue>>>, CallbackFailure>;
    fn get_volumes(&self, flags: i32)
        -> Result<StorageVolumeInfoArray, CallbackFailure>;
    fn get_volume_records(&self, flags: i32)
        -> Result<StorageVolumeRecordArray, CallbackFailure>;
    fn register_listener(&self, listener: &SpIBinder) -> binder::Result<()>;
    fn unregister_listener(&self, listener: &SpIBinder) -> binder::Result<()>;
    fn is_user_key_unlocked(&self, user_id: i32) -> binder::Result<bool>;
    /// IStorageManager.unlockUserKey transaction 63, including STORAGE_INTERNAL enforcement.
    fn unlock_user_key(&self, user_id: i32, serial_number: i32, secret: &[u8])
        -> binder::Result<()>;
    /// IStorageManager.setUserKeyProtection transaction 70.
    fn set_user_key_protection(&self, user_id: i32, secret: Option<&[u8]>)
        -> binder::Result<()>;
    fn supports_checkpoint(&self) -> binder::Result<bool>;
    fn needs_checkpoint(&self) -> binder::Result<bool>;
    fn start_checkpoint(&self, tries: i32) -> binder::Result<()>;
    fn commit_changes(&self) -> binder::Result<()>;
    fn abort_changes(&self, message: &str, retry: bool) -> binder::Result<()>;
    /// Original IStorageManager transaction 96, including a nullable cloud authority.
    fn set_cloud_media_provider(&self, authority: Option<&str>) -> binder::Result<()>;
}

declare_binder_interface! {
    StorageListenerRegistrar["android.os.storage.IStorageManager"] {
        native: BnStorageListenerRegistrar(registrar_transact),
        proxy: BpStorageListenerRegistrar {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure_volume_header,
    }
}

impl StorageListenerRegistrar for Binder<BnStorageListenerRegistrar> {
    fn get_volume_list(&self, user_id: i32, calling_package: Option<&str>, flags: i32)
        -> Result<Option<Vec<Option<FrameworkStorageVolumeValue>>>, CallbackFailure> {
        self.0.get_volume_list(user_id, calling_package, flags)
    }
    fn get_volumes(&self, flags: i32)
        -> Result<StorageVolumeInfoArray, CallbackFailure> {
        self.0.get_volumes(flags)
    }
    fn get_volume_records(&self, flags: i32)
        -> Result<StorageVolumeRecordArray, CallbackFailure> {
        self.0.get_volume_records(flags)
    }
    fn supports_checkpoint(&self) -> binder::Result<bool> { self.0.supports_checkpoint() }
    fn needs_checkpoint(&self) -> binder::Result<bool> { self.0.needs_checkpoint() }
    fn start_checkpoint(&self, tries: i32) -> binder::Result<()> { self.0.start_checkpoint(tries) }
    fn commit_changes(&self) -> binder::Result<()> { self.0.commit_changes() }
    fn abort_changes(&self, message: &str, retry: bool) -> binder::Result<()> {
        self.0.abort_changes(message, retry)
    }
    fn register_listener(&self, listener: &SpIBinder) -> binder::Result<()> {
        self.0.register_listener(listener)
    }
    fn unregister_listener(&self, listener: &SpIBinder) -> binder::Result<()> {
        self.0.unregister_listener(listener)
    }
    fn is_user_key_unlocked(&self, user_id: i32) -> binder::Result<bool> {
        self.0.is_user_key_unlocked(user_id)
    }
    fn unlock_user_key(&self, user_id: i32, serial_number: i32, secret: &[u8])
        -> binder::Result<()> {
        self.0.unlock_user_key(user_id, serial_number, secret)
    }
    fn set_user_key_protection(&self, user_id: i32, secret: Option<&[u8]>)
        -> binder::Result<()> {
        self.0.set_user_key_protection(user_id, secret)
    }
    fn set_cloud_media_provider(&self, authority: Option<&str>) -> binder::Result<()> {
        self.0.set_cloud_media_provider(authority)
    }
}

impl StorageListenerRegistrar for BpStorageListenerRegistrar {
    fn get_volume_records(&self, flags: i32)
        -> Result<StorageVolumeRecordArray, CallbackFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &"android.os.storage.IStorageManager".to_utf16_vec(),
            FIRST_CALL_TRANSACTION + 46, 0, true, |mut data|
                native_binder_failure_sdk::write_int(&mut data, flags))
            .map_err(|error| error.failure)?;
        let reply = reply.parcel.as_ref().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData,
                "IStorageManager.getVolumeRecords reply is absent")))?;
        native_binder_failure_sdk::read_exception(reply.borrowed_ref())
            .map_err(|error| error.failure)?;
        let parcel = reply.borrowed_ref();
        let count: i32 = parcel.read()
            .map_err(|code| native_binder_failure_sdk::status_to_callback_failure(code.into()))?;
        if count < 0 { return Ok(None); }
        let mut result: Vec<Option<Arc<dyn StorageVolumeRecordInfo>>> = Vec::new();
        for _ in 0..count {
            let record = StorageVolumeRecordValue::read(parcel)
                .map_err(|code| native_binder_failure_sdk::status_to_callback_failure(code.into()))?;
            result.push(record.map(|record| Arc::new(record) as Arc<dyn StorageVolumeRecordInfo>));
        }
        Ok(Some(result))
    }
    fn get_volume_list(&self, user_id: i32, calling_package: Option<&str>, flags: i32)
        -> Result<Option<Vec<Option<FrameworkStorageVolumeValue>>>, CallbackFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &"android.os.storage.IStorageManager".to_utf16_vec(),
            FIRST_CALL_TRANSACTION + 29, 0, true, |mut data| {
                native_binder_failure_sdk::write_int(&mut data, user_id)?;
                native_binder_death::proxy::write_string16(&mut data,
                    calling_package.map(|value| value.to_utf16_vec()).as_deref())
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                native_binder_failure_sdk::write_int(&mut data, flags)
            }).map_err(|error| error.failure)?;
        let reply = reply.parcel.as_ref().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData,
                "IStorageManager.getVolumeList reply is absent")))?;
        native_binder_failure_sdk::read_exception(reply.borrowed_ref())
            .map_err(|error| error.failure)?;
        let count = native_binder_death::proxy::read_int(reply.borrowed_ref());
        if count < 0 { return Ok(None); }
        let mut volumes = Vec::new();
        for _ in 0..count {
            volumes.push(read_framework_storage_volume_value(reply.borrowed_ref())?);
        }
        Ok(Some(volumes))
    }
    fn get_volumes(&self, flags: i32)
        -> Result<StorageVolumeInfoArray, CallbackFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &"android.os.storage.IStorageManager".to_utf16_vec(),
            FIRST_CALL_TRANSACTION + 45, 0, true, |mut data|
                native_binder_failure_sdk::write_int(&mut data, flags))
            .map_err(|error| error.failure)?;
        let reply = reply.parcel.as_ref().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData,
                "IStorageManager.getVolumes reply is absent")))?;
        native_binder_failure_sdk::read_exception(reply.borrowed_ref())
            .map_err(|error| error.failure)?;
        let count: i32 = reply.borrowed_ref().read()
            .map_err(|code| native_binder_failure_sdk::status_to_callback_failure(code.into()))?;
        if count < 0 { return Ok(None); }
        let mut result: Vec<Option<Arc<dyn StorageVolumeInfo>>> = Vec::new();
        for _ in 0..count {
            let value = read_volume(reply.borrowed_ref())
                .map_err(|code| native_binder_failure_sdk::status_to_callback_failure(code.into()))?;
            result.push(value.map(|value| Arc::new(value) as Arc<dyn StorageVolumeInfo>));
        }
        Ok(Some(result))
    }
    fn supports_checkpoint(&self) -> binder::Result<bool> {
        let reply = checkpoint_call(&self.binder, 84, |_| Ok(()))?;
        Ok(reply.read()?)
    }
    fn needs_checkpoint(&self) -> binder::Result<bool> {
        let reply = checkpoint_call(&self.binder, 86, |_| Ok(()))?;
        Ok(reply.read()?)
    }
    fn start_checkpoint(&self, tries: i32) -> binder::Result<()> {
        checkpoint_call(&self.binder, 85, |mut data| data.write(&tries)).map(|_| ())
    }
    fn commit_changes(&self) -> binder::Result<()> {
        checkpoint_call(&self.binder, 83, |_| Ok(())).map(|_| ())
    }
    fn abort_changes(&self, message: &str, retry: bool) -> binder::Result<()> {
        checkpoint_call(&self.binder, 87, |mut data| { data.write(message)?; data.write(&retry) }).map(|_| ())
    }
    fn register_listener(&self, listener: &SpIBinder) -> binder::Result<()> {
        registrar_call(&self.binder, FIRST_CALL_TRANSACTION, listener)
    }
    fn unregister_listener(&self, listener: &SpIBinder) -> binder::Result<()> {
        registrar_call(&self.binder, FIRST_CALL_TRANSACTION + 1, listener)
    }
    fn is_user_key_unlocked(&self, user_id: i32) -> binder::Result<bool> {
        // IStorageManager.aidl assigns this method explicit ID 65 (not source position).
        let reply = self.binder.transact(FIRST_CALL_TRANSACTION + 65, 0,
            |mut data| data.write(&user_id))?;
        let status: Status = reply.read()?;
        if !status.is_ok() { return Err(status); }
        Ok(reply.read()?)
    }
    fn unlock_user_key(&self, user_id: i32, serial_number: i32, secret: &[u8])
        -> binder::Result<()> {
        let reply = self.binder.transact(FIRST_CALL_TRANSACTION + 63, 0, |mut data| {
            data.write(&user_id)?;
            data.write(&serial_number)?;
            data.write(&secret.to_vec())
        })?;
        let status: Status = reply.read()?;
        if status.is_ok() { Ok(()) } else { Err(status) }
    }
    fn set_user_key_protection(&self, user_id: i32, secret: Option<&[u8]>)
        -> binder::Result<()> {
        let reply = self.binder.transact(FIRST_CALL_TRANSACTION + 70, 0, |mut data| {
            data.write(&user_id)?;
            match secret {
                Some(bytes) => data.write(bytes),
                None => data.write(&-1i32),
            }
        })?;
        let status: Status = reply.read()?;
        if status.is_ok() { Ok(()) } else { Err(status) }
    }
    fn set_cloud_media_provider(&self, authority: Option<&str>) -> binder::Result<()> {
        checkpoint_call(&self.binder, 96,
            |mut data| data.write(&authority.map(str::to_owned))).map(|_| ())
    }
}

fn checkpoint_call(binder: &SpIBinder, id: u32,
    write: impl FnOnce(BorrowedParcel<'_>) -> Result<(), StatusCode>)
    -> binder::Result<binder::binder_impl::Parcel> {
    let reply = binder.transact(FIRST_CALL_TRANSACTION + id, 0, write)?;
    let status: Status = reply.read()?;
    if !status.is_ok() { return Err(status); }
    Ok(reply)
}

/// Query the supplied canonical mount Binder without caching or changing caller identity.
/// Those policies belong to the original calling Framework class, not this wire client.
pub fn query_user_key_unlocked(mount: SpIBinder, user_id: i32) -> binder::Result<bool> {
    <dyn StorageListenerRegistrar>::try_from(mount)?.is_user_key_unlocked(user_id)
}

/// LSS's original IStorageManager Binder call, on the same canonical mount endpoint.
pub fn unlock_user_key(mount: SpIBinder, user_id: i32, serial_number: i32,
    secret: &[u8]) -> binder::Result<()> {
    <dyn StorageListenerRegistrar>::try_from(mount)?
        .unlock_user_key(user_id, serial_number, secret)
}

/// LockSettings uses the same live mount endpoint and Storage permission check.
pub fn set_user_key_protection(mount: SpIBinder, user_id: i32, secret: &[u8])
    -> binder::Result<()> {
    <dyn StorageListenerRegistrar>::try_from(mount)?.set_user_key_protection(user_id, Some(secret))
}

fn registrar_call(binder: &SpIBinder, code: u32, listener: &SpIBinder) -> binder::Result<()> {
    let reply = binder.transact(code, 0, |mut data| data.write(listener))?;
    let status: Status = reply.read()?;
    if status.is_ok() {
        Ok(())
    } else {
        Err(status)
    }
}

fn registrar_transact(
    service: &dyn StorageListenerRegistrar,
    code: TransactionCode,
    data: &BorrowedParcel<'_>,
    reply: &mut BorrowedParcel<'_>,
) -> Result<(), StatusCode> {
    if code == FIRST_CALL_TRANSACTION + 29 {
        return volume_transact(service, data, reply);
    }
    if code == FIRST_CALL_TRANSACTION + 46 {
        return records_transact(service, data, reply);
    }
    if code == FIRST_CALL_TRANSACTION + 45 {
        return volumes_transact(service, data, reply);
    }
    if matches!(code.checked_sub(FIRST_CALL_TRANSACTION), Some(83..=87)) {
        let id = code - FIRST_CALL_TRANSACTION;
        if id == 84 || id == 86 {
            no_trailing_data(data)?;
            return match if id == 84 { service.supports_checkpoint() } else { service.needs_checkpoint() } {
                Ok(value) => { reply.write(&Status::ok())?; reply.write(&value) }
                Err(error) => reply.write(&error),
            };
        }
        let result = match id {
            83 => { no_trailing_data(data)?; service.commit_changes() }
            85 => { let tries = data.read()?; no_trailing_data(data)?; service.start_checkpoint(tries) }
            87 => { let message: String = data.read()?; let retry = data.read()?;
                no_trailing_data(data)?; service.abort_changes(&message, retry) }
            _ => unreachable!(),
        };
        return reply.write(&result.err().unwrap_or_else(Status::ok));
    }
    if code == FIRST_CALL_TRANSACTION + 65 {
        let user_id = data.read()?;
        no_trailing_data(data)?;
        return match service.is_user_key_unlocked(user_id) {
            Ok(unlocked) => { reply.write(&Status::ok())?; reply.write(&unlocked) }
            Err(error) => reply.write(&error),
        };
    }
    if code == FIRST_CALL_TRANSACTION + 63 {
        let user_id: i32 = data.read()?;
        let serial_number: i32 = data.read()?;
        let secret: Vec<u8> = data.read()?;
        no_trailing_data(data)?;
        return reply.write(&service.unlock_user_key(user_id, serial_number, &secret)
            .err().unwrap_or_else(Status::ok));
    }
    if code == FIRST_CALL_TRANSACTION + 70 {
        let user_id = data.read()?;
        let mut secret: Option<Vec<u8>> = data.read()?;
        let result = no_trailing_data(data).map(|()|
            service.set_user_key_protection(user_id, secret.as_deref()));
        if let Some(bytes) = &mut secret {
            for byte in bytes {
                unsafe { std::ptr::write_volatile(byte, 0); }
            }
        }
        return reply.write(&result?.err().unwrap_or_else(Status::ok));
    }
    if code == FIRST_CALL_TRANSACTION + 96 {
        let authority: Option<String> = data.read()?;
        no_trailing_data(data)?;
        return reply.write(&service.set_cloud_media_provider(authority.as_deref())
            .err().unwrap_or_else(Status::ok));
    }
    if code != FIRST_CALL_TRANSACTION && code != FIRST_CALL_TRANSACTION + 1 {
        return Err(StatusCode::UNKNOWN_TRANSACTION);
    }
    let listener: SpIBinder = data.read()?;
    no_trailing_data(data)?;
    let result = if code == FIRST_CALL_TRANSACTION {
        service.register_listener(&listener)
    } else {
        service.unregister_listener(&listener)
    };
    reply.write(&result.err().unwrap_or_else(Status::ok))
}

fn volume_endpoint() -> Endpoint {
    Endpoint { binder_class: "com.android.server.StorageManagerService",
        method_name: "getVolumeList", transaction_code: (FIRST_CALL_TRANSACTION + 29) as i32,
        trace_name: Some("AIDL::java::IStorageManager::getVolumeList::server") }
}
fn records_endpoint() -> Endpoint {
    Endpoint { binder_class: "com.android.server.StorageManagerService",
        method_name: "getVolumeRecords", transaction_code: (FIRST_CALL_TRANSACTION + 46) as i32,
        trace_name: Some("AIDL::java::IStorageManager::getVolumeRecords::server") }
}
fn volumes_endpoint() -> Endpoint {
    Endpoint { binder_class: "com.android.server.StorageManagerService",
        method_name: "getVolumes", transaction_code: (FIRST_CALL_TRANSACTION + 45) as i32,
        trace_name: Some("AIDL::java::IStorageManager::getVolumes::server") }
}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
extern "C" fn before_volume_header(code: u32, _: *const std::ffi::c_void,
    _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    if code == FIRST_CALL_TRANSACTION + 29 {
        native_framework_binder_dispatch_client::preopen(volume_endpoint(), flags)
    } else if code == FIRST_CALL_TRANSACTION + 46 {
        native_framework_binder_dispatch_client::preopen(records_endpoint(), flags)
    } else if code == FIRST_CALL_TRANSACTION + 45 {
        native_framework_binder_dispatch_client::preopen(volumes_endpoint(), flags)
    } else { std::ptr::null_mut() }
}
fn configure_volume_header(class: InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_volume_header);
}
fn records_transact(service: &dyn StorageListenerRegistrar, data: &BorrowedParcel<'_>,
    reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let mut dispatch = Transaction::enter(records_endpoint())?;
    let result: Result<(), CallbackFailure> = (|| {
        let flags: i32 = data.read()
            .map_err(|code| native_binder_failure_sdk::status_to_callback_failure(code.into()))?;
        native_binder_failure_sdk::enforce_no_data_avail(data)?;
        let records = service.get_volume_records(flags)?;
        native_binder_death::proxy::write_no_exception(reply)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        native_binder_failure_sdk::write_int(reply, records.as_ref().map_or(-1, |records| records.len() as i32))?;
        if let Some(records) = records {
            for record in records {
                match record {
                    Some(record) => record.write_typed_object(reply)
                        .map_err(|code| native_binder_failure_sdk::status_to_callback_failure(code.into()))?,
                    None => native_binder_failure_sdk::write_int(reply, 0)?,
                }
            }
        }
        Ok(())
    })();
    if let Err(original) = result {
        // Same live transaction/session, current thread, synchronous recovery only.
        return match unsafe { native_binder_failure_sdk::recover_callback_failure(
            dispatch.platform_session(), original, reply) } {
            Ok(Ok(())) => { dispatch.finish(data, reply); Ok(()) },
            Ok(Err(code)) => Err(code),
            Err(original) => std::panic::panic_any(original),
        };
    }
    dispatch.finish(data, reply);
    Ok(())
}
fn volumes_transact(service: &dyn StorageListenerRegistrar, data: &BorrowedParcel<'_>,
    reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let mut dispatch = Transaction::enter(volumes_endpoint())?;
    let result: Result<(), CallbackFailure> = (|| {
        let flags: i32 = data.read()
            .map_err(|code| native_binder_failure_sdk::status_to_callback_failure(code.into()))?;
        native_binder_failure_sdk::enforce_no_data_avail(data)?;
        let volumes = service.get_volumes(flags)?;
        native_binder_death::proxy::write_no_exception(reply)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        native_binder_failure_sdk::write_int(reply, volumes.as_ref().map_or(-1, |volumes| volumes.len() as i32))?;
        if let Some(volumes) = volumes {
            for volume in volumes {
                match volume {
                    Some(volume) => volume.write_typed_object(reply)?,
                    None => native_binder_failure_sdk::write_int(reply, 0)?,
                }
            }
        }
        Ok(())
    })();
    if let Err(original) = result {
        // Same live current-thread scope, including errors in typed-array encoding.
        return match unsafe { native_binder_failure_sdk::recover_callback_failure(
            dispatch.platform_session(), original, reply) } {
            Ok(Ok(())) => { dispatch.finish(data, reply); Ok(()) },
            Ok(Err(code)) => Err(code),
            Err(original) => std::panic::panic_any(original),
        };
    }
    dispatch.finish(data, reply);
    Ok(())
}
fn volume_transact(service: &dyn StorageListenerRegistrar, data: &BorrowedParcel<'_>,
    reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let mut dispatch = Transaction::enter(volume_endpoint())?;
    let result: Result<(), CallbackFailure> = (|| {
        let user_id = native_binder_death::proxy::read_int(data);
        let package = native_binder_death::proxy::read_string16(data)
            .map(|value| String::from_utf16(&value).map_err(CallbackFailure::new)).transpose()?;
        let flags = native_binder_death::proxy::read_int(data);
        native_binder_failure_sdk::enforce_no_data_avail(data)?;
        let volumes = service.get_volume_list(user_id, package.as_deref(), flags)?;
        native_binder_death::proxy::write_no_exception(reply)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        native_binder_failure_sdk::write_int(reply,
            volumes.as_ref().map_or(-1, |values| values.len() as i32))?;
        if let Some(volumes) = volumes {
            for volume in volumes {
                match volume {
                    Some(volume) => volume.write_typed_object(reply)?,
                    None => native_binder_failure_sdk::write_int(reply, 0)?,
                }
            }
        }
        Ok(())
    })();
    if let Err(original) = result {
        // Both calls borrow this thread's same live ingress/Parcel scope synchronously.
        return match unsafe { native_binder_failure_sdk::recover_callback_failure(
            dispatch.platform_session(), original, reply) } {
            Ok(Ok(())) => { dispatch.finish(data, reply); Ok(()) },
            Ok(Err(code)) => Err(code),
            Err(original) => std::panic::panic_any(original),
        };
    }
    dispatch.finish(data, reply);
    Ok(())
}

/// Opaque registration endpoint shared by the Storage owner and its local/remote clients.
pub fn listener_registrar_binder(
    service: impl StorageListenerRegistrar + Send + Sync + 'static,
) -> SpIBinder {
    BnStorageListenerRegistrar::new_binder(service, BinderFeatures::default()).as_binder()
}

/// Volume fields consumed by Package.StorageEventHelper. The remaining wire fields are decoded
/// and checked below, not mistaken for another owner's payload or reconstructed from a path.
#[derive(Clone, Debug)]
pub struct StorageVolumeEvent {
    pub id: String,
    pub volume_type: i32,
    pub state: i32,
    pub fs_uuid: Option<String>,
    pub path: Option<String>,
    pub old_state: i32,
    pub new_state: i32,
    pub fs_label: Option<String>,
    pub disk: Option<StorageDiskInfo>,
}

/// VolumeInfo references returned by the original local Binder path are live objects, not
/// serialized copies. Only the currently consumed accessors are exposed here. Remote replies
/// must implement the entire original parcel; no unknown fields are filled with zero values.
pub trait StorageVolumeInfo: Send + Sync {
    fn id(&self) -> &str;
    fn volume_type(&self) -> Result<i32, CallbackFailure>;
    fn state(&self) -> Result<i32, CallbackFailure>;
    fn path(&self) -> Option<String>;
    fn fs_uuid(&self) -> Option<String>;
    fn description(&self) -> Result<Option<String>, CallbackFailure>;
    fn disk_description(&self) -> Result<Option<String>, CallbackFailure>;
    fn write_typed_object(&self, _reply: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "NativeBoundary: this partial VolumeInfo event is not an outgoing Parcelable")))
    }
}

/// Serialization fields borrowed from the actual VolumeInfo, not a volume-query substitute.
pub struct StorageVolumeInfoParcel {
    pub id: String,
    pub volume_type: i32,
    pub disk: Option<StorageDiskInfo>,
    pub part_guid: Option<String>,
    pub mount_flags: i32,
    pub mount_user_id: i32,
    pub state: i32,
    pub fs_type: Option<String>,
    pub fs_uuid: Option<String>,
    pub fs_label: Option<String>,
    pub path: Option<String>,
    pub internal_path: Option<String>,
}
impl StorageVolumeInfoParcel {
    /// Original VolumeInfo.writeToParcel order, including DiskInfo's different String16 form.
    pub fn write_typed_object(&self, parcel: &mut BorrowedParcel<'_>)
        -> Result<(), CallbackFailure> {
        let string8 = |parcel: &mut BorrowedParcel<'_>, value: Option<&str>| {
            native_binder_death::proxy::write_string8_utf16(parcel,
                value.map(|value| value.to_utf16_vec()).as_deref())
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
        };
        native_binder_failure_sdk::write_int(parcel, 1)?;
        string8(parcel, Some(&self.id))?;
        native_binder_failure_sdk::write_int(parcel, self.volume_type)?;
        match self.disk.as_ref() {
            Some(disk) => disk.write_typed_object(parcel)
                .map_err(|code| native_binder_failure_sdk::status_to_callback_failure(code.into()))?,
            None => native_binder_failure_sdk::write_int(parcel, 0)?,
        }
        string8(parcel, self.part_guid.as_deref())?;
        native_binder_failure_sdk::write_int(parcel, self.mount_flags)?;
        native_binder_failure_sdk::write_int(parcel, self.mount_user_id)?;
        native_binder_failure_sdk::write_int(parcel, self.state)?;
        for value in [self.fs_type.as_deref(), self.fs_uuid.as_deref(), self.fs_label.as_deref(),
            self.path.as_deref(), self.internal_path.as_deref()] {
            string8(parcel, value)?;
        }
        Ok(())
    }
}
impl StorageVolumeInfo for StorageVolumeEvent {
    fn id(&self) -> &str { &self.id }
    fn volume_type(&self) -> Result<i32, CallbackFailure> { Ok(self.volume_type) }
    fn state(&self) -> Result<i32, CallbackFailure> { Ok(self.state) }
    fn path(&self) -> Option<String> { self.path.clone() }
    fn fs_uuid(&self) -> Option<String> { self.fs_uuid.clone() }
    fn description(&self) -> Result<Option<String>, CallbackFailure> {
        storage_volume_build::volume_description(&self.id, self.fs_label.as_deref())
    }
    fn disk_description(&self) -> Result<Option<String>, CallbackFailure> {
        match self.disk.as_ref() {
            Some(disk) => storage_volume_build::disk_description(disk.flags, disk.label.as_deref()),
            None => Ok(None),
        }
    }
}

/// Same local VolumeRecord allocation; remote creator retains all original parcel fields.
pub trait StorageVolumeRecordInfo: Send + Sync {
    fn fs_uuid(&self) -> Option<String>;
    fn nickname(&self) -> Option<String>;
    fn write_typed_object(&self, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode>;
}

/// Original nullable VolumeInfo[] and nullable typed-array elements.
pub type StorageVolumeInfoArray = Option<Vec<Option<Arc<dyn StorageVolumeInfo>>>>;
/// Original nullable VolumeRecord[] and nullable typed-array elements.
pub type StorageVolumeRecordArray = Option<Vec<Option<Arc<dyn StorageVolumeRecordInfo>>>>;

struct StorageVolumeRecordValue {
    volume_type: i32,
    fs_uuid: Option<String>,
    part_guid: Option<String>,
    nickname: Option<String>,
    user_flags: i32,
    created_millis: i64,
    last_seen_millis: i64,
    last_trim_millis: i64,
    last_bench_millis: i64,
}
impl StorageVolumeRecordValue {
    fn read(parcel: &BorrowedParcel<'_>) -> Result<Option<Self>, StatusCode> {
        if parcel.read::<i32>()? == 0 { return Ok(None); }
        Ok(Some(Self { volume_type: parcel.read()?, fs_uuid: parcel.read()?,
            part_guid: parcel.read()?, nickname: parcel.read()?, user_flags: parcel.read()?,
            created_millis: parcel.read()?, last_seen_millis: parcel.read()?,
            last_trim_millis: parcel.read()?, last_bench_millis: parcel.read()? }))
    }
}
impl StorageVolumeRecordInfo for StorageVolumeRecordValue {
    fn fs_uuid(&self) -> Option<String> { self.fs_uuid.clone() }
    fn nickname(&self) -> Option<String> { self.nickname.clone() }
    fn write_typed_object(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        parcel.write(&1_i32)?;
        parcel.write(&self.volume_type)?;
        parcel.write(&self.fs_uuid)?;
        parcel.write(&self.part_guid)?;
        parcel.write(&self.nickname)?;
        parcel.write(&self.user_flags)?;
        parcel.write(&self.created_millis)?;
        parcel.write(&self.last_seen_millis)?;
        parcel.write(&self.last_trim_millis)?;
        parcel.write(&self.last_bench_millis)
    }
}

pub trait StorageEventListener: Send + Sync + 'static {
    fn on_volume_state_changed(&self, event: Option<StorageVolumeEvent>) -> Result<(), String>;
    fn on_volume_forgotten(&self, fs_uuid: Option<String>) -> Result<(), String>;
}

pub struct NativeStorageManagerListenerClient {
    registrar: Strong<dyn StorageListenerRegistrar>,
    main_executor: HandlerExecutor,
    // StorageManager.mDelegates is guarded by its own reentrant Java monitor. Keep callbacks
    // accepted by registerListener for this Context-cached manager's lifetime; dropping the
    // manager does not call unregisterListener in the original implementation.
    delegate_monitor: Monitor,
    retained_listeners: Mutex<Vec<SpIBinder>>,
}

fn rethrow_storage_remote(original: CallbackFailure) -> CallbackFailure {
    if native_binder_death::is_remote_callback_failure(&original) {
        native_binder_failure_sdk::rethrow_callback_failure_from_system_server(original)
    } else { original }
}

/// The wire half of static StorageManager.getVolumeList. Its caller must first perform the
/// original fresh ServiceManager.getService("mount"), ActivityThread.currentOpPackageName and
/// UID-package fallback in that order. In particular, the Context-cached manager's retained
/// Binder is not a substitute for the static method's fresh lookup.
pub fn query_framework_storage_volumes(
    mount: SpIBinder, user_id: i32, calling_package: &str, flags: i32,
) -> Result<Option<Vec<Option<FrameworkStorageVolume>>>, CallbackFailure> {
    // Stub.asInterface must preserve a real local StorageManagerService object.
    let registrar = if !mount.is_remote() {
        mount.clone().into_interface::<dyn StorageListenerRegistrar>().ok()
    } else { None };
    let registrar = match registrar {
        Some(registrar) => registrar,
        None => Strong::new(Box::new(BpStorageListenerRegistrar::from_binder(mount)
            .map_err(|code| native_binder_failure_sdk::status_to_callback_failure(code.into()))?)
            as Box<dyn StorageListenerRegistrar>),
    };
    let volumes = registrar.get_volume_list(user_id, Some(calling_package), flags)?;
    Ok(volumes.map(|volumes| volumes.into_iter().map(|value| value.map(|value|
        FrameworkStorageVolume { fs_uuid: value.fs_uuid, path: value.path,
            state: value.state })).collect()))
}

impl NativeStorageManagerListenerClient {
    /// Original getWritablePrivateVolumes: same getVolumes(0), references and iteration order.
    /// A null array/element throws; an actual empty list remains empty, without an internal-
    /// volume requirement or a separately attached Package projection.
    pub fn writable_private_volumes(&self)
        -> Result<Vec<Arc<dyn StorageVolumeInfo>>, CallbackFailure> {
        let volumes = self.registrar.get_volumes(0).map_err(rethrow_storage_remote)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut result = Vec::new();
        for volume in volumes {
            let volume = volume.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if volume.volume_type()? == 1 && volume.state()? == 2 {
                result.push(volume);
            }
        }
        Ok(result)
    }
    /// Original findPrivateForEmulated calls the cached manager's real getVolumes method,
    /// including a local reentrant Binder call and any original query failure.
    pub fn find_private_for_emulated(&self, volume: &dyn StorageVolumeInfo)
        -> Result<Option<Arc<dyn StorageVolumeInfo>>, CallbackFailure> {
        let id = volume.id();
        let id = id.split_once(';').map_or(id, |(prefix, _)| prefix).replace("emulated", "private");
        self.find_volume_by_id(&id)
    }

    /// Original findRecordByUuid/getVolumeRecords, not a pre-fetched settings projection.
    pub fn find_record_by_uuid(&self, uuid: &str)
        -> Result<Option<Arc<dyn StorageVolumeRecordInfo>>, CallbackFailure> {
        let records = self.registrar.get_volume_records(0).map_err(rethrow_storage_remote)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        for record in records {
            let record = record.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if record.fs_uuid().as_deref() == Some(uuid) { return Ok(Some(record)); }
        }
        Ok(None)
    }

    /// Nickname first, then the two original getDescription evaluations, then DiskInfo.
    pub fn best_volume_description(&self, volume: &dyn StorageVolumeInfo)
        -> Result<Option<String>, CallbackFailure> {
        if let Some(uuid) = volume.fs_uuid().filter(|uuid| !uuid.is_empty()) {
            if let Some(record) = self.find_record_by_uuid(&uuid)? {
                if record.nickname().as_deref().map_or(false, |name| !name.is_empty()) {
                    return Ok(record.nickname());
                }
            }
        }
        if volume.description()?.as_deref().map_or(false, |name| !name.is_empty()) {
            return volume.description();
        }
        volume.disk_description()
    }
    /// Unpaired legacy volume-created consumer only. This supplied-reference helper is NOT
    /// the original getVolumes/exception path; getVolumeList uses the live getter above.
    pub fn find_private_for_emulated_in_snapshot(&self, emulated_id: &str,
        volumes: &[Arc<dyn StorageVolumeInfo>]) -> Option<Arc<dyn StorageVolumeInfo>> {
        let before_user = emulated_id.split_once(';').map_or(emulated_id, |(prefix, _)| prefix);
        let private_id = before_user.replace("emulated", "private");
        volumes.iter().find(|volume| volume.id() == private_id).cloned()
    }

    /// StorageManager.findVolumeById -> getVolumes(flags=0), retaining local VolumeInfo identity.
    pub fn find_volume_by_id(&self, id: &str)
        -> Result<Option<Arc<dyn StorageVolumeInfo>>, CallbackFailure> {
        let volumes = self.registrar.get_volumes(0).map_err(rethrow_storage_remote)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        for volume in volumes {
            let volume = volume.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if volume.id() == id { return Ok(Some(volume)); }
        }
        Ok(None)
    }

    /// Current SharedLibrariesImpl consumer: UUID_PRIVATE_INTERNAL -> ID_PRIVATE_INTERNAL.
    /// Missing volume is FileNotFound, while a null path remains null (not a guessed /data).
    pub fn find_private_internal_path(&self) -> Result<Option<String>, StoragePathError> {
        self.find_volume_by_id("private").map_err(StoragePathError::Original)?
            .map(|volume| volume.path())
            .ok_or_else(|| StoragePathError::NotFound("Failed to find a storage device for null".to_owned()))
    }
    pub fn new(mount: SpIBinder, main_executor: HandlerExecutor) -> Result<Self, String> {
        let registrar = <dyn StorageListenerRegistrar>::try_from(mount)
            .map_err(|error| format!("StorageManager mount descriptor rejected: {error}"))?;
        Ok(Self {
            registrar,
            main_executor,
            delegate_monitor: Monitor::new(),
            retained_listeners: Mutex::new(Vec::new()),
        })
    }

    pub fn register_listener(
        &self,
        listener: Arc<dyn StorageEventListener>,
    ) -> Result<StorageListenerRegistration, String> {
        let _delegates = self.delegate_monitor.enter();
        let binder = self.register_listener_binder(listener)?;
        Ok(StorageListenerRegistration {
            registrar: self.registrar.clone(),
            listener: binder,
        })
    }

    /// Original StorageManager.registerListener when the caller never invokes unregister.
    /// The same manager holds the delegate after the synchronous Binder registration, including
    /// when its caller's later constructor steps fail. No RAII unregister is introduced.
    pub fn register_listener_retained(
        &self,
        listener: Arc<dyn StorageEventListener>,
    ) -> Result<(), String> {
        let _delegates = self.delegate_monitor.enter();
        let binder = self.register_listener_binder(listener)?;
        self.retained_listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(binder);
        Ok(())
    }

    fn register_listener_binder(
        &self,
        listener: Arc<dyn StorageEventListener>,
    ) -> Result<SpIBinder, String> {
        // API 34 registerListener uses Context.getMainExecutor, backed by ActivityThread's
        // existing Handler, not a new Handler on the same Looper.
        let binder = Binder::new(StorageEventListenerDelegate {
            listener,
            executor: self.main_executor.clone(),
        })
        .as_binder();
        self.registrar
            .register_listener(&binder)
            .map_err(|error| format!("StorageManager registerListener failed: {error}"))?;
        Ok(binder)
    }
}

fn read_framework_storage_volume_value(
    data: &BorrowedParcel<'_>,
) -> Result<Option<FrameworkStorageVolumeValue>, CallbackFailure> {
    // AIDL writeTypedArray writes each element's presence before StorageVolume.writeToParcel.
    if native_binder_death::proxy::read_int(data) == 0 { return Ok(None); }
    let code = |error: StatusCode| native_binder_failure_sdk::status_to_callback_failure(error.into());
    let id = read_string8(data).map_err(code)?;
    let path_units = native_binder_death::proxy::read_string8_utf16(data);
    let path = FilePath::new(path_units.as_deref()).map_err(file_path_failure)?;
    let internal_units = native_binder_death::proxy::read_string8_utf16(data);
    let internal_path = FilePath::new(internal_units.as_deref()).map_err(file_path_failure)?;
    let remaining = (|| -> Result<FrameworkStorageVolumeValue, StatusCode> {
    let description = read_string8(data)?;
    let primary = data.read::<i32>()? != 0;
    let removable = data.read::<i32>()? != 0;
    let emulated = data.read::<i32>()? != 0;
    let externally_managed = data.read::<i32>()? != 0;
    let allow_mass_storage = data.read::<i32>()? != 0;
    let max_file_size = data.read()?;
    let owner_class: Option<String> = data.read()?; // Parcel.writeParcelable(UserHandle)
    if owner_class.as_deref() != Some("android.os.UserHandle") {
        return Err(StatusCode::BAD_VALUE);
    }
    let owner_user_id = data.read()?;
    let converted_uuid = if data.read::<i32>()? != 0 {
        // UUID_DEFAULT is present but StorageManager.convert(UUID_DEFAULT) writes null.
        Some(read_string8(data)?)
    } else { None };
    let fs_uuid = read_string8(data)?;
    let state = read_string8(data)?;
    Ok(FrameworkStorageVolumeValue { id, path, internal_path, description, primary, removable,
        emulated, externally_managed, allow_mass_storage, max_file_size, owner_user_id,
        converted_uuid, fs_uuid, state })
    })().map_err(code)?;
    Ok(Some(remaining))
}

/// Retains the actual libcore File constructor cause, rather than replacing it with a Status.
pub fn file_path_failure(error: native_file_path_client::PathError) -> CallbackFailure {
    match native_file_path_client::OperationError::from(error).into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(original) => CallbackFailure::new(original),
    }
}

#[derive(Debug)]
pub enum StoragePathError { Original(CallbackFailure), NotFound(String) }

pub struct StorageListenerRegistration {
    registrar: Strong<dyn StorageListenerRegistrar>,
    listener: SpIBinder,
}

impl Drop for StorageListenerRegistration {
    fn drop(&mut self) {
        if let Err(error) = self.registrar.unregister_listener(&self.listener) {
            log::error!("StorageManager unregisterListener failed: {error}");
        }
    }
}

enum ListenerEvent {
    Volume(Option<StorageVolumeEvent>),
    Forgotten(Option<String>),
    StorageState(Option<String>),
    DefaultNoOp,
}

struct StorageEventListenerDelegate {
    listener: Arc<dyn StorageEventListener>,
    executor: HandlerExecutor,
}

impl Remotable for StorageEventListenerDelegate {
    fn get_descriptor() -> &'static str {
        "android.os.storage.IStorageEventListener"
    }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            // The same once-only class lifetime as libbinder_rs's generated interface getter.
            CLASS = Some(InterfaceClass::new::<Binder<Self>>());
        });
        // SAFETY: INIT completed before this read; the class is never replaced or destroyed.
        unsafe { CLASS.unwrap() }
    }
    fn on_dump(&self, _file: &File, _args: &[&CStr]) -> Result<(), StatusCode> {
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }
    fn on_transact(
        &self,
        code: TransactionCode,
        data: &BorrowedParcel<'_>,
        _reply: &mut BorrowedParcel<'_>,
    ) -> Result<(), StatusCode> {
        let event = match code.checked_sub(FIRST_CALL_TRANSACTION) {
            Some(0) => {
                let _: bool = data.read()?;
                ListenerEvent::DefaultNoOp
            }
            Some(1) => {
                let path = data.read()?;
                for _ in 0..2 {
                    let _: Option<String> = data.read()?;
                }
                ListenerEvent::StorageState(path)
            }
            Some(2) => {
                let mut volume = read_volume(data)?;
                let old_state = data.read()?;
                let new_state = data.read()?;
                if let Some(volume) = &mut volume {
                    volume.old_state = old_state;
                    volume.new_state = new_state;
                }
                ListenerEvent::Volume(volume)
            }
            Some(3) => {
                if data.read::<i32>()? != 0 {
                    let _: i32 = data.read()?;
                    for _ in 0..3 {
                        let _: Option<String> = data.read()?;
                    }
                    let _: i32 = data.read()?;
                    for _ in 0..4 {
                        let _: i64 = data.read()?;
                    }
                }
                ListenerEvent::DefaultNoOp
            }
            Some(4) => ListenerEvent::Forgotten(data.read()?),
            Some(5) => {
                let _ = read_disk(data)?;
                let _: i32 = data.read()?;
                ListenerEvent::DefaultNoOp
            }
            Some(6) => {
                let _ = read_disk(data)?;
                ListenerEvent::DefaultNoOp
            }
            _ => return Err(StatusCode::UNKNOWN_TRANSACTION),
        };
        no_trailing_data(data)?;
        let listener = self.listener.clone();
        self.executor.execute(move || {
            let result = match event {
                ListenerEvent::Volume(volume) => {
                    let queries_volumes = volume.as_ref().map_or(false, |volume| {
                        volume.path.is_some() && matches!(volume.volume_type, 0 | 2 | 5)
                    });
                    listener.on_volume_state_changed(volume).and_then(|()| {
                        if queries_volumes { Err("StorageManager delegate reached getStorageVolumes without its completed mount query path".to_owned()) } else { Ok(()) }
                    })
                },
                ListenerEvent::Forgotten(uuid) => listener.on_volume_forgotten(uuid),
                ListenerEvent::StorageState(path) => {
                    if path.is_some() { Err("StorageManager delegate reached getStorageVolumes without its completed mount query path".to_owned()) } else { Ok(()) }
                },
                ListenerEvent::DefaultNoOp => Ok(()),
            };
            if let Err(error) = result { panic!("StorageEventListener callback failed: {error}"); }
        }).map_err(|_| StatusCode::DEAD_OBJECT)
    }
}

fn no_trailing_data(data: &BorrowedParcel<'_>) -> Result<(), StatusCode> {
    if data.get_data_position() == data.get_data_size() {
        Ok(())
    } else {
        Err(StatusCode::BAD_VALUE)
    }
}

fn read_disk(data: &BorrowedParcel<'_>) -> Result<Option<StorageDiskInfo>, StatusCode> {
    if data.read::<i32>()? != 0 {
        return Ok(Some(StorageDiskInfo { id: data.read()?, flags: data.read()?,
            size: data.read()?, label: data.read()?, volume_count: data.read()?,
            sys_path: data.read()? }));
    }
    Ok(None)
}

fn read_volume(data: &BorrowedParcel<'_>) -> Result<Option<StorageVolumeEvent>, StatusCode> {
    if data.read::<i32>()? == 0 {
        return Ok(None);
    }
    let id = read_string8(data)?.ok_or(StatusCode::UNEXPECTED_NULL)?;
    let volume_type = data.read()?;
    let disk = read_disk(data)?;
    let _ = read_string8(data)?; // partGuid
    let _: i32 = data.read()?; // mountFlags
    let _: i32 = data.read()?; // mountUserId
    let state = data.read()?;
    let _ = read_string8(data)?; // fsType
    let fs_uuid = read_string8(data)?;
    let fs_label = read_string8(data)?;
    let path = read_string8(data)?;
    let _ = read_string8(data)?; // internalPath
    Ok(Some(StorageVolumeEvent {
        id,
        volume_type,
        state,
        fs_uuid,
        path,
        old_state: 0,
        new_state: 0,
        fs_label,
        disk,
    }))
}

// VolumeInfo uses Parcel.writeString8, unlike DiskInfo/VolumeRecord and AIDL String's UTF-16
// wire. Consume the original padded byte representation through the native Parcel reader.
fn read_string8(data: &BorrowedParcel<'_>) -> Result<Option<String>, StatusCode> {
    let length: i32 = data.read()?;
    if length < 0 {
        return Ok(None);
    }
    let length = length as usize;
    let padded = length.checked_add(4).ok_or(StatusCode::BAD_VALUE)? & !3;
    if padded > (data.get_data_size() - data.get_data_position()) as usize {
        return Err(StatusCode::NOT_ENOUGH_DATA);
    }
    let mut bytes = Vec::with_capacity(padded);
    for _ in 0..padded / 4 {
        bytes.extend_from_slice(&data.read::<i32>()?.to_ne_bytes());
    }
    if bytes[length] != 0 {
        return Err(StatusCode::BAD_VALUE);
    }
    bytes.truncate(length);
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| StatusCode::BAD_VALUE)
}

