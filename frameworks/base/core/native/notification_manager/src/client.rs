// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/NotificationManager.java
// Copyright (C) 2007 The Android Open Source Project

//! Client of the one process-shared Framework NotificationManager and its cached NMS Binder.
use binder::unstable_api::{new_spibinder, AIBinder, AsNative};
use binder::{ExceptionCode, SpIBinder};
use native_application_abi::Reference;
use crate::native_context_theme_wrapper_client::ContextThemeWrapper;
use crate::native_notification::{Notification, NotificationLease};
use crate::native_notification_channel::{LocalChannelView, NotificationChannel};
use native_notification_manager_aidl::aidl::android::app::nativenotification::
    NativeNotificationChannel::NativeNotificationChannel as WireChannel;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
use std::sync::{Arc, Weak};

mod listener_rebind;
pub use listener_rebind::{as_interface, new_stub, request_rebind, NotificationInterface,
    NotificationService};
pub use crate::native_zen_mode_config::config::ZenModeConfig;
pub use listener_rebind::ActiveNotification;

/// Stable callback table paired with the process-shared NotificationManager owner.
#[cfg(not(native_framework_libcore))]
pub mod local_abi;
#[cfg(native_framework_libcore)]
pub use crate::native_notification_manager::local_abi;
use local_abi::LocalServiceReference;

extern "C" {
    fn native_notification_manager_new(context: *const Reference) -> Reference;
    fn native_notification_manager_get_service(failure: *mut *mut c_void) -> *mut AIBinder;
    fn native_notification_manager_register_local_service(
        binder: *mut AIBinder, callback: *const LocalServiceReference,
    ) -> bool;
    fn native_notification_manager_unregister_local_service(
        binder: *mut AIBinder, data: *const c_void,
    );
    fn native_notification_manager_try_local_enqueue(
        binder: *mut AIBinder, package: *const u8, package_len: usize,
        op_package: *const u8, op_package_len: usize, has_tag: bool,
        tag: *const u8, tag_len: usize, id: i32, notification: *const c_void,
        user: i32, failure: *mut *mut c_void,
    ) -> bool;
    fn native_notification_manager_try_local_cancel(
        binder: *mut AIBinder, package: *const u8, package_len: usize,
        op_package: *const u8, op_package_len: usize, has_tag: bool,
        tag: *const u8, tag_len: usize, id: i32, user: i32,
        failure: *mut *mut c_void,
    ) -> bool;
    fn native_notification_manager_try_local_create_channels(
        binder: *mut AIBinder, package: *const u8, package_len: usize,
        channels: *const c_void, channel_count: usize, failure: *mut *mut c_void,
    ) -> bool;
    fn native_notification_manager_try_local_delete_channel(
        binder: *mut AIBinder, package: *const u8, package_len: usize,
        channel: *const u8, channel_len: usize, failure: *mut *mut c_void,
    ) -> bool;
}

fn fail(status: binder::Status) -> CallbackFailure {
    native_binder_death::failure::status_to_callback_failure(status)
}

// Only each original NotificationManager service invocation (including its Proxy marshalling)
// uses this catch. getService and work performed before entering the Manager do not.
fn invocation_failure(status: binder::Status) -> CallbackFailure {
    fail(if native_binder_death::is_remote_aidl_exception_status(&status) {
        native_binder_death::remote_exception::rethrow_from_system_server(status)
    } else { status })
}

type Service = (SpIBinder, NotificationInterface);

fn service() -> Result<Option<Service>, CallbackFailure> {
    let mut failure = std::ptr::null_mut();
    let raw = unsafe { native_notification_manager_get_service(&mut failure) };
    if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
    // Stub.asInterface(null) remains null through the caller's argument evaluation.
    // Only the subsequent service invocation dereferences this selected receiver.
    let Some(binder) = (unsafe { new_spibinder(raw) }) else { return Ok(None); };
    let service = as_interface(binder.clone())
        .map_err(|error| fail(binder::Status::from(error)))?;
    Ok(Some((binder, service)))
}

fn required_service(service: Option<Service>) -> Result<Service, CallbackFailure> {
    service.ok_or_else(|| fail(binder::Status::new_exception_str(ExceptionCode::NULL_POINTER,
        Some("NotificationManager.getService() is null"))))
}

fn tag_bytes(tag: Option<&str>) -> (bool, *const u8, usize) {
    tag.map_or((false, std::ptr::null(), 0), |tag| (true, tag.as_ptr(), tag.len()))
}

