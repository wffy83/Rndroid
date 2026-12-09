// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! WindowManagerGlobal's shared service selection, initialization ordering and partial state.
//! This is not a WMS authority: absent service stays null, missing Native local methods fail.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::{native_binder_failure_sdk, native_binder_death};
#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use native_utf16::EncodeUtf16 as _;
pub(super) mod abi;
#[path = "navigation_watchers.rs"]
mod navigation_watchers;
pub(crate) use navigation_watchers::{preferred_options_panel_gravity, watch_rotation};
mod privacy;
mod letterbox;
#[path="system_gesture_exclusion.rs"] mod system_gesture_exclusion;
#[path="blur.rs"] mod blur;
pub use blur::{register_cross_window_blur_listener,unregister_cross_window_blur_listener};
use abi::{LocalWindowManager, StatusRef, DESCRIPTOR};
use binder::{declare_binder_interface, Interface, SpIBinder, Status, StatusCode};
use binder::binder_impl::{AssociateClass, Binder, BorrowedParcel, Remotable, TransactionCode};
use native_application_abi::{Reference, SharedReference};
use native_framework_binder_client::LocalInterface;
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use parking_lot::ReentrantMutex;
use std::{ffi::c_void, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}};

/// The same parent Window supplied to this original addView call. This consumer
/// port carries no Window state and does not make WMG depend on WindowManagerImpl.
pub trait ParentWindow: std::any::Any + Send + Sync {
    /// Outward same-Context/component lease, not an internal weak edge alone.
    fn context_reference(&self) -> Result<Option<Reference>, CallbackFailure>;
    /// Original Window.adjustLayoutParamsForSubWindow on the actual parent.
    /// # Safety
    /// The caller owns this Window on its published main queue and roots its
    /// concrete component/Context throughout all synchronous virtual calls.
    unsafe fn adjust_layout_params_for_sub_window(&self,
        attributes: &crate::native_window_manager_layout_params::WindowAttributesReference)
        -> Result<(), CallbackFailure>;
}

