// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AudioManager's process-static getService and currently reached wired-device Binder call.

#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use native_utf16::EncodeUtf16 as _;
use binder::{ExceptionCode, SpIBinder, Status};
use crate::native_audio_device_attributes_client::AudioDeviceAttributes;
use native_binder_death::proxy;
use native_context_abi::StatusRef;
use once_cell::sync::Lazy;
use std::sync::Mutex;

const AUDIO_SERVICE: &str = "audio";
const DESCRIPTOR: &str = "android.media.IAudioService";
// Verified against the API-34 IAudioService generated Stub, not an ordinal guessed from AIDL.
const SET_WIRED_DEVICE_CONNECTION_STATE: u32 = 86;
// Declaration 43 in this tree's API-34 IAudioService AIDL (FIRST_CALL_TRANSACTION=1).
const GET_RINGER_MODE_EXTERNAL: u32 = 43;
// Same API-34 AIDL declaration order; getRingerModeExternal is 43 in that surface.
const GET_RINGTONE_PLAYER: u32 = 79;

static SERVICE: Lazy<Mutex<Option<SpIBinder>>> = Lazy::new(|| Mutex::new(None));

fn selected_audio_service() -> Result<Option<SpIBinder>, native_handler_runtime::CallbackFailure> {
    if let Some(cached) = SERVICE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
        return Ok(Some(cached));
    }
    // ServiceManager.getService runs outside the static slot. Java's unsynchronized sService
    // permits competing initial lookups; either result is the same published Binder authority.
    let found = native_framework_service_manager::get_service(AUDIO_SERVICE).map_err(|error| {
        native_binder_failure_sdk::status_to_callback_failure(Status::from_ndk_fields(
            error.exception_code, error.transaction_error, error.service_specific_error,
            Some(&error.message), None))
    })?;
    let previous = {
        let mut slot = SERVICE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::replace(&mut *slot, found.clone())
    };
    drop(previous);
    Ok(found)
}

fn audio_service() -> binder::Result<SpIBinder> {
    selected_audio_service().and_then(|service|
        service.ok_or_else(native_throwable_sdk::null_pointer_failure))
        .map_err(native_binder_failure_sdk::callback_failure_to_status)
}

fn view_feedback_service() -> Result<Option<SpIBinder>, native_handler_runtime::CallbackFailure> {
    let service = selected_audio_service()?;
    // The debug SystemUI profile defers AudioService. Silence only these View
    // feedback calls while the real service is unavailable on that profile.
    if service.is_none() {
        let property = |name| native_system_properties::get_boolean(name, false)
            .map_err(native_handler_runtime::CallbackFailure::new);
        if !(property("ro.debuggable")?
            && property("ro.boot.native_core_diagnostic_ams_ready")?
            && property("ro.boot.native_systemui_validation")?) {
            return Err(native_throwable_sdk::null_pointer_failure());
        }
    }
    Ok(service)
}

/// Original getRingerMode: lazy same process-static service, then tx43. A real
/// null service fails at the dereference; only RemoteException is rethrown.
pub fn ringer_mode() -> Result<i32, native_handler_runtime::CallbackFailure> {
    let service = selected_audio_service()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let result = (|| {
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(&service,
            &DESCRIPTOR.to_utf16_vec(), GET_RINGER_MODE_EXTERNAL,
            0, true, |_| Ok(()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .parcel.ok_or_else(|| native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "IAudioService getRingerModeExternal omitted its synchronous reply")))?;
        crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        Ok(native_binder_death::proxy::read_int(reply.borrowed_ref()))
    })();
    result.map_err(|failure| {
        if native_binder_death::is_remote_callback_failure(&failure) {
            native_binder_failure_sdk::rethrow_callback_failure_from_system_server(failure)
        } else { failure }
    })
}

/// Original AudioManager.preDispatchKeyEvent's exact API-34 uptime gate. It
/// does not consult an invented last-volume timestamp or eagerly fetch service.
pub fn pre_dispatch_key_event(key_code: i32, _stream: i32)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    if !matches!(key_code, 24 | 25 | 164) && 300 > native_handler_runtime::uptime_millis() as i64 {
        return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported, "AudioManager early-boot adjustSuggestedStreamVolume path is not paired")));
    }
    Ok(())
}