fn local_result(handled: bool, failure: *mut c_void) -> Option<Result<(), CallbackFailure>> {
    if !handled { return None; }
    Some(if failure.is_null() { Ok(()) }
        else { Err(native_binder_death::remote_exception::rethrow_callback_failure_from_system_server(
            unsafe { CallbackFailure::from_owned_handle(failure) })) })
}

/// The original same-process `INotificationManager.Stub` interface. Its implementation is
/// the same NMS object whose Binder is registered under `notification`; remote callers still
/// use AIDL. Calls are synchronous on the invoking Binder/client thread with one Notification
/// lease, so ActiveServices may retain exactly the object NMS mutates in `fixNotification`.
pub trait LocalNotificationService: Send + Sync {
    /// Original enqueueNotificationWithTag local call.
    fn enqueue(&self, package: &str, op_package: &str, tag: Option<&str>, id: i32,
        notification: &NotificationLease, user: i32) -> Result<(), CallbackFailure>;
    /// Original cancelNotificationWithTag local call.
    fn cancel(&self, package: &str, op_package: &str, tag: Option<&str>, id: i32,
        user: i32) -> Result<(), CallbackFailure>;
    /// Original createNotificationChannels local call, with owner-defined channel views.
    fn create_channels(&self, package: &str,
        channels: &mut [NotificationChannel]) -> Result<(), CallbackFailure>;
    /// Original deleteNotificationChannel local call.
    fn delete_channel(&self, package: &str, channel: &str) -> Result<(), CallbackFailure>;
}

struct LocalHolder { service: Weak<dyn LocalNotificationService> }
fn local_owner(data: *const c_void) -> Result<Arc<dyn LocalNotificationService>, CallbackFailure> {
    let holder = unsafe { &*data.cast::<LocalHolder>() };
    holder.service.upgrade().ok_or_else(|| fail(binder::Status::new_exception_str(
        ExceptionCode::ILLEGAL_STATE, Some("NotificationManagerService released"))))
}
unsafe extern "C" fn retain_local(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<LocalHolder>());
}
unsafe extern "C" fn release_local(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<LocalHolder>()));
}
unsafe fn text<'a>(data: *const u8, length: usize) -> &'a str {
    std::str::from_utf8_unchecked(std::slice::from_raw_parts(data, length))
}
unsafe fn optional_text<'a>(present: bool, data: *const u8, length: usize) -> Option<&'a str> {
    present.then(|| text(data, length))
}
fn transfer(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
#[allow(clippy::too_many_arguments)] // Original enqueue Binder/C ABI parameters.
unsafe extern "C" fn local_enqueue(data: *const c_void, package: *const u8,
    package_len: usize, op_package: *const u8, op_package_len: usize, has_tag: bool,
    tag: *const u8, tag_len: usize, id: i32, notification: *const c_void,
    user: i32) -> *mut c_void {
    transfer(local_owner(data).and_then(|service| service.enqueue(
        text(package, package_len), text(op_package, op_package_len),
        optional_text(has_tag, tag, tag_len), id, &*notification.cast::<NotificationLease>(), user)))
}
#[allow(clippy::too_many_arguments)] // Original cancel Binder/C ABI parameters.
unsafe extern "C" fn local_cancel(data: *const c_void, package: *const u8,
    package_len: usize, op_package: *const u8, op_package_len: usize, has_tag: bool,
    tag: *const u8, tag_len: usize, id: i32, user: i32) -> *mut c_void {
    transfer(local_owner(data).and_then(|service| service.cancel(
        text(package, package_len), text(op_package, op_package_len),
        optional_text(has_tag, tag, tag_len), id, user)))
}
unsafe extern "C" fn local_create_channels(data: *const c_void, package: *const u8,
    package_len: usize, channels: *const c_void, count: usize) -> *mut c_void {
    let service = match local_owner(data) { Ok(service) => service, Err(error) =>
        return error.into_owned_handle() };
    let views = std::slice::from_raw_parts(channels.cast::<LocalChannelView>(), count);
    let channels = views.iter().map(|view| view.owned().map_err(fail))
        .collect::<Result<Vec<_>, _>>();
    transfer(channels.and_then(|mut channels| {
        let result = service.create_channels(text(package, package_len), &mut channels);
        // Java's local Stub passes the caller's channel objects, and PreferencesHelper mutates
        // each new channel in place. Preserve partial mutations even if a later item throws.
        for (source, updated) in views.iter().zip(&channels) {
            let replacement = LocalChannelView::borrow(updated);
            if !source.write_back(&replacement) {
                return Err(CallbackFailure::new(binder::Status::new_exception_str(
                    ExceptionCode::ILLEGAL_STATE, Some("Local channel owner released"))));
            }
        }
        result
    }))
}
unsafe extern "C" fn local_delete_channel(data: *const c_void, package: *const u8,
    package_len: usize, channel: *const u8, channel_len: usize) -> *mut c_void {
    transfer(local_owner(data).and_then(|service| service.delete_channel(
        text(package, package_len), text(channel, channel_len))))
}

/// Registration for one NMS Binder local interface. Dropping it releases only the matching
/// Binder/owner pair; a newer service and the Framework's original cached Binder are untouched.
pub struct LocalServiceRegistration {
    binder: SpIBinder,
    holder: Arc<LocalHolder>,
}
impl Drop for LocalServiceRegistration {
    fn drop(&mut self) {
        let mut binder = self.binder.clone();
        unsafe { native_notification_manager_unregister_local_service(
            binder.as_native_mut(), Arc::as_ptr(&self.holder).cast()) };
    }
}

/// NMS calls this with the Binder it will publish, before ServiceManager publication.
/// The shared Framework class DSO retains a weak owner callback for that same Binder only.
pub fn register_local_service(binder: &SpIBinder,
    owner: &Arc<dyn LocalNotificationService>) -> Result<LocalServiceRegistration, CallbackFailure> {
    let holder = Arc::new(LocalHolder { service: Arc::downgrade(owner) });
    let reference = LocalServiceReference {
        data: Arc::as_ptr(&holder).cast(), retain: retain_local, release: release_local,
        enqueue: local_enqueue, cancel: local_cancel,
        create_channels: local_create_channels, delete_channel: local_delete_channel,
    };
    let mut raw_binder = binder.clone();
    if !unsafe { native_notification_manager_register_local_service(
        raw_binder.as_native_mut(), &reference) } {
        return Err(fail(binder::Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT,
            Some("notification Binder is null"))));
    }
    Ok(LocalServiceRegistration { binder: binder.clone(), holder })
}