static CLASS_MONITOR: ReentrantMutex<()> = ReentrantMutex::new(());
static SERVICE: Mutex<Option<Arc<Service>>> = Mutex::new(None);
static USE_BLAST: AtomicBool = AtomicBool::new(false);
// WindowManager.WINDOW_EXTENSIONS_ENABLED is a Java interface static field: initialize once
// at first access, then retain the value even if the system property later changes.
static WINDOW_EXTENSIONS_ENABLED: Mutex<Option<bool>> = Mutex::new(None);
pub trait WindowInterface: Interface {}
declare_binder_interface! {
    WindowInterface["android.view.IWindowManager"] {
        native: BnWindowInterface(unused_transaction), proxy: BpWindowInterface,
    }
}
impl WindowInterface for Binder<BnWindowInterface> {}
impl WindowInterface for BpWindowInterface {}
fn unused_transaction(_: &dyn WindowInterface, _: TransactionCode, _: &BorrowedParcel<'_>,
    _: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> { Err(StatusCode::UNKNOWN_TRANSACTION) }
pub(crate) struct Service { binder: SpIBinder, local: Option<LocalInterface> }
enum Failure { Binder(Status), Animation(CallbackFailure) }
impl From<Status> for Failure { fn from(error: Status) -> Self { Self::Binder(error) } }
impl Failure {
    fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Binder(error) => native_binder_failure_sdk::status_to_callback_failure(error),
            Self::Animation(error) => error,
        }
    }
}
fn remote_rethrow(error: Status) -> Failure {
    Failure::Binder(if native_binder_death::is_remote_aidl_exception_status(&error) {
        native_binder_death::remote_exception::rethrow_from_system_server(error)
    } else { error })
}
impl Service {
    fn set_nav_bar_virtual_key_haptic_feedback_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        if let Some(local) = &self.local {
            return unsafe {
                (local.table::<LocalWindowManager>().set_nav_bar_virtual_key_haptic_feedback_enabled)(
                    local.context(), enabled)
            };
        }
        let reply = proxy::transact_with_descriptor_typed(&self.binder, &DESCRIPTOR.to_utf16_vec(),
            72, 0, true, |mut data| proxy::write_int(&mut data, i32::from(enabled)))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .parcel.expect("synchronous IWindowManager.setNavBarVirtualKeyHapticFeedbackEnabled reply");
        native_binder_failure_sdk::read_exception(reply.borrowed_ref()).map_err(|failure| failure.failure)
    }

    fn register_pinned_task_listener(&self, display: i32,
        listener: Option<Arc<crate::native_pinned_task_listener::Listener>>)
        -> Result<(), crate::native_pinned_task_listener::CallFailure> {
        use crate::native_pinned_task_listener::CallFailure;
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalWindowManager>().register_pinned_task_listener)(
                local.context(), display, listener) }.map_err(CallFailure::local);
        }
        // Original unversioned IWindowManager proxy ordinal79. asBinder occurs
        // during writeStrongInterface, after the display id write.
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), 79, 0, true, |mut data| {
                native_binder_failure_sdk::write_int(&mut data, display)?;
                let binder = listener.as_ref().map(|value| value.as_binder()).transpose()?;
                native_binder_failure_sdk::write_strong_binder(&mut data, binder.as_ref())
            }).map_err(CallFailure::from)?;
        let reply = reply.parcel.as_ref().ok_or_else(|| CallFailure::local(CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData,
                "IWindowManager synchronous Pinned registration reply absent"))))?;
        native_binder_failure_sdk::read_exception(reply.borrowed_ref()).map_err(CallFailure::from)
    }
    fn update_display_window_requested_visible_types(&self, display: i32, types: i32)
        -> Result<(), crate::native_display_window_insets::CallFailure> {
        use crate::native_display_window_insets::CallFailure;
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalWindowManager>().update_display_window_requested_visible_types)(
                local.context(), display, types) }.map_err(CallFailure::local);
        }
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), 112, 0, true, |mut data| {
                native_binder_failure_sdk::write_int(&mut data, display)?;
                native_binder_failure_sdk::write_int(&mut data, types)
            }).map_err(CallFailure::from)?;
        let reply = reply.parcel.as_ref().ok_or_else(|| CallFailure::local(CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData, "IWindowManager requested visible types reply absent"))))?;
        native_binder_failure_sdk::read_exception(reply.borrowed_ref()).map_err(CallFailure::from)
    }
    fn set_display_window_insets_controller(&self, display: i32,
        controller: Option<Arc<crate::native_display_window_insets::Controller>>)
        -> Result<(), crate::native_display_window_insets::CallFailure> {
        use crate::native_display_window_insets::CallFailure;
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalWindowManager>().set_display_window_insets_controller)(
                local.context(), display, controller) }.map_err(CallFailure::local);
        }
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), 111, 0, true, |mut data| {
                native_binder_failure_sdk::write_int(&mut data, display)?;
                let binder = controller.as_ref().map(|value| value.as_binder()).transpose()?;
                native_binder_failure_sdk::write_strong_binder(&mut data, binder.as_ref())
            }).map_err(CallFailure::from)?;
        let reply = reply.parcel.as_ref().ok_or_else(|| CallFailure::local(CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData, "IWindowManager synchronous Insets setter reply absent"))))?;
        native_binder_failure_sdk::read_exception(reply.borrowed_ref()).map_err(CallFailure::from)
    }
    fn register_display_window_listener(&self, listener: Option<Arc<crate::native_display_window_listener::Listener>>)
        -> Result<Option<Vec<i32>>, crate::native_display_window_listener::CallFailure> {
        use crate::native_display_window_listener::CallFailure;
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalWindowManager>().register_display_window_listener)(
                local.context(), listener) }.map_err(CallFailure::local);
        }
        let binder = listener.as_ref().map(|value| value.as_binder()).transpose().map_err(CallFailure::local)?;
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), 88, 0, true, |mut data|
                native_binder_failure_sdk::write_strong_binder(&mut data, binder.as_ref())).map_err(CallFailure::from)?;
        let reply = reply.parcel.as_ref().ok_or_else(|| CallFailure::local(CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData, "IWindowManager synchronous registration reply absent"))))?;
        let reply = reply.borrowed_ref();
        native_binder_failure_sdk::read_exception(reply).map_err(CallFailure::from)?;
        let count = native_binder_death::proxy::read_int(reply);
        if count < 0 || count > ((reply.get_data_size() - reply.get_data_position()) >> 2) {
            return Ok(None);
        }
        Ok(Some((0..count).map(|_| native_binder_death::proxy::read_int(reply)).collect()))
    }
    fn set_display_change_window_controller(&self,
        controller: Option<Arc<crate::native_display_change::Controller>>)
        -> Result<(), crate::native_display_change::CallFailure> {
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalWindowManager>().set_display_change_window_controller)(
                local.context(), controller) }.map_err(crate::native_display_change::CallFailure::local);
        }
        // Remote proxy evaluates asBinder during Parcel.writeStrongInterface.
        // The local WMS path instead evaluates it inside its original monitor.
        let binder = controller.as_ref().map(|value| value.as_binder()).transpose()
            .map_err(crate::native_display_change::CallFailure::local)?;
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), 20, 0, true, |mut data|
                native_binder_failure_sdk::write_strong_binder(&mut data, binder.as_ref()))
            .map_err(crate::native_display_change::CallFailure::from)?;
        let reply = reply.parcel.as_ref().ok_or_else(|| crate::native_display_change::CallFailure::local(
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "IWindowManager original synchronous setter reply is absent"))))?;
        native_binder_failure_sdk::read_exception(reply.borrowed_ref())
            .map_err(crate::native_display_change::CallFailure::from)
    }

    fn open_session(&self, callback: Option<crate::native_window_session_client::WindowSessionCallback>)
        -> Result<Option<crate::native_window_session_client::WindowSession>, crate::native_display_window_insets::CallFailure> {
        use crate::native_display_window_insets::CallFailure;
        let binder = if let Some(local) = &self.local {
            Some(unsafe { (local.table::<LocalWindowManager>().open_session)(
                local.context(), callback) }.map_err(|original| CallFailure::local(
                    native_binder_failure_sdk::status_to_callback_failure(original)))?)
        } else {
            let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
            let callback = callback.map(|callback| callback.as_binder());
            // Original unversioned proxy: mature transaction/readException producers
            // retain the same Throwable AND its actual checked RemoteException fact.
            let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder, &descriptor,
                4, 0, true, |mut request| native_binder_failure_sdk::write_strong_binder(&mut request,
                    callback.as_ref())).map_err(CallFailure::from)?;
            let reply = reply.parcel.expect("synchronous IWindowManager.openSession reply");
            let reply = reply.borrowed_ref();
            native_binder_failure_sdk::read_exception(reply).map_err(CallFailure::from)?;
            proxy::read_strong_binder(reply)
        };
        binder.map(crate::native_window_session_client::WindowSession::from_binder).transpose()
            .map_err(|original| CallFailure::local(native_binder_failure_sdk::status_to_callback_failure(original)))
    }

    fn remote(&self) -> binder::Result<SpIBinder> {
        let mut binder = self.binder.clone();
        if !binder.is_remote() {
            return Err(Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION,
                Some("Native WMS local interface/authority is not implemented; cannot substitute a remote dispatch")));
        }
        if !binder.associate_class(BnWindowInterface::get_class()) {
            return Err(StatusCode::BAD_TYPE.into());
        }
        Ok(binder)
    }
    fn animator_scale(&self) -> binder::Result<f32> {
        if let Some(local) = &self.local {
            unsafe extern "C" fn receive(output: *mut c_void, status: StatusRef, value: f32) {
                *output.cast::<Option<binder::Result<f32>>>() = Some(status.copy_result().map(|()| value));
            }
            let mut result: Option<binder::Result<f32>> = None;
            unsafe { (local.table::<LocalWindowManager>().animator_scale)(local.context(), receive,
                (&mut result as *mut Option<binder::Result<f32>>).cast()); }
            result.expect("synchronous WMS local animator scale")
        } else {
            let reply = proxy::transact(&self.remote()?, 42, 0, true, |_| Ok(()))?;
            let mut parcel = reply.parcel.expect("synchronous WMS reply");
            let parcel = parcel.borrowed();
            proxy::read_exception(&parcel)?;
            Ok(proxy::read_float(&parcel))
        }
    }
    fn use_blast(&self) -> binder::Result<bool> {
        if let Some(local) = &self.local {
            unsafe extern "C" fn receive(output: *mut c_void, status: StatusRef, value: bool) {
                *output.cast::<Option<binder::Result<bool>>>() = Some(status.copy_result().map(|()| value));
            }
            let mut result: Option<binder::Result<bool>> = None;
            unsafe { (local.table::<LocalWindowManager>().use_blast)(local.context(), receive,
                (&mut result as *mut Option<binder::Result<bool>>).cast()); }
            result.expect("synchronous WMS local useBLAST")
        } else {
            let reply = proxy::transact(&self.remote()?, 5, 0, true, |_| Ok(()))?;
            let mut parcel = reply.parcel.expect("synchronous WMS reply");
            let parcel = parcel.borrowed();
            proxy::read_exception(&parcel)?;
            Ok(proxy::read_int(&parcel) != 0)
        }
    }
}
impl Service {
    pub(crate) fn set_in_touch_mode(&self, in_touch: bool, display_id: i32) -> Result<(), CallbackFailure> {
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalWindowManager>().set_in_touch_mode)(local.context(), in_touch, display_id) };
        }
        let reply = proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), 43, 0, true, |mut data| {
                proxy::write_int(&mut data, i32::from(in_touch))?;
                proxy::write_int(&mut data, display_id)
            }).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let reply = reply.parcel.expect("synchronous IWindowManager.setInTouchMode reply");
        crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    pub(crate) fn possible_display_info(&self,display_id:i32)
        ->Result<crate::native_window_manager_global_client::PossibleDisplayInfos,CallbackFailure>{
        if let Some(local)=&self.local{
            return unsafe{(local.table::<LocalWindowManager>().possible_display_info)(
                local.context(),display_id)};
        }
        // Original API-34 tx114, immediately after getWindowInsets(113).
        // Keep original Remote failure for WindowMetricsController's own catch.
        let reply=native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(),114,0,true,|mut data|
                native_binder_failure_sdk::write_int(&mut data,display_id))
            .map_err(|failure|failure.failure)?;
        let reply=reply.parcel.expect("synchronous IWindowManager.getPossibleDisplayInfo reply");
        let reply=reply.borrowed_ref();
        native_binder_failure_sdk::read_exception(reply).map_err(|failure|failure.failure)?;
        // Parcel.createTypedArrayList: negative count is null, allocate before
        // per-entry presence/CREATOR; no primitive-array dataAvail preflight.
        crate::native_parcel_owner::typed::create_typed_array_list(&mut &*reply,
            Some(&crate::native_display_info::CREATOR))
    }
    pub(crate) fn get_window_insets(&self, display: i32, token: Option<&SpIBinder>,
        state: &mut crate::native_insets_state::InsetsState) -> Result<bool, CallbackFailure> {
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalWindowManager>().get_window_insets)(
                local.context(), display, token, state) };
        }
        // Original API-34 declaration113, synchronous and with an out Parcelable.
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), 113, 0, true, |mut data| {
                native_binder_failure_sdk::write_int(&mut data, display)?;
                native_binder_failure_sdk::write_strong_binder(&mut data, token)
            }).map_err(|failure| failure.failure)?;
        let reply = reply.parcel.expect("synchronous IWindowManager.getWindowInsets reply");
        let reply = reply.borrowed_ref();
        native_binder_failure_sdk::read_exception(reply)
            .map_err(|failure| failure.failure)?;
        let consumed = proxy::read_int(reply) != 0;
        if proxy::read_int(reply) != 0 { state.read_from_parcel(reply)?; }
        Ok(consumed)
    }
    pub(crate) fn attach_window_context_to_display_area(&self, client: Option<&SpIBinder>,
        window_type: i32, display_id: i32, options: Option<&crate::native_bundle_object::BundleReference>)
        -> Result<Option<crate::native_configuration::ConfigurationReference>, CallbackFailure> {
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalWindowManager>().attach_window_context_to_display_area)(
                local.context(), client, window_type, display_id, options) };
        }
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), 123, 0, true, |mut request| {
                native_binder_failure_sdk::write_strong_binder(&mut request, client)?;
                proxy::write_int(&mut request, window_type)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                proxy::write_int(&mut request, display_id)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                proxy::write_int(&mut request, i32::from(options.is_some()))
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                if let Some(options) = options { options.write_to_parcel(&mut request, 0)?; }
                Ok(())
            }).map_err(|failure| failure.failure)?;
        let reply = reply.parcel.expect("synchronous IWindowManager.attachWindowContextToDisplayArea reply");
        let parcel = reply.borrowed_ref();
        crate::native_parcel_owner::read_original_sync_exception(parcel)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        if proxy::read_int(parcel) == 0 { return Ok(None); }
        // Configuration.CREATOR constructs the object and then reads its fields with
        // original Parcel defaults and Throwable behavior, not the pruned value codec.
        let configuration = crate::native_configuration::ConfigurationReference::new();
        configuration.read_from_parcel(parcel)?;
        Ok(Some(configuration))
    }
    pub(crate) fn attach_window_context_to_window_token(&self, client: Option<&SpIBinder>,
        token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalWindowManager>().attach_window_context_to_window_token)(
                local.context(), client, token) };
        }
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), 124, 0, true, |mut request| {
                native_binder_failure_sdk::write_strong_binder(&mut request, client)?;
                native_binder_failure_sdk::write_strong_binder(&mut request, token)
            }).map_err(|failure| failure.failure)?;
        let reply = reply.parcel.expect("synchronous IWindowManager.attachWindowContextToWindowToken reply");
        crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    pub(crate) fn detach_window_context_from_window_container(&self, client: Option<&SpIBinder>)
        -> Result<(), CallbackFailure> {
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalWindowManager>().detach_window_context_from_window_container)(
                local.context(), client) };
        }
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), 126, 0, true, |mut request|
                native_binder_failure_sdk::write_strong_binder(&mut request, client))
            .map_err(|failure| failure.failure)?;
        let reply = reply.parcel.expect("synchronous IWindowManager.detachWindowContextFromWindowContainer reply");
        crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    pub(crate) fn get_ime_display_id(&self) -> Result<i32, CallbackFailure> {
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalWindowManager>().get_ime_display_id)(
                local.context()) };
        }
        let reply = proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), 130, 0, true, |_| Ok(()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let reply = reply.parcel.expect("synchronous IWindowManager.getImeDisplayId reply");
        crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        Ok(proxy::read_int(reply.borrowed_ref()))
    }
    pub(crate) fn has_navigation_bar(&self, display_id: i32) -> binder::Result<bool> {
        if let Some(local) = &self.local {
            // Original direct IWindowManager call: the retained interface owns the same WMS.
            unsafe {
                (local.table::<LocalWindowManager>().has_navigation_bar)(local.context(), display_id)
            }
        } else {
            let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
            let reply = proxy::transact_with_descriptor_typed(
                &self.binder, &descriptor, 73, 0, true,
                |mut data| proxy::write_int(&mut data, display_id),
            )?;
            let mut parcel = reply.parcel.expect("synchronous IWindowManager reply");
            let parcel = parcel.borrowed();
            proxy::read_exception(&parcel)?;
            Ok(proxy::read_int(&parcel) != 0)
        }
    }
}