/// Original AudioManager navigation-repeat setting query. Its getService call
/// is inside the original RemoteException catch and uses the same class cache.
pub fn navigation_repeat_sound_effects_enabled() -> Result<bool, native_handler_runtime::CallbackFailure> {
    let result = (|| {
        let Some(service) = view_feedback_service()? else { return Ok(false); };
        let reply = proxy::transact_with_descriptor_typed(&service,
            &DESCRIPTOR.to_utf16_vec(), 168, 0, true, |_| Ok(()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?.parcel
            .ok_or_else(|| native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, "IAudioService navigation-repeat query omitted its reply")))?;
        crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        Ok(proxy::read_int(reply.borrowed_ref()) != 0)
    })();
    result.map_err(|failure| if native_binder_death::is_remote_callback_failure(&failure) {
        native_binder_failure_sdk::rethrow_callback_failure_from_system_server(failure)
    } else { failure })
}
/// Original playSoundEffect(effect,user), reached through the same cached
/// manager's construction-time Context device. No sound setting is invented
/// here: AudioService retains the original user setting and playback authority.
pub fn play_sound_effect(effect: i32, user: i32, original_context_device_id: i32)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    if !(0..16).contains(&effect) { return Ok(()); }
    if original_context_device_id != 0 {
        return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported, "AudioManager actual virtual-device audio policy is not paired")));
    }
    // The default-device branch of hasCustomPolicyVirtualDeviceContext returns
    // false before requesting VirtualDeviceManager. getService precedes try.
    let Some(service) = view_feedback_service()? else { return Ok(()); };
    proxy::transact_with_descriptor_typed(&service, &DESCRIPTOR.to_utf16_vec(),
        51, binder::binder_impl::FLAG_ONEWAY, false, |mut data| {
            data.write(&effect)?;
            data.write(&user)?;
            Ok(())
        }).map(|_| ()).map_err(native_binder_failure_sdk::status_to_callback_failure)
        .map_err(|failure| if native_binder_death::is_remote_callback_failure(&failure) {
            native_binder_failure_sdk::rethrow_callback_failure_from_system_server(failure)
        } else { failure })
}

