// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityManager.java
// Copyright (C) 2007 The Android Open Source Project

//! Thin SDK for the real ActivityManager Singleton and the original asynchronous
//! UserSwitchObserver. Binder construction/dispatch/source live in Framework.
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
use binder::{binder_impl::BorrowedParcel, unstable_api::{AsNative, new_spibinder},
    BinderFeatures, SpIBinder, StatusCode};
use native_application_abi::Reference;
use native_binder_constructor_sdk::{BinderImplementation, TransactionMetadata};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit, sync::Arc};
use native_context_abi::StatusRef;

extern "C" {
    fn native_activity_manager_framework_is_low_ram_device_static_original(output: *mut bool) -> *mut c_void;
    fn native_activity_manager_sdk_current_user(output: *mut i32) -> *mut c_void;
    fn native_activity_manager_sdk_register_user_switch_observer(service: *mut c_void, observer: *mut c_void,
        name: *const u8, length: usize, present: bool) -> *mut c_void;
    fn native_activity_manager_framework_get_service(
        complete: unsafe extern "C" fn(*mut c_void, StatusRef, *mut binder::unstable_api::AIBinder),
        output: *mut c_void);
    // Existing Parcel public SDK operations; no private owner/static Rust ABI.
    fn native_framework_parcel_read_int(parcel: *const c_void) -> i32;
    fn native_framework_parcel_read_strong_binder(parcel: *const c_void) -> *mut c_void;
}
fn result(original: *mut c_void) -> Result<(), CallbackFailure> {
    if original.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(original) }) }
}
/// Same shared ActivityManager/RoSystemProperties/Build low-RAM decision and original
/// failure, without copying the full Framework service interface/Uri owner into an APP.
pub fn is_low_ram_device_static_original() -> Result<bool, CallbackFailure> {
    let mut output = MaybeUninit::uninit();
    result(unsafe {
        native_activity_manager_framework_is_low_ram_device_static_original(output.as_mut_ptr())
    })?;
    Ok(unsafe { output.assume_init() })
}
/// Original ActivityManager.getCurrentUser on the Framework Singleton.
pub fn current_user_id() -> Result<i32, CallbackFailure> {
    let mut output = MaybeUninit::uninit();
    result(unsafe { native_activity_manager_sdk_current_user(output.as_mut_ptr()) })?;
    Ok(unsafe { output.assume_init() })
}
/// Original @Singleton FrameworkServicesModule provider. The actual caller
/// stores this returned same IActivityManager before registering an observer.
pub fn get_service() -> Result<Option<SpIBinder>, CallbackFailure> {
    // API: M:android.app.ActivityManager#getService()
    unsafe extern "C" fn receive(output: *mut c_void, status: StatusRef,
        raw: *mut binder::unstable_api::AIBinder) {
        let binder = new_spibinder(raw);
        *output.cast::<Option<Result<Option<SpIBinder>, CallbackFailure>>>() = Some(
            status.copy_result().map(|()| binder)
                .map_err(native_binder_failure_sdk::status_to_callback_failure));
    }
    let mut result = None;
    unsafe { native_activity_manager_framework_get_service(receive,
        (&mut result as *mut Option<Result<Option<SpIBinder>, CallbackFailure>>).cast()); }
    result.expect("synchronous original ActivityManager Singleton result")
}
/// Register against the same IActivityManager captured by the original provider.
pub fn register_user_switch_observer(service: &SpIBinder, observer: Option<&SpIBinder>, name: Option<&str>)
    -> Result<(), CallbackFailure> {
    let raw = observer.map_or(std::ptr::null_mut(), |value| value.as_native().cast_mut().cast());
    let (bytes, length) = name.map_or((std::ptr::null(), 0), |value| (value.as_ptr(), value.len()));
    result(unsafe { native_activity_manager_sdk_register_user_switch_observer(
        service.as_native().cast_mut().cast(), raw, bytes, length, name.is_some()) })
}
/// Actual UserTracker's UserSwitchObserver subclass. Its inherited foreground
/// profile/locked-boot methods are original empty defaults, not readiness flags.
pub trait UserSwitchObserver: Send + Sync + 'static {
    /// Original allocating class declaration used by execTransact/getClass.
    /// The concrete APP subclass supplies its actual compiled identity.
    fn binder_class(&self) -> &'static str;
    /// Original before-switch notification; the base observer has an empty default.
    fn on_before_user_switching(&self, _user: i32) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original asynchronous switching notification and nullable completion reply.
    fn on_user_switching(&self, user: i32, reply: Option<UserSwitchReply>)
        -> Result<(), CallbackFailure>;
    /// Original switch-complete notification; the base observer has an empty default.
    fn on_user_switch_complete(&self, _user: i32) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original foreground-profile notification; the base observer has an empty default.
    fn on_foreground_profile_switch(&self, _user: i32) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original locked-boot notification; the base observer has an empty default.
    fn on_locked_boot_complete(&self, _user: i32) -> Result<(), CallbackFailure> { Ok(()) }
}
/// Same nullable switching acknowledgement issued by UserController; the
/// original IRemoteCallback result Bundle is unused by that authority.
pub struct UserSwitchReply(SpIBinder);
impl UserSwitchReply {
    /// Sends the original one-way acknowledgement with an unused null result.
    pub fn send_result_null(&self) -> Result<(), CallbackFailure> {
        let descriptor: Vec<u16> = "android.app.nativeactivitymanager.INativeUserSwitchReply"
            .encode_utf16().collect();
        native_binder_failure_sdk::transact_with_descriptor(&self.0, &descriptor,
            1, binder::binder_impl::FLAG_ONEWAY, false, |_| Ok(()))
            .map(|_| ()).map_err(|error| error.failure)
    }
}
struct Observer(Arc<dyn UserSwitchObserver>);
impl BinderImplementation for Observer {
    fn on_transact(&self, code: u32, data: &BorrowedParcel<'_>,
        _reply: &mut BorrowedParcel<'_>) -> Result<Result<(), StatusCode>, CallbackFailure> {
        if !(1..=5).contains(&code) { return Ok(Err(StatusCode::UNKNOWN_TRANSACTION)); }
        // Frame's one resident Binder already owns preheader/current-thread
        // dispatch, the outer catch/finally and the real application/code root.
        let user = unsafe { native_framework_parcel_read_int(data.as_native().cast()) };
        let response = if code == 2 {
            let raw = unsafe { native_framework_parcel_read_strong_binder(data.as_native().cast()) };
            unsafe { new_spibinder(raw.cast()) }.map(UserSwitchReply)
        } else { None };
        native_binder_failure_sdk::enforce_no_data_avail(data)?;
        match code {
            1 => self.0.on_before_user_switching(user)?,
            2 => self.0.on_user_switching(user, response)?,
            3 => self.0.on_user_switch_complete(user)?,
            4 => self.0.on_foreground_profile_switch(user)?,
            5 => self.0.on_locked_boot_complete(user)?,
            _ => unreachable!(),
        }
        Ok(Ok(()))
    }
}
/// Issue the actual observer at the original registration point. The Binder
/// retains its implementation and source; UserTracker does not store it back
/// and form Application→component→observer→Application/code ownership cycles.
pub fn new_user_switch_observer(callbacks: Arc<dyn UserSwitchObserver>, source: &Reference)
    -> Result<SpIBinder, CallbackFailure> {
    const METHODS: [TransactionMetadata; 5] = [
        TransactionMetadata { code: 1, method_name: "onBeforeUserSwitching", trace_name: "AIDL::java::IUserSwitchObserver::onBeforeUserSwitching::server" },
        TransactionMetadata { code: 2, method_name: "onUserSwitching", trace_name: "AIDL::java::IUserSwitchObserver::onUserSwitching::server" },
        TransactionMetadata { code: 3, method_name: "onUserSwitchComplete", trace_name: "AIDL::java::IUserSwitchObserver::onUserSwitchComplete::server" },
        TransactionMetadata { code: 4, method_name: "onForegroundProfileSwitch", trace_name: "AIDL::java::IUserSwitchObserver::onForegroundProfileSwitch::server" },
        TransactionMetadata { code: 5, method_name: "onLockedBootComplete", trace_name: "AIDL::java::IUserSwitchObserver::onLockedBootComplete::server" },
    ];
    let binder_class = callbacks.binder_class();
    native_binder_constructor_sdk::new_attached_rooted(Observer(callbacks), BinderFeatures::default(),
        source, "android.app.nativeactivitymanager.INativeUserSwitchObserver",
        binder_class, &METHODS)
}