/// Same local or remote IWindowManager.hasNavigationBar for this display.
/// # Safety
/// The service is a valid borrowed WMG SDK reference and outputs are writable.
// API: M:android.view.IWindowManager#hasNavigationBar(int)
#[no_mangle]
pub unsafe extern "C" fn native_window_manager_sdk_has_navigation_bar(
    service: *const Reference, display: i32, output: *mut bool, remote_exception: *mut bool,
) -> *mut c_void {
    remote_exception.write(false);
    let result = (|| {
        let service = service.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !service.has_class(native_application_abi::ReferenceClass::WINDOW_MANAGER_SERVICE) {
            return Err(native_throwable_sdk::class_cast_message(None));
        }
        retain(service.as_ptr());
        let service = Arc::from_raw(service.as_ptr().cast::<Service>());
        service.has_navigation_bar(display).map_err(|error| {
            remote_exception.write(native_binder_death::is_remote_aidl_exception_status(&error));
            native_binder_failure_sdk::status_to_callback_failure(error)
        })
    })();
    match result {
        Ok(value) => { output.write(value); std::ptr::null_mut() }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Same original IWindowManager receiver and its STATUS_BAR check.
/// # Safety
/// The service reference is owned by the live WMG service cohort.
// API: M:android.view.IWindowManager#setNavBarVirtualKeyHapticFeedbackEnabled(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_window_manager_sdk_set_nav_bar_virtual_key_haptic_feedback_enabled(
    service: *const Reference, enabled: bool,
) -> *mut c_void {
    let result = (|| {
        let service = service.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !service.has_class(native_application_abi::ReferenceClass::WINDOW_MANAGER_SERVICE) {
            return Err(native_throwable_sdk::class_cast_message(None));
        }
        retain(service.as_ptr());
        let service = Arc::from_raw(service.as_ptr().cast::<Service>());
        service.set_nav_bar_virtual_key_haptic_feedback_enabled(enabled)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Same cached WindowManagerGlobal service for same-platform Rust consumers.
/// Initialization and failures are the original getWindowManagerService sequence; this
/// projection neither creates another service selection nor changes the APP SDK boundary.
pub(crate) fn get_window_manager_service_platform()
    -> Result<Option<Arc<Service>>, crate::native_window_manager_global_client::Error> {
    get_service()
        .map_err(|failure| match failure {
            Failure::Binder(error) => crate::native_window_manager_global_client::Error::Binder(error),
            Failure::Animation(error) => crate::native_window_manager_global_client::Error::Animation(error),
        })
}

/// Same original WMG class monitor for its internally compiled Session methods.
/// The service/cache fields remain here exactly once. This is not a consumer
/// callback registry or another initialization lock; reentry uses this same lock.
pub fn with_class_monitor<T>(operation: impl FnOnce() -> T) -> T {
    let _monitor = CLASS_MONITOR.lock();
    operation()
}

/// The same cached original service, rooted for the Session method's direct call.
/// This internal lease neither selects another service nor duplicates its fields.
pub struct SessionService(Arc<Service>);
impl SessionService {
    /// Caller evaluates the original new callback argument before nullable
    /// receiver dereference; then invokes this exact local/remote service.
    pub fn open_session(&self, callback: Option<crate::native_window_session_client::WindowSessionCallback>)
        -> binder::Result<Option<crate::native_window_session_client::WindowSession>> {
        self.0.open_session(callback).map_err(|original|
            native_binder_failure_sdk::callback_failure_to_status(original.original))
    }
}
/// Original getWindowManagerService point inside getWindowSession. It is separate
/// from open_session solely to preserve the Java argument/null evaluation order.
pub fn service_for_session() -> Result<Option<SessionService>, CallbackFailure> {
    get_service().map(|service| service.map(SessionService)).map_err(Failure::into_callback_failure)
}

fn selected() -> Option<Arc<Service>> { SERVICE.lock().unwrap_or_else(|error| error.into_inner()).clone() }
fn get_service() -> Result<Option<Arc<Service>>, Failure> {
    let _monitor = CLASS_MONITOR.lock();
    if selected().is_none() {
        // ServiceManager failure is outside the original try/catch. Null is not cached as a
        // permanent miss. Assignment occurs before queries, scale listeners or their exceptions.
        #[cfg(target_os = "android")]
        let binder = crate::native_framework_service_manager::get_service_original("window")
            .map_err(Failure::Animation)?;
        #[cfg(not(target_os = "android"))]
        let binder = native_framework_service_manager_client::get_service("window").map_err(|error|
            Status::from_ndk_fields(error.exception_code, error.transaction_error,
                error.service_specific_error, Some(&error.message), None))?;
        let service = binder.map(|binder| Arc::new(Service {
            local: LocalInterface::query(&binder, DESCRIPTOR), binder,
        }));
        let previous = std::mem::replace(&mut *SERVICE.lock().unwrap_or_else(|error| error.into_inner()),
            service.clone());
        // ServiceManager/Binder instrumentation can reenter before assignment. Releasing an
        // overwritten interface must not invoke foreign cleanup under the short Rust mutex.
        drop(previous);
        if let Some(service) = service {
            let scale = service.animator_scale().map_err(remote_rethrow)?;
            crate::native_value_animator::set_duration_scale(scale).map_err(Failure::Animation)?;
            // Callback reentry sees the already-selected original service. A failed callback
            // or BLAST query leaves it cached, and leaves the previous BLAST value unchanged.
            let blast = service.use_blast().map_err(remote_rethrow)?;
            USE_BLAST.store(blast, Ordering::Relaxed);
        }
    }
    Ok(selected())
}
unsafe extern "C" fn retain(pointer: *const c_void) { Arc::increment_strong_count(pointer.cast::<Service>()); }
unsafe extern "C" fn release(pointer: *const c_void) { drop(Arc::from_raw(pointer.cast::<Service>())); }
/// Original Android setter with same WMG-issued object and producer catch fact.
/// # Safety
/// Typed references/output are live synchronous loans from their same-version issuers.
// API: M:android.view.IWindowManager#setDisplayChangeWindowController(android.view.IDisplayChangeWindowController)
#[no_mangle]
pub unsafe extern "C" fn native_window_manager_sdk_set_display_change_controller(
    service: *const Reference, controller: *const Reference, remote_exception: *mut bool) -> *mut c_void {
    if remote_exception.is_null() { return CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData, "IWindowManager checked fact output is absent")).into_owned_handle(); }
    remote_exception.write(false);
    let result = (|| {
        let service = service.as_ref().ok_or_else(|| crate::native_display_change::CallFailure::local(
            native_throwable_sdk::null_pointer_failure()))?;
        if !service.has_class(native_application_abi::ReferenceClass::WINDOW_MANAGER_SERVICE) {
            return Err(crate::native_display_change::CallFailure::local(CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::InvalidData,
                    "IWindowManager SDK Reference has another allocating owner"))));
        }
        retain(service.as_ptr());
        let service = Arc::from_raw(service.as_ptr().cast::<Service>());
        let controller = controller.as_ref()
            .map(|value| crate::native_display_change::ControllerObject::from_borrowed_reference(value)
                .map(crate::native_display_change::Controller::from_object))
            .transpose().map_err(crate::native_display_change::CallFailure::local)?;
        service.set_display_change_window_controller(controller)
    })();
    match result {
        Ok(()) => std::ptr::null_mut(),
        Err(failure) => {
            remote_exception.write(failure.remote_exception);
            failure.original.into_owned_handle()
        }
    }
}