/// Original IRingtonePlayer returned by this process-static AudioManager service.
/// This is only a protocol reference, not playback state or an AudioService replacement.
pub struct RingtonePlayer(SpIBinder);
impl RingtonePlayer {
    /// Original no-argument, oneway IRingtonePlayer.stopAsync transaction 7.
    pub fn stop_async(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        proxy::transact_with_descriptor_typed(&self.0,
            &"android.media.IRingtonePlayer".to_utf16_vec(), 7,
            binder::binder_impl::FLAG_ONEWAY, false, |_| Ok(()))
            .map(|_| ()).map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
}
/// Original AudioManager.getRingtonePlayer, including legal null and Remote-only rethrow.
/// The cached IAudioService is the same class-static object used by all other methods.
pub fn get_ringtone_player() -> Result<Option<RingtonePlayer>, native_handler_runtime::CallbackFailure> {
    let service = selected_audio_service()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let result: Result<Option<RingtonePlayer>, native_handler_runtime::CallbackFailure> = (|| {
        let reply = proxy::transact_with_descriptor_typed(&service,
            &DESCRIPTOR.to_utf16_vec(), GET_RINGTONE_PLAYER,
            0, true, |_| Ok(()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .parcel.ok_or_else(|| native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "IAudioService getRingtonePlayer omitted its synchronous reply")))?;
        crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        Ok(proxy::read_strong_binder(reply.borrowed_ref()).map(RingtonePlayer))
    })();
    result.map_err(|failure| {
        if native_binder_death::is_remote_callback_failure(&failure) {
            native_binder_failure_sdk::rethrow_callback_failure_from_system_server(failure)
        } else { failure }
    })
}

// This is only one in-flight AudioManager call frame. It owns no service authority or cache:
// the selected Binder comes from the process-static AudioManager.getService slot above.
struct PreparedWiredConnection {
    attributes: AudioDeviceAttributes,
    service: SpIBinder,
    state: i32,
}

fn prepare_wired_device_connection_state(native_type: i32, state: i32, address: &str,
    name: &str) -> binder::Result<PreparedWiredConnection> {
    // Java's int overload constructs Attributes before entering the typed overload's
    // getService. Retain both exact objects while Context evaluates mApplicationContext.
    let attributes = AudioDeviceAttributes::from_native_type(native_type,
        address.to_owned(), name.to_owned());
    let service = audio_service()?;
    Ok(PreparedWiredConnection { attributes, service, state })
}

fn commit_wired_device_connection_state(prepared: &PreparedWiredConnection,
    package: &str) -> binder::Result<()> {
    let descriptor = DESCRIPTOR.to_utf16_vec();
    let result = proxy::transact_with_descriptor(&prepared.service, &descriptor,
        SET_WIRED_DEVICE_CONNECTION_STATE, 0, true, |mut data| {
            prepared.attributes.write_typed_object(&mut data)?;
            data.write(&prepared.state)?;
            data.write(&package)
        });
    let reply = result.map_err(|error| {
        if native_binder_death::is_remote_aidl_exception_status(&error) {
            native_binder_death::remote_exception::rethrow_from_system_server(error)
        } else { error }
    })?.parcel.ok_or_else(|| Status::new_exception_str(ExceptionCode::BAD_PARCELABLE,
        Some("IAudioService.setWiredDeviceConnectionState returned no reply")))?;
    proxy::read_exception(reply.borrowed_ref()).map_err(|error| {
        if native_binder_death::is_remote_aidl_exception_status(&error) {
            native_binder_death::remote_exception::rethrow_from_system_server(error)
        } else { error }
    })
}

/// Constructs the one Attributes value and retains the selected AudioService Binder before the
/// caller evaluates its cached Application Context's op-package name.
///
/// # Safety
/// Nonempty string pointers must reference readable UTF-8 bytes. `output` must remain valid for
/// the synchronous `complete`; it must take ownership of a nonnull prepared handle on success,
/// and must not retain the borrowed `StatusRef` after returning.
#[no_mangle]
pub unsafe extern "C" fn native_audio_manager_prepare_wired_device_connection_state(
    native_type: i32, state: i32,
    address: *const u8, address_len: usize, name: *const u8, name_len: usize,
    output: *mut std::ffi::c_void,
    complete: unsafe extern "C" fn(*mut std::ffi::c_void, *mut std::ffi::c_void, StatusRef),
) {
    let decode = |pointer: *const u8, length: usize| -> binder::Result<String> {
        let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(pointer, length) };
        std::str::from_utf8(bytes).map_err(|_| Status::new_exception_str(
            ExceptionCode::ILLEGAL_ARGUMENT, Some("AudioManager string was not UTF-8")))
            .map(str::to_owned)
    };
    let result = (|| {
        let address = decode(address, address_len)?;
        let name = decode(name, name_len)?;
        prepare_wired_device_connection_state(native_type, state, &address, &name)
    })();
    match result {
        Ok(prepared) => {
            let status = Status::ok();
            complete(output, Box::into_raw(Box::new(prepared)).cast(), StatusRef::borrow(&status));
        }
        Err(status) => complete(output, std::ptr::null_mut(), StatusRef::borrow(&status)),
    }
}

/// Commits only the already-prepared call frame's Binder transaction after the package read.
///
/// # Safety
/// `prepared` must remain a live handle returned by `prepare`; `package` must point to readable
/// UTF-8 bytes when nonempty. `complete` synchronously consumes but must not retain `StatusRef`.
#[no_mangle]
pub unsafe extern "C" fn native_audio_manager_commit_wired_device_connection_state(
    prepared: *mut std::ffi::c_void, package: *const u8, package_len: usize,
    output: *mut std::ffi::c_void,
    complete: unsafe extern "C" fn(*mut std::ffi::c_void, StatusRef),
) {
    let result = (|| {
        let prepared = prepared.cast::<PreparedWiredConnection>().as_ref().ok_or_else(||
            Status::new_exception_str(ExceptionCode::NULL_POINTER,
                Some("AudioManager prepared wired connection is null")))?;
        let bytes = if package_len == 0 { &[] } else { std::slice::from_raw_parts(package, package_len) };
        let package = std::str::from_utf8(bytes).map_err(|_| Status::new_exception_str(
            ExceptionCode::ILLEGAL_ARGUMENT, Some("AudioManager package was not UTF-8")))?;
        commit_wired_device_connection_state(prepared, package)
    })();
    let status = result.err().unwrap_or_else(Status::ok);
    complete(output, StatusRef::borrow(&status));
}

/// Releases an uncommitted or already-committed private call frame, without further Binder work.
///
/// # Safety
/// `prepared` must be null or a live handle returned by `prepare`, released exactly once.
#[no_mangle]
pub unsafe extern "C" fn native_audio_manager_release_wired_device_connection_state(
    prepared: *mut std::ffi::c_void,
) {
    if !prepared.is_null() { drop(Box::from_raw(prepared.cast::<PreparedWiredConnection>())); }
}