fn channel_to_wire(value: &NotificationChannel) -> WireChannel {
    WireChannel { value: value.to_wire() }
}

/// One Context-cached NotificationManager. The Binder cache belongs to its shared class DSO.
#[derive(Clone)]
pub struct NotificationManager { _owner: native_application_abi::SharedReference }
impl NotificationManager {
    /// Original getZenModeConfig through the process's shared NotificationManager service.
    pub fn zen_mode_config(&self) -> Result<Option<ZenModeConfig>, CallbackFailure> {
        let (_, service) = required_service(service()?)?;
        service.zen_mode_config().map_err(
            native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
    }
    /// Original ordered list call on genuine Framework-issued Channel objects.
    /// SDK references retain their same mutable allocation; no Channel owner or
    /// policy state is copied into the APP. Duplicate list entries share one lock.
    pub fn create_notification_channel_references(&self, package: impl FnOnce() -> String,
        channels: &[native_notification_channel_sdk::ChannelReference]) -> Result<(), CallbackFailure> {
        let service = service()?;
        let package = package();
        let mut unique = Vec::new();
        let mut indices = Vec::with_capacity(channels.len());
        for reference in channels {
            let owner = unsafe { crate::native_notification_channel::retain_sdk_reference(reference) };
            let index = unique.iter().position(|same| Arc::ptr_eq(same, &owner));
            indices.push(match index { Some(index) => index, None => {
                let index = unique.len(); unique.push(owner); index
            }});
        }
        // These original value objects have no virtual callbacks. The local
        // service's existing write-back operates on their same borrowed fields;
        // no method reacquires their lock or holds an APP callback/source here.
        let mut guards: Vec<_> = unique.iter().map(|channel| channel.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)).collect();
        let views: Vec<_> = indices.iter().map(|index|
            LocalChannelView::borrow_mut(&mut guards[*index])).collect();
        let mut failure = std::ptr::null_mut();
        let (mut binder, service) = required_service(service)?;
        let handled = unsafe { native_notification_manager_try_local_create_channels(
            binder.as_native_mut(), package.as_ptr(), package.len(), views.as_ptr().cast(),
            views.len(), &mut failure) };
        if let Some(result) = local_result(handled, failure) { return result; }
        let wire: Vec<_> = indices.iter().map(|index| channel_to_wire(&guards[*index])).collect();
        service.createNotificationChannels(&package, &wire).map_err(invocation_failure)
    }
    /// SystemServiceRegistry passes its actual themed outer Context.
    pub fn new(context: &ContextThemeWrapper) -> Self {
        Self { _owner: unsafe { native_application_abi::SharedReference::from_owned(native_notification_manager_new(context.as_reference())) } }
    }

