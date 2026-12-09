// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow AudioManager client; ContextImpl owns the cached manager instance.

#![deny(missing_docs)]
#![deny(warnings)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_audio_manager_client;

use native_context_abi::StatusRef;
use std::ffi::c_void;
use std::ptr::NonNull;

/// Opaque SDK view of the same Context-cached AudioManager allocation. The
/// Context owner supplies public API callbacks; no APP owns Framework fields.
#[repr(C)]
#[derive(Clone)]
pub struct AudioManagerReference {
    /// Original cached object, not an independently allocated AudioManager.
    pub object: native_application_abi::SharedReference,
    /// Original AudioManager.getRingerMode, including the owned original error.
    pub ringer_mode: unsafe extern "C" fn(*const c_void, *mut i32) -> *mut c_void,
    /// Original user-scoped sound effect on the same cached manager.
    pub play_sound_effect_for_user: unsafe extern "C" fn(*const c_void, i32, i32) -> *mut c_void,
}
impl AudioManagerReference {
    /// Context.getSystemService(AudioManager.class) on the actual display Context.
    /// # Safety
    /// The argument is a complete Framework ContextImpl API result.
    pub unsafe fn from_context(context: &native_application_abi::Context) -> Self {
        extern "C" {
            fn native_context_sdk_audio_manager(context: *const c_void, output: *mut AudioManagerReference);
        }
        let mut output = std::mem::MaybeUninit::uninit();
        native_context_sdk_audio_manager(context.object.as_ptr(), output.as_mut_ptr());
        output.assume_init()
    }

    /// Original playSoundEffect(effect, user), including virtual-device routing.
    pub fn play_sound_effect(&self, effect: i32, user: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let failure = unsafe { (self.play_sound_effect_for_user)(self.object.as_ptr(), effect, user) };
        if failure.is_null() {
            Ok(())
        } else {
            Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// Reads the real service state, preserving its original lazy query/catch.
    pub fn get_ringer_mode(&self) -> Result<i32, native_handler_runtime::CallbackFailure> {
        let mut value = 0;
        let failure = unsafe { (self.ringer_mode)(self.object.as_ptr(), &mut value) };
        if failure.is_null() { Ok(value) } else {
            Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })
        }
    }
}

/// Same Context-cached AudioManager's in-platform View consumer. This facet
/// carries no service/cache state and is never a Rust ABI dependency of APPs.
pub trait AudioManagerForView: Send + Sync {
    /// Original preDispatchKeyEvent consumes only this event's current key code;
    /// scalar projection avoids an APP dependency on the Framework KeyEvent owner.
    fn pre_dispatch_key_event(&self, key_code: i32, stream: i32) -> Result<(), native_handler_runtime::CallbackFailure>;
    /// Original areNavigationRepeatSoundEffectsEnabled, including same sService.
    fn navigation_repeat_sound_effects_enabled(&self) -> Result<bool, native_handler_runtime::CallbackFailure>;
    /// Original playSoundEffect(effect, user), preserving this manager's device
    /// policy, range validation and Remote-only rethrow.
    fn play_sound_effect(&self, effect: i32, user: i32) -> Result<(), native_handler_runtime::CallbackFailure>;
}

extern "C" {
    fn native_audio_manager_prepare_wired_device_connection_state(
        native_type: i32, state: i32,
        address: *const u8, address_len: usize, name: *const u8, name_len: usize,
        output: *mut c_void,
        complete: unsafe extern "C" fn(*mut c_void, *mut c_void, StatusRef),
    );
    fn native_audio_manager_commit_wired_device_connection_state(
        prepared: *mut c_void, package: *const u8, package_len: usize,
        output: *mut c_void, complete: unsafe extern "C" fn(*mut c_void, StatusRef),
    );
    fn native_audio_manager_release_wired_device_connection_state(prepared: *mut c_void);
}

/// One private in-flight Java AudioManager call frame: the original Attributes instance and
/// the already-selected process-static AudioService Binder. This is not an authority or cache.
pub struct PreparedWiredConnection(NonNull<c_void>);

impl PreparedWiredConnection {
    /// Executes Binder tx86 only after the caller has evaluated mApplicationContext's package.
    pub fn commit(self, op_package_name: &str) -> binder::Result<()> {
        unsafe extern "C" fn complete(output: *mut c_void, status: StatusRef) {
            *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
        }
        let mut result = None;
        unsafe { native_audio_manager_commit_wired_device_connection_state(
            self.0.as_ptr(), op_package_name.as_ptr(), op_package_name.len(),
            (&mut result as *mut Option<binder::Result<()>>).cast(), complete) };
        result.expect("synchronous AudioManager prepared transaction")
    }
}

impl Drop for PreparedWiredConnection {
    fn drop(&mut self) {
        unsafe { native_audio_manager_release_wired_device_connection_state(self.0.as_ptr()) }
    }
}

/// Original `new AudioManager(context)` object stored by one Context CachedServiceFetcher.
pub struct AudioManager;

impl AudioManager {
    /// Constructs an instance without eagerly querying IAudioService.
    pub fn new() -> Self { Self }

    /// Constructs original Attributes, then runs process-static getService, returning the same
    /// selected objects to be committed after Context reads its captured Application package.
    pub fn prepare_wired_device_connection_state(&self, native_type: i32, state: i32,
        address: &str, name: &str) -> binder::Result<PreparedWiredConnection> {
        unsafe extern "C" fn complete(output: *mut c_void, prepared: *mut c_void,
            status: StatusRef) {
            let result = status.copy_result().map(|()| PreparedWiredConnection(
                NonNull::new(prepared).expect("successful AudioManager prepare returned null")));
            *output.cast::<Option<binder::Result<PreparedWiredConnection>>>() = Some(result);
        }
        let mut result = None;
        unsafe { native_audio_manager_prepare_wired_device_connection_state(
            native_type, state, address.as_ptr(), address.len(), name.as_ptr(), name.len(),
            (&mut result as *mut Option<binder::Result<PreparedWiredConnection>>).cast(), complete) };
        result.expect("synchronous AudioManager prepare result")
    }
}

impl Default for AudioManager {
    fn default() -> Self { Self::new() }
}