/// Original registerPinnedTaskListener on this same allocating WMG service.
/// # Safety
/// Service/listener are same-version live API loans; exception output is writable.
// API: M:android.view.IWindowManager#registerPinnedTaskListener(int,android.view.IPinnedTaskListener)
#[no_mangle]
pub unsafe extern "C" fn native_window_manager_sdk_register_pinned_task_listener(
    service: *const Reference, display: i32, listener: *const Reference,
    remote_exception: *mut bool) -> *mut c_void {
    use crate::native_pinned_task_listener::CallFailure;
    remote_exception.write(false);
    let result = (|| {
        let service = service.as_ref().ok_or_else(|| CallFailure::local(native_throwable_sdk::null_pointer_failure()))?;
        if !service.has_class(native_application_abi::ReferenceClass::WINDOW_MANAGER_SERVICE) {
            return Err(CallFailure::local(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData, "IWindowManager SDK Reference has another allocating owner"))));
        }
        retain(service.as_ptr());
        let service = Arc::from_raw(service.as_ptr().cast::<Service>());
        let listener = listener.as_ref().map(|value|
            crate::native_pinned_task_listener::ListenerObject::from_borrowed_reference(value)
                .map(crate::native_pinned_task_listener::Listener::from_object)).transpose().map_err(CallFailure::local)?;
        service.register_pinned_task_listener(display, listener)
    })();
    match result {
        Ok(()) => std::ptr::null_mut(),
        Err(failure) => { remote_exception.write(failure.remote_exception); failure.original.into_owned_handle() },
    }
}