    /// NotificationManager.notifyAsUser after the caller's Context has supplied package,
    /// operation package and UserHandle. Only RemoteException is rethrown from system server.
    pub fn notify_as_user(&self, identity: impl FnOnce() -> Result<(String, String), CallbackFailure>,
        tag: Option<&str>, id: i32, notification: &Notification, user_id: i32)
        -> Result<(), CallbackFailure> {
        let service = service()?;
        let (package, op_package) = identity()?;
        // This reached unstyled notification has no sound/bitmap/RemoteViews to reduce or
        // strip. Notification.addFieldsFromContext was evaluated by its Builder.
        if notification.with_fields(|value| value.builder_target_sdk > 22
            && value.small_icon.is_none()) {
            return Err(fail(binder::Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT,
                Some("Invalid notification (no valid small icon)"))));
        }
        let (has_tag, tag_pointer, tag_length) = tag_bytes(tag);
        let mut failure = std::ptr::null_mut();
        let lease = notification.lease();
        let (mut binder, service) = required_service(service)?;
        let handled = unsafe { native_notification_manager_try_local_enqueue(
            binder.as_native_mut(), package.as_ptr(), package.len(), op_package.as_ptr(),
            op_package.len(), has_tag, tag_pointer, tag_length, id,
            (&lease as *const NotificationLease).cast(), user_id, &mut failure) };
        if let Some(result) = local_result(handled, failure) { return result; }
        // The original remote Proxy parcels this same Notification only after the local
        // interface check. First-marshal PendingIntent collection and unsupported nested
        // value failures therefore occur here, not on the same-process Stub path.
        let wire = lease.to_native_value()
            .map_err(|error| invocation_failure(error.into_binder_status()))?;
        service.enqueueNotificationWithTag(&package, &op_package, tag, id,
            &wire, user_id)
            .map_err(invocation_failure)
    }

    /// NotificationManager.cancelAsUser's original Binder call.
    pub fn cancel_as_user(&self, identity: impl FnOnce() -> Result<(String, String), CallbackFailure>,
        tag: Option<&str>, id: i32, user_id: i32) -> Result<(), CallbackFailure> {
        let service = service()?;
        let (package, op_package) = identity()?;
        let (has_tag, tag_pointer, tag_length) = tag_bytes(tag);
        let mut failure = std::ptr::null_mut();
        let (mut binder, service) = required_service(service)?;
        let handled = unsafe { native_notification_manager_try_local_cancel(
            binder.as_native_mut(), package.as_ptr(), package.len(), op_package.as_ptr(),
            op_package.len(), has_tag, tag_pointer, tag_length, id, user_id, &mut failure) };
        if let Some(result) = local_result(handled, failure) { return result; }
        service.cancelNotificationWithTag(&package, &op_package, tag, id, user_id)
            .map_err(invocation_failure)
    }

    /// SystemNotificationChannels.removeDeprecated's original one-Binder-call-per-channel.
    pub fn delete_notification_channel(&self, package: impl FnOnce() -> String, channel_id: &str)
        -> Result<(), CallbackFailure> {
        let service = service()?;
        let package = package();
        let mut failure = std::ptr::null_mut();
        let (mut binder, service) = required_service(service)?;
        let handled = unsafe { native_notification_manager_try_local_delete_channel(
            binder.as_native_mut(), package.as_ptr(), package.len(), channel_id.as_ptr(),
            channel_id.len(), &mut failure) };
        if let Some(result) = local_result(handled, failure) { return result; }
        service.deleteNotificationChannel(&package, channel_id).map_err(invocation_failure)
    }

    /// SystemNotificationChannels.createAll's single ordered channel-list Binder call.
    pub fn create_notification_channels(&self, package: impl FnOnce() -> String,
        channels: &mut [NotificationChannel]) -> Result<(), CallbackFailure> {
        let service = service()?;
        let package = package();
        // Local Stub calls preserve the original Binder identity and synchronous failure
        // boundary. Only owner-defined C views cross images; no Rust slice layout crosses.
        let views: Vec<_> = channels.iter_mut().map(LocalChannelView::borrow_mut).collect();
        let mut failure = std::ptr::null_mut();
        let (mut binder, service) = required_service(service)?;
        let handled = unsafe { native_notification_manager_try_local_create_channels(
            binder.as_native_mut(), package.as_ptr(), package.len(), views.as_ptr().cast(),
            views.len(), &mut failure) };
        if let Some(result) = local_result(handled, failure) { return result; }
        let wire: Vec<_> = channels.iter().map(channel_to_wire).collect();
        service.createNotificationChannels(&package, &wire).map_err(invocation_failure)
    }
}