/// Original registration on the allocating WMG service and the actual listener class object.
/// # Safety
/// All typed loans and the synchronous array receiver/output remain valid through return.
// API: M:android.view.IWindowManager#registerDisplayWindowListener(android.view.IDisplayWindowListener)
#[no_mangle]
pub unsafe extern "C" fn native_window_manager_sdk_register_display_window_listener(
    service: *const Reference, listener: *const Reference, remote_exception: *mut bool,
    receive: unsafe extern "C" fn(*mut c_void, *const i32, usize, bool), output: *mut c_void) -> *mut c_void {
    use crate::native_display_window_listener::CallFailure;
    remote_exception.write(false);
    let result = (|| {
        let service = service.as_ref().ok_or_else(|| CallFailure::local(native_throwable_sdk::null_pointer_failure()))?;
        if !service.has_class(native_application_abi::ReferenceClass::WINDOW_MANAGER_SERVICE) {
            return Err(CallFailure::local(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData, "IWindowManager SDK Reference has another allocating owner"))));
        }
        retain(service.as_ptr());
        let service = Arc::from_raw(service.as_ptr().cast::<Service>());
        let listener = listener.as_ref().map(|value|
            crate::native_display_window_listener::ListenerObject::from_borrowed_reference(value)
                .map(crate::native_display_window_listener::Listener::from_object)).transpose().map_err(CallFailure::local)?;
        service.register_display_window_listener(listener)
    })();
    match result {
        Ok(ids) => {
            receive(output, ids.as_ref().map_or(std::ptr::null(), |ids| ids.as_ptr()),
                ids.as_ref().map_or(0, Vec::len), ids.is_some());
            std::ptr::null_mut()
        }
        Err(failure) => { remote_exception.write(failure.remote_exception); failure.original.into_owned_handle() }
    }
}
type Complete = unsafe extern "C" fn(*mut c_void, StatusRef, *mut c_void, *const SharedReference);

// API: M:android.view.IWindowManager#openSession(android.view.IWindowSessionCallback)
unsafe extern "C" fn retain_session(pointer: *const c_void) {
    Arc::increment_strong_count(pointer.cast::<crate::native_window_session_client::WindowSession>());
}
// API: M:android.view.IWindowManager#openSession(android.view.IWindowSessionCallback)
unsafe extern "C" fn release_session(pointer: *const c_void) {
    drop(Arc::from_raw(pointer.cast::<crate::native_window_session_client::WindowSession>()));
}
/// Original openSession and its real Frame Session interface result.
/// # Safety
/// The service/callback are same-version issued loans; result/fact slots are writable for this call.
// API: M:android.view.IWindowManager#openSession(android.view.IWindowSessionCallback)
#[no_mangle]
pub unsafe extern "C" fn native_window_manager_sdk_open_session(service: *const Reference,
    callback: *const Reference, remote_exception: *mut bool, output: *mut Reference,
    present: *mut bool) -> *mut c_void {
    use crate::native_display_window_insets::CallFailure;
    remote_exception.write(false); present.write(false);
    let result = (|| {
        let service = service.as_ref().ok_or_else(|| CallFailure::local(native_throwable_sdk::null_pointer_failure()))?;
        if !service.has_class(native_application_abi::ReferenceClass::WINDOW_MANAGER_SERVICE) {
            return Err(CallFailure::local(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData, "IWindowManager SDK Reference has another allocating owner"))));
        }
        retain(service.as_ptr()); let service = Arc::from_raw(service.as_ptr().cast::<Service>());
        let callback = callback.as_ref().map(|value|
            crate::native_window_session_client::DeclaredCallback::from_reference(value)
                .and_then(|value| value.as_binder())
                .and_then(|binder| crate::native_window_session_client::WindowSessionCallback::from_binder(binder)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)))
            .transpose().map_err(CallFailure::local)?;
        service.open_session(callback)
    })();
    match result {
        Ok(session) => {
            if let Some(session) = session {
                output.write(unsafe { Reference::from_raw_parts( Arc::into_raw(Arc::new(session)).cast(),
                    retain_session, release_session ) });
                present.write(true);
            }
            std::ptr::null_mut()
        }
        Err(failure) => { remote_exception.write(failure.remote_exception); failure.original.into_owned_handle() }
    }
}
/// Original per-display setter with actual producer RemoteException membership.
/// # Safety
/// references and the checked-fact output are live same-version synchronous loans.
// API: M:android.view.IWindowManager#setDisplayWindowInsetsController(int,android.view.IDisplayWindowInsetsController)
#[no_mangle]
pub unsafe extern "C" fn native_window_manager_sdk_set_display_window_insets_controller(
    service: *const Reference, display: i32, controller: *const Reference, remote_exception: *mut bool) -> *mut c_void {
    use crate::native_display_window_insets::CallFailure;
    remote_exception.write(false);
    let result = (|| {
        let service = service.as_ref().ok_or_else(|| CallFailure::local(native_throwable_sdk::null_pointer_failure()))?;
        if !service.has_class(native_application_abi::ReferenceClass::WINDOW_MANAGER_SERVICE) {
            return Err(CallFailure::local(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData, "IWindowManager SDK Reference has another allocating owner"))));
        }
        retain(service.as_ptr());
        let service = Arc::from_raw(service.as_ptr().cast::<Service>());
        let controller = controller.as_ref().map(|value|
            crate::native_display_window_insets::ControllerObject::from_borrowed_reference(value)
                .and_then(crate::native_display_window_insets::Controller::from_object))
            .transpose().map_err(CallFailure::local)?;
        service.set_display_window_insets_controller(display, controller)
    })();
    match result { Ok(()) => std::ptr::null_mut(), Err(failure) => {
        remote_exception.write(failure.remote_exception); failure.original.into_owned_handle() } }
}
/// # Safety
/// service is a live issuing Reference; remote_exception is aligned writable bool
/// storage. A returned failure transfers its one original owned completion.
// API: M:android.view.IWindowManager#updateDisplayWindowRequestedVisibleTypes(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_window_manager_sdk_update_display_window_requested_visible_types(
    service: *const Reference, display: i32, types: i32, remote_exception: *mut bool) -> *mut c_void {
    use crate::native_display_window_insets::CallFailure;
    remote_exception.write(false);
    let result = (|| {
        let service = service.as_ref().ok_or_else(|| CallFailure::local(native_throwable_sdk::null_pointer_failure()))?;
        if !service.has_class(native_application_abi::ReferenceClass::WINDOW_MANAGER_SERVICE) {
            return Err(CallFailure::local(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData, "IWindowManager SDK Reference has another allocating owner"))));
        }
        retain(service.as_ptr());
        let service = Arc::from_raw(service.as_ptr().cast::<Service>());
        service.update_display_window_requested_visible_types(display, types)
    })();
    match result { Ok(()) => std::ptr::null_mut(), Err(failure) => {
        remote_exception.write(failure.remote_exception); failure.original.into_owned_handle() } }
}
/// # Safety
/// complete synchronously borrows status/service and adopts an optional owned Runtime failure.
#[no_mangle]
pub unsafe extern "C" fn native_window_manager_global_get_service(complete: Complete, output: *mut c_void) {
    match get_service() {
        Ok(Some(service)) => {
            let reference = Reference::from_class_parts(Arc::into_raw(service).cast(),
                retain, release, native_application_abi::ReferenceClass::WINDOW_MANAGER_SERVICE);
            // The Binder service and its owner lease can be retained or retired on any thread.
            let reference = SharedReference::from_owned(reference);
            complete(output, StatusRef::OK, std::ptr::null_mut(), &reference);
        },
        Ok(None) => complete(output, StatusRef::OK, std::ptr::null_mut(), std::ptr::null()),
        Err(Failure::Binder(error)) => complete(output, StatusRef::borrow(&error), std::ptr::null_mut(), std::ptr::null()),
        Err(Failure::Animation(error)) => complete(output, StatusRef::OK, error.into_owned_handle(), std::ptr::null()),
    }
}
/// Original WindowManager.hasWindowExtensionsEnabled process-wide static field read.
pub fn has_window_extensions_enabled() -> bool {
    let mut cached = WINDOW_EXTENSIONS_ENABLED.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(value) = *cached { return value; }
    // This fixed, NUL-free key uses the existing native SystemProperties boolean reader;
    // its only error branch is invalid-key construction, impossible for this literal.
    let value = native_system_properties::get_boolean("persist.wm.extensions.enabled", false)
        .expect("fixed WindowManager property key is valid");
    *cached = Some(value);
    value
}
