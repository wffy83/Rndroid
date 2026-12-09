// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Public Activity/Context API implementations used by the selected APP's real superclass.
//! The SDK only transports C objects; the platform resolves its original constructor base.
use crate::native_activity::{ActivityBaseReference, ActivityCallbackReference};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{ResourcesSdkView, Theme};
use std::ffi::c_void;
#[path="cold_sdk.rs"] mod cold;
#[path="home_snapshot_sdk.rs"]mod home_snapshot;
#[path="start_activity.rs"] mod start_activity;
#[path="context_menu_sdk.rs"] mod context_menu;

/// Original public Activity.setTaskDescription on the same attached Activity.
/// # Safety
/// Activity and optional TaskDescription are valid paired SDK references for this call.
// API: M:android.app.Activity#setTaskDescription(android.app.ActivityManager.TaskDescription)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_set_task_description(activity: *const Reference,
    description: *const Reference) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        let description = description.as_ref().map(|description|
            crate::native_activity_manager_task_values::TaskDescription::from_borrowed_reference(description))
            .transpose()?;
        base.set_task_description(description.as_ref())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original inherited ContextWrapper.getDisplay on the actual attached base.
/// # Safety
/// Same complete Activity/Context and writable nullable canonical Display result.
// API: M:android.content.Context#getDisplay()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_get_display(activity:*const Reference,
    present:*mut bool,output:*mut native_display_client::Display)->*mut c_void{
    let result=(||{let base=receiver(activity)?;
        let value=base.0.context.display()?;
        present.write(value.is_some());if let Some(value)=value{output.write(value);}Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Inherited ContextWrapper.registerReceiver on this Activity's exact attached mBase.
/// # Safety
/// Component/receiver/Parcel are borrowed live; an optional Handler transfers one lease.
// API: M:android.content.ContextWrapper#registerReceiver(android.content.BroadcastReceiver,android.content.IntentFilter,String,android.os.Handler,int)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_register_receiver(activity: *const Reference,
    original_receiver: *const Reference, input: *mut c_void, handler: *const c_void) -> *mut c_void {
    let handler = if handler.is_null() { None } else {
        Some(native_handler_runtime::Handler::from_owned_native_handle(handler))
    };
    let result = (|| -> Result<(), CallbackFailure> {
        let mut parcel = binder::binder_impl::BorrowedParcel::from_raw(input.cast())
            .ok_or_else(|| native_binder_failure_sdk::status_to_callback_failure(
                binder::StatusCode::UNEXPECTED_NULL.into()))?;
        parcel.set_data_position(0).map_err(|error|
            native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        let spec = native_context_sdk::ReceiverRegistrationSpec::read_from(&parcel)
            .map_err(|error| native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        let base = receiver(activity)?;
        let callback = base.paired_callback()?;
        let _active_same_component = callback.as_reference();
        let original_receiver = native_context_sdk::NativeBroadcastReceiverObject::from_borrowed_reference(
            &*original_receiver);
        let sticky = base.0.context.register_receiver(&original_receiver, spec, handler.as_ref())?;
        parcel.set_data_position(0).map_err(|error|
            native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        parcel.write(&sticky.is_some()).map_err(|error|
            native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        if let Some(sticky) = sticky {
            sticky.write_to(&mut parcel).map_err(|error|
                native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        }
        Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Inherited ContextWrapper.unregisterReceiver with the same original receiver parameter.
/// # Safety
/// Same component/receiver remain alive on their calling owner until this operation returns.
// API: M:android.content.ContextWrapper#unregisterReceiver(android.content.BroadcastReceiver)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_unregister_receiver(activity: *const Reference,
    original_receiver: *const Reference) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        let callback = base.paired_callback()?;
        let _active_same_component = callback.as_reference();
        let original_receiver = native_context_sdk::NativeBroadcastReceiverObject::from_borrowed_reference(
            &*original_receiver);
        base.0.context.unregister_receiver(&original_receiver)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Inherited ContextWrapper.sendBroadcast(Intent) on this Activity's attached mBase.
/// # Safety
/// Component and ParcelledIntent input are synchronously borrowed until return.
// API: M:android.content.Context#sendBroadcast(android.content.Intent)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_send_broadcast(
    activity: *const Reference,
    input: *mut c_void,
) -> *mut c_void {
    let result = (|| -> Result<(), CallbackFailure> {
        let base = receiver(activity)?;
        let callback = base.paired_callback()?;
        let _active_same_component = callback.as_reference();
        let parcel = binder::binder_impl::BorrowedParcel::from_raw(input.cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        parcel.set_data_position(0).map_err(|error|
            native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        let intent = parcel
            .read::<Option<crate::native_intent::ParcelledIntent>>()
            .map_err(|error| native_binder_failure_sdk::status_to_callback_failure(error.into()))?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        #[cfg(target_os = "android")]
        {
            base.0.context.send_broadcast(intent.value)
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = intent;
            Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "Context.sendBroadcast is Android-only",
            )))
        }
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

pub(super) unsafe fn receiver(reference: *const Reference) -> Result<ActivityBaseReference, CallbackFailure> {
    let reference = reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    ActivityBaseReference::from_borrowed_activity_reference(reference)
        .ok_or_else(|| CallbackFailure::new(InvalidActivityReceiver))
}

/// Runs the original Runnable immediately on Activity.mUiThread or posts it to mHandler.
///
/// # Safety
/// The Activity and Runnable retain their exact original issuers. A shared Runnable
/// retains its complete callback and supplying image across Handler admission.
// API: M:android.app.Activity#runOnUiThread(Runnable)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_run_on_ui_thread(activity: *const Reference,
    runnable: *const native_handler_runtime::runnable_abi::Runnable) -> *mut c_void
{
    let result = (|| {
        let base = receiver(activity)?;
        let current = native_thread_client::Thread::current();
        let on_ui_thread = base.0.attachment.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).ui_thread.as_ref()
            .is_some_and(|thread| thread.as_ptr() == current.as_ptr());
        if on_ui_thread {
            let runnable = runnable.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let failure = (runnable.run)(runnable.instance.as_ptr());
            if !failure.is_null() {
                return Err(CallbackFailure::from_owned_handle(failure));
            }
        } else {
            crate::native_handler_post_sdk_owner::post_runnable(base.handler().clone(),
                runnable.as_ref(), &*activity)?;
        }
        Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Same Activity's inherited ContextWrapper.getSystemService(LauncherApps.class).
/// # Safety
/// Same constructor-issued base and complete calling Activity source through RETURN.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_get_launcher_apps(activity: *const Reference,
    output: *mut ::native_context_sdk::LauncherApps, present: *mut bool) -> *mut c_void {
    manager_result(receiver(activity).and_then(|base| base.0.context.launcher_apps()), output, present)
}

/// # Safety
/// The same constructor-issued Activity base and its independent complete
/// enclosing source remain live through this synchronous token call. No APP
/// lifecycle, Rc operation or Context virtual getter executes here.
// API: M:android.app.Activity#setRequestedOrientation(int)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_set_requested_orientation(activity:*const Reference,
    orientation:i32)->*mut c_void{
    let result=receiver(activity).and_then(|base|base.set_requested_orientation(orientation));
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original Activity.registerRemoteAnimations with its same attached token.
/// The controller, permission, calling identity and registration live in their
/// original ATMS/WMS owners; the Activity keeps no second registration cache.
/// # Safety
/// Both SDK capabilities stay borrowed on this Activity's original callback owner.
// API: M:android.app.Activity#registerRemoteAnimations(android.view.RemoteAnimationDefinition)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_register_remote_animations(
    activity: *const Reference, definition: *const Reference) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        let definition = crate::native_remote_animation::definition_from_sdk_reference(definition)?;
        crate::native_activity_task_manager_framework::activity_client::ActivityClient::get_instance()
            .register_remote_animations(base.activity_token().as_ref(), definition)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original symmetric unregister call; final reference retirement does not call it.
/// # Safety
/// Same original Activity and image remain live until this synchronous call returns.
// API: M:android.app.Activity#unregisterRemoteAnimations()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_unregister_remote_animations(
    activity: *const Reference) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        crate::native_activity_task_manager_framework::activity_client::ActivityClient::get_instance()
            .unregister_remote_animations(base.activity_token().as_ref())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// This actual Context argument is the selected Activity component. Its virtual getters
// execute synchronously on the same owner; AnimationUtils keeps its original single body.
struct ActivityInterpolatorContext<'a>(&'a ActivityCallbackReference);
impl crate::native_animation_utils_interpolator_client::InterpolatorContext for ActivityInterpolatorContext<'_> {
    fn interpolator_resources(&self)
        -> Result<Option<native_system_resources_client::Resources>, CallbackFailure> {
        unsafe { self.0.resources() }
    }
    fn interpolator_theme(&self) -> Result<Option<Theme>, CallbackFailure> {
        unsafe { self.0.theme() }
    }
}

/// AnimationUtils.loadInterpolator(Context,int) for the actual Activity Context argument.
/// Other Context implementations are not interpreted using this component's private layout.
/// # Safety
/// context is the live constructor/factory-issued Activity Reference on its callback owner;
/// output is exclusively writable. Failure leaves output unread, while success transfers
/// one nullable original Interpolator reference for the SDK to adopt exactly once.
// API: M:android.view.animation.AnimationUtils#loadInterpolator(android.content.Context,int)
#[no_mangle]
pub unsafe extern "C" fn native_animation_utils_load_interpolator(context: *const Reference,
    resource: u32, output: *mut *const c_void) -> *mut c_void {
    let result = (|| -> Result<(), CallbackFailure> {
        let base = receiver(context)?;
        let callback = base.paired_callback()?;
        let value = crate::native_animation_utils_interpolator_client::load_interpolator_classified(
            &ActivityInterpolatorContext(&callback), resource)?;
        output.write(value.map_or(std::ptr::null(), |value| value.into_owned_handle()));
        Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

unsafe fn saved_bundle(reference: *const Reference)
    -> Result<Option<crate::native_bundle_object::BundleReference>, CallbackFailure> {
    reference.as_ref().map(|reference|
        crate::native_bundle_object::BundleReference::from_borrowed_reference(reference)
            .ok_or_else(|| CallbackFailure::new(InvalidActivitySavedState))).transpose()
}

/// The inherited public finish invokes the same nullable token's ActivityClient transaction.
/// # Safety
/// The owner-issued component and its code remain live on their actual synchronous owner.
// API: M:android.app.Activity#finish()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_finish(activity: *const Reference) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        let callback = base.paired_callback()?;
        let _same_component = callback.as_reference();
        base.finish()
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Schedules the original asynchronous recreation of this Activity.
/// # Safety
/// activity is a live owner-issued Activity reference through return.
// API: M:android.app.Activity#recreate()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_recreate(activity: *const Reference) -> *mut c_void {
    receiver(activity).and_then(|base| base.recreate())
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Activity.isFinishing's actual inherited field read, not a derived override substitute.
/// # Safety
/// activity is a live owner-issued Activity Reference; output is synchronously writable.
// API: M:android.app.Activity#isFinishing()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_is_finishing(activity: *const Reference,
    output: *mut bool) -> *mut c_void {
    match receiver(activity) {
        Ok(base) => { output.write(base.is_finished()); std::ptr::null_mut() }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// The inherited public Activity.isDestroyed body reads the same performDestroy field.
/// # Safety
/// activity stays live on its calling owner; output is exclusively writable synchronously.
// API: M:android.app.Activity#isDestroyed()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_is_destroyed(activity: *const Reference,
    output: *mut bool) -> *mut c_void {
    match receiver(activity) {
        Ok(base) => { output.write(base.is_destroyed()); std::ptr::null_mut() }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Same superclass field, not a WindowMetrics guess or APP readiness flag.
/// # Safety
/// Same live Activity/base and exclusively writable synchronous output.
// API: M:android.app.Activity#isInMultiWindowMode()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_is_in_multi_window_mode(activity: *const Reference,
    output: *mut bool) -> *mut c_void {
    match receiver(activity) {
        Ok(base) => { output.write(base.is_in_multi_window_mode()); std::ptr::null_mut() }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// The true Activity superclass onStateNotSaved body; H owns its separate Fragment call.
/// # Safety
/// activity is an owner-issued live Activity Reference on its original callback owner.
// API: M:android.app.Activity#onStateNotSaved()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_state_not_saved(activity: *const Reference)
    -> *mut c_void {
    receiver(activity).and_then(|base| base.super_on_state_not_saved()).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// True empty Activity superclass onTopResumedActivityChanged, not a resume substitute.
/// # Safety
/// activity and its code stay live on their original callback owner for the synchronous call.
// API: M:android.app.Activity#onTopResumedActivityChanged(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_top_resumed_activity_changed(
    activity: *const Reference, is_top_resumed: bool) -> *mut c_void {
    receiver(activity).and_then(|base|
        base.super_on_top_resumed_activity_changed(is_top_resumed)).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// The original Activity content setter over its same concrete View and Window.
/// # Safety
/// The borrowed Activity and optional View are live same-version SDK objects on
/// their original serialized owner; no foreign object layout is interpreted.
// API: M:android.app.Activity#setContentView(android.view.View)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_set_content_view(activity: *const Reference,
    view: *const Reference) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        let _callback = base.paired_callback()?;
        let view = view.as_ref().map(|view| {
            crate::native_view::ViewReference::acquire_from_reference(view)?
                .ok_or_else(|| CallbackFailure::new(InvalidActivityContentView))
        }).transpose()?;
        let allocation = view.as_ref().map(|view| view.allocation()).transpose()?;
        base.super_set_content_view(allocation)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original empty superclass onContentChanged, called by the APP's real inherited method.
/// # Safety
/// activity is its live original component on the synchronous callback owner.
// API: M:android.app.Activity#onContentChanged()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_content_changed(activity: *const Reference)
    -> *mut c_void {
    receiver(activity).and_then(|base| base.super_on_content_changed()).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Activity.getWindow returns the original nullable field; it does not realize Decor.
/// # Safety
/// The original component/Window remain live on their main owner. A non-null success
/// writes one owned Window lease; null writes only present=false, failure writes neither.
// API: M:android.app.Activity#getWindow()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_get_window(activity: *const Reference,
    present: *mut bool, output: *mut crate::native_window::sdk_abi::WindowSdkView) -> *mut c_void {
    let result = receiver(activity).and_then(|base| {
        let window = base.0.window.lock().unwrap_or_else(|error| error.into_inner()).clone();
        window.map(|window| crate::native_phone_window::PhoneWindow::sdk_view(&window)).transpose()
    });
    match result {
        Ok(window) => {
            present.write(window.is_some());
            if let Some(window) = window { output.write(window); }
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Publishes the live FragmentManager owned by this Activity.
/// # Safety
/// The Activity is a live issued SDK reference; output accepts one owned reference.
// API: M:android.app.Activity#getFragmentManager()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_get_fragment_manager(activity: *const Reference,
    output: *mut Reference) -> *mut c_void {
    match receiver(activity) {
        Ok(activity) => {
            output.write(crate::native_fragment::export_activity_manager(activity));
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}

/// Actual inherited getLayoutInflater on this selected Activity's original Window.
/// No SDK-side inflater or copied Context is created for the returned object.
/// # Safety
/// activity is a live paired Activity on its original calling owner; output receives
/// one owned inflater lease on success and is untouched on failure.
// API: M:android.app.Activity#getLayoutInflater()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_get_layout_inflater(activity: *const Reference,
    output: *mut native_layout_inflater_client::LayoutInflaterLease) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        // FallbackHome inherits getWindow; this is that method's same nullable field,
        // with its NPE at the following Window.getLayoutInflater dereference.
        let window = base.0.window.lock().unwrap_or_else(|error| error.into_inner()).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        window.borrow_on_owner().layout_inflater_reference()
            .map(|inflater| inflater.as_reference())
    })();
    match result {
        Ok(inflater) => {
            output.write(native_layout_inflater_client::LayoutInflaterLease::issue(inflater));
            std::ptr::null_mut()
        }
        Err(original) => original.into_owned_handle(),
    }
}

/// Actual single-argument superclass onCreate; this call alone writes its mCalled field.
/// # Safety
/// Activity/component/code and any borrowed original Bundle remain live on the actual
/// callback owner. Only an owner-issued non-null state reference is interpreted.
// API: M:android.app.Activity#onCreate(android.os.Bundle)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_create(
    activity: *const Reference, state: *const Reference,
) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        let callback = base.paired_callback()?;
        let state = saved_bundle(state)?;
        base.super_on_create(&callback, state.as_ref())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// The persistent overload's original body virtually invokes onCreate(Bundle). It does
/// not inspect persistentState, copy it or directly substitute the nonvirtual super body.
/// # Safety
/// The paired component/image and state are rooted on the original callback owner.
// API: M:android.app.Activity#onCreate(android.os.Bundle,android.os.PersistableBundle)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_create_persistent(
    activity: *const Reference, state: *const Reference, _persistent_state: *const Reference,
) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        let callback = base.paired_callback()?;
        let state = saved_bundle(state)?;
        callback.on_create(state.as_ref(), None)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Actual protected superclass onPostCreate, preserving title and callback failure prefixes.
/// # Safety
/// The actual component/image and nullable original Bundle remain live on this callback owner.
// API: M:android.app.Activity#onPostCreate(android.os.Bundle)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_post_create(
    activity: *const Reference, state: *const Reference,
) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        let callback = base.paired_callback()?;
        let state = saved_bundle(state)?;
        base.super_on_post_create(&callback, state.as_ref())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// The original persistent superclass overload calls the virtual single-argument method.
/// It does not inspect the PersistableBundle or mark the super call on behalf of the APP.
/// # Safety
/// This same component and borrowed original state are rooted on the actual callback owner.
// API: M:android.app.Activity#onPostCreate(android.os.Bundle,android.os.PersistableBundle)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_post_create_persistent(
    activity: *const Reference, state: *const Reference, _persistent_state: *const Reference,
) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        let callback = base.paired_callback()?;
        let state = saved_bundle(state)?;
        callback.on_post_create(state.as_ref(), None, false)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Actual inherited onTitleChanged, not a field-only replacement for its Window callback.
/// # Safety
/// title is null or synchronously borrowed UTF16, including a distinct non-null empty value.
/// This actual component/image is rooted on its original calling owner.
// API: M:android.app.Activity#onTitleChanged(CharSequence,int)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_title_changed(
    activity: *const Reference, title: *const u16, length: usize, color: i32,
) -> *mut c_void {
    let title = if title.is_null() { None } else { Some(std::slice::from_raw_parts(title, length)) };
    let result = receiver(activity).and_then(|base| base.super_on_title_changed(title, color));
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

impl ActivityBaseReference {
    pub(in crate::native_activity) fn paired_callback(&self) -> Result<ActivityCallbackReference, CallbackFailure> {
        let binding = self.0.callback.lock().unwrap_or_else(|error| error.into_inner()).clone()
            .ok_or_else(|| CallbackFailure::new(crate::native_activity::callbacks::UnpairedActivityCallback))?;
        binding.retain()
    }
}

/// ContextWrapper's original WALLPAPER_SERVICE delegation. The producer returns the
/// cached manager's same object identity and paired opaque API/Context lease, not Globals.
/// # Safety
/// This live component and image are rooted on the original synchronous constructor
/// caller. Success-null writes only present; failure leaves the object output unread.
// API: M:android.content.Context#getSystemService(String)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_get_wallpaper_manager(
    activity: *const Reference, present: *mut bool,
    output: *mut native_wallpaper_manager_client::WallpaperManagerSdkView,
) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        base.0.context.wallpaper_manager()
    })();
    match result {
        Ok(manager) => {
            present.write(manager.is_some());
            if let Some(manager) = manager { output.write(manager.into_sdk_view()); }
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}

/// Same inherited ContextWrapper service lookup on this Activity's attached
/// ContextImpl/outer Context, not a separately selected Application manager.
/// # Safety
/// Same live component and writable owned nullable canonical result slots.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_get_app_widget_manager(activity: *const Reference,
    output: *mut native_context_sdk_abi::AppWidgetManagerHandle, present: *mut bool) -> *mut c_void {
    manager_result(receiver(activity).and_then(|base| base.0.context.app_widget_manager()), output, present)
}

/// Original Activity override of ContextWrapper.attachBaseContext, including legal null.
/// # Safety
/// activity and any non-null context are live owner-issued SDK leases. The synchronous
/// caller retains the actual component/image; no object output is initialized on failure.
// API: M:android.content.ContextWrapper#attachBaseContext(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_attach_base_context(
    activity: *const Reference, context: *const Reference,
) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        let context = context.as_ref().map(|reference|
            crate::native_context_theme_wrapper::BaseContextReference::from_borrowed_reference(reference)
                .ok_or_else(|| CallbackFailure::new(InvalidActivityBaseContext))).transpose()?;
        base.super_attach_base_context(context.as_ref())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Activity.java's actual inherited three-argument onCreateView always returns null.
/// This does not stand in for Factory2's four-argument fragment/virtual-overload body.
/// # Safety
/// activity is the original live SDK receiver. present is writable; output remains
/// uninitialized for the original null result. The original body does not inspect its
/// name/Context/AttributeSet arguments, including their declared non-null annotations.
// API: M:android.app.Activity#onCreateView(String,android.content.Context,android.util.AttributeSet)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_create_view_legacy(
    activity: *const Reference, _name: *const u16, _length: usize,
    _context: *const Reference, _attributes: *const native_system_resources_client::XmlParserSdkView,
    present: *mut bool, _output: *mut Reference,
) -> *mut c_void {
    match receiver(activity) {
        Ok(_) => { present.write(false); std::ptr::null_mut() }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Actual inherited Factory2 overload, including the distinct virtual legacy call.
/// # Safety
/// The borrowed parent/Context/AttributeSet and this component/code remain live through
/// synchronous dispatch. A present result initializes one owned View lease; failure and
/// the original null return do not initialize output. Null name/Context/AttributeSet are
/// passed unchanged to the virtual legacy method; the non-fragment body does not inspect
/// them merely because its Java declaration has a non-null annotation.
/// Non-null AttributeSet points to one paired Parser SDK view; its object lease
/// keeps that original Cursor alive for the entire synchronous virtual dispatch.
// API: M:android.app.Activity#onCreateView(android.view.View,String,android.content.Context,android.util.AttributeSet)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_create_view(
    activity: *const Reference, parent: *const crate::native_view::object_abi::View<'_>, name: *const u16, length: usize,
    context: *const crate::native_view::object_abi::ConstructorContext, attributes: *const native_system_resources_client::XmlParserSdkView,
    present: *mut bool, output: *mut Reference,
) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        let callback = base.paired_callback()?;
        let name = if name.is_null() { None }
            else { Some(std::slice::from_raw_parts(name, length)) };
        base.super_on_create_view(&callback, parent.as_ref(), name,
            context.as_ref(), attributes.as_ref())
    })();
    match result {
        Ok(view) => {
            present.write(view.is_some());
            if let Some(view) = view { output.write(view.into_reference()); }
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Actual default Activity Window.Callback, including its original null-Decor guard.
/// # Safety
/// activity is this live SDK component. attributes is null or its synchronously borrowed
/// original LayoutParams reference; the original null-Decor branch does not dereference it.
// API: M:android.app.Activity#onWindowAttributesChanged(android.view.WindowManager.LayoutParams)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_window_attributes_changed(
    activity: *const Reference, attributes: *const Reference,
) -> *mut c_void {
    let result = receiver(activity).and_then(|base|
        base.super_on_window_attributes_changed(attributes.as_ref()));
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original Activity.getWindowManager's actual nullable superclass field.
/// # Safety
/// Outputs are writable; only a successful present result initializes one owned lease.
// API: M:android.app.Activity#getWindowManager()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_get_window_manager(
    activity: *const Reference, output: *mut Reference, present: *mut bool,
) -> *mut c_void {
    manager_result(receiver(activity).and_then(|base| base.super_get_window_manager()), output, present)
}

/// Original ContextWrapper.getBaseContext's same-object nullable superclass result.
/// # Safety
/// Receiver and outputs are live; a failure does not initialize either output.
// API: M:android.content.ContextWrapper#getBaseContext()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_get_base_context(
    activity: *const Reference, output: *mut Reference, present: *mut bool,
) -> *mut c_void {
    manager_result(receiver(activity).and_then(|base| base.super_get_base_context()), output, present)
}

/// # Safety
/// Called with the attached Activity on MAIN and live result pointers.
// API: M:android.app.Activity#getLastNonConfigurationInstance()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_get_last_non_configuration_instance(
    activity: *const Reference, output: *mut Reference, present: *mut bool,
) -> *mut c_void {
    manager_result(receiver(activity).map(|base| {
        base.0.attachment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_non_configuration_instances.as_ref()
            .and_then(|retained| retained.activity.as_ref().map(|value| value.borrow_on_owner().clone()))
    }), output, present)
}

/// # Safety
/// Same original Activity superclass and synchronous borrowed API output callback.
// API: M:android.content.ContextWrapper#getApplicationContext()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_get_application_context(activity:*const Reference,
    output: *mut c_void, receive: native_application_abi::ApplicationContextReceiver) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        let application = base.0.context.application_context_sdk()?;
        receive(output, application.as_ref().map_or(std::ptr::null(), std::ptr::from_ref));
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Actual superclass onCreateDescription, whose result is the original null CharSequence.
/// # Safety
/// Receiver/outputs are live for this synchronous API call; no output is read on failure.
// API: M:android.app.Activity#onCreateDescription()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_create_description(
    activity: *const Reference, output: *mut Reference, present: *mut bool,
) -> *mut c_void {
    manager_result(receiver(activity).and_then(|base| base.super_on_create_description()), output, present)
}

/// Original inherited ContextThemeWrapper.getResources on the same Activity base.
/// # Safety
/// receiver is this constructor's actual live Activity object. output is writable and
/// uninitialized; a non-null success writes one owned object/API-handle view. A real null
/// writes only present=false, while failure leaves both object output and presence unread.
// API: M:android.content.Context#getResources()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_get_resources(
    activity: *const Reference, output: *mut ResourcesSdkView, present: *mut bool,
) -> *mut c_void {
    let result = (|| {
        let resources = receiver(activity)?.resources()?;
        resources.map(|resources| resources.sdk_view(crate::native_system_resources::system_sdk_view)
            .map_err(crate::native_activity::resource_failure)).transpose()
    })();
    match result {
        Ok(view) => {
            present.write(view.is_some());
            if let Some(view) = view { output.write(view); }
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Original ContextWrapper.getContentResolver on this same attached Activity Context.
/// # Safety
/// output is uninitialized writable original Resolver ABI storage; only success writes
/// its one owned lease. A failure transfers the original CF and leaves output unread.
// API: M:android.content.Context#getContentResolver()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_get_content_resolver(
    activity: *const Reference, output: *mut native_application_abi::ContentResolver,
) -> *mut c_void {
    match receiver(activity).and_then(|activity| activity.0.context.content_resolver()) {
        Ok(resolver) => { output.write(resolver); std::ptr::null_mut() }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// ContextWrapper's inherited UserManager lookup; this is the same mBase/cache selection.
/// # Safety
/// Activity and writable outputs remain live synchronously; success adopts one SDK lease.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_get_user_manager(activity: *const Reference,
    output: *mut ::native_context_sdk::UserManager, present: *mut bool) -> *mut c_void {
    let result = receiver(activity).and_then(|base| base.0.context.user_manager());
    manager_result(result, output, present)
}

/// Inherited PowerManager selection retains its actual Context and display relation.
/// # Safety
/// The same Activity/component and synchronous outputs remain live through the call.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_get_power_manager(activity: *const Reference,
    output: *mut ::native_context_sdk::PowerManager, present: *mut bool) -> *mut c_void {
    manager_result(receiver(activity).and_then(|base| base.0.context.power_manager()), output, present)
}

/// ContextWrapper.getPackageManager delegates to the same attached ApplicationPackageManager.
/// # Safety
/// Outputs are uninitialized; present alone is read on a successful original null result.
// API: M:android.content.Context#getPackageManager()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_get_package_manager(activity: *const Reference,
    output: *mut ::native_context_sdk::PackageManager, present: *mut bool) -> *mut c_void {
    manager_result(receiver(activity).and_then(|base| base.0.context.package_manager()), output, present)
}

unsafe fn manager_result<T>(result: Result<Option<T>, CallbackFailure>,
    output: *mut T, present: *mut bool) -> *mut c_void {
    match result {
        Ok(manager) => {
            present.write(manager.is_some());
            if let Some(manager) = manager { output.write(manager); }
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// ContextWrapper.getPackageName reads the same attached Context at this call point.
/// # Safety
/// The actual Activity and synchronous UTF-8 receiver remain live during this call.
// API: M:android.content.Context#getPackageName()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_get_package_name(activity: *const Reference,
    emit: unsafe extern "C" fn(*mut c_void, *const u8, usize), output: *mut c_void)
    -> *mut c_void {
    match receiver(activity).and_then(|base| base.0.context.package_name()) {
        Ok(name) => { emit(output, name.as_ptr(), name.len()); std::ptr::null_mut() }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Original Activity.getIntent on the actual attached Activity.
/// # Safety
/// The actual Activity is live; output receives one owned Intent reference when present.
// API: M:android.app.Activity#getIntent()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_get_intent(activity: *const Reference,
    output: *mut Reference, present: *mut bool) -> *mut c_void {
    match receiver(activity).and_then(|base| base.sdk_intent()) {
        Ok(value) => {
            present.write(value.is_some());
            if let Some(value) = value { output.write(value); }
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Original Activity override of Context.setTheme: CTW first, then the same PhoneWindow.
/// # Safety
/// The factory's actual component/image remains rooted on its original callback owner.
// API: M:android.content.Context#setTheme(int)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_set_theme(activity: *const Reference,
    resource: u32) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        let callback = base.paired_callback()?;
        base.set_theme(&callback, resource)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original inherited getTheme including the actual same-component onApply/resources calls.
/// # Safety
/// The original synchronous getter runs on the actual component calling thread. output and
/// present are writable; a null result initializes only present=false, not the object output.
// API: M:android.content.Context#getTheme()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_get_theme(
    activity: *const Reference, output: *mut Theme, present: *mut bool,
) -> *mut c_void {
    let result = (|| {
        let activity = receiver(activity)?;
        let callback = activity.paired_callback()?;
        activity.theme(&callback)
    })();
    match result {
        Ok(theme) => {
            present.write(theme.is_some());
            if let Some(theme) = theme { output.write(theme); }
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Activity's true super.onApplyThemeResource, not a default APP callback or applyStyle alone.
/// # Safety
/// Borrowed view is this same Framework Theme supplied by the actual getter/application
/// callback. Its source and component/image remain live throughout the original invocation.
// API: M:android.view.ContextThemeWrapper#onApplyThemeResource(android.content.res.Resources.Theme,int,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_apply_theme_resource(
    activity: *const Reference, theme: *const Theme, resource: u32, first: bool,
) -> *mut c_void {
    let result = (|| {
        let activity = receiver(activity)?;
        let theme = theme.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !theme.has_original_owner() {
            return Err(CallbackFailure::new(InvalidActivityTheme));
        }
        activity.on_apply_theme_resource(theme, resource, first)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// The original protected Activity.onStart superclass, including Application callbacks.
/// # Safety
/// activity is the actual live SDK Activity object on its original calling owner. Its
/// derived component/image is retained across the complete synchronous superclass body.
// API: M:android.app.Activity#onStart()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_start(activity: *const Reference) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        let callback = base.paired_callback()?;
        base.super_on_start(&callback)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original protected Activity.onRestart on this constructor-issued base.
/// # Safety
/// The SDK receiver/component remains live on its original callback owner.
// API: M:android.app.Activity#onRestart()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_restart(activity: *const Reference) -> *mut c_void {
    let result = receiver(activity).map(|base| base.super_on_restart());
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original single-argument superclass save; null outState keeps Window evaluation order.
/// # Safety
/// References are the live SDK Activity/Bundle objects on their synchronous callback owner.
// API: M:android.app.Activity#onSaveInstanceState(android.os.Bundle)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_save_instance_state(activity: *const Reference,
    state: *const Reference) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        let callback = base.paired_callback()?;
        let state = saved_bundle(state)?;
        base.super_on_save_instance_state(&callback, state.as_ref())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original persistent superclass overload dispatches the virtual one-argument method.
/// # Safety
/// Same Activity and nullable SDK states remain rooted on the original synchronous owner.
// API: M:android.app.Activity#onSaveInstanceState(android.os.Bundle,android.os.PersistableBundle)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_save_instance_state_persistent(activity: *const Reference,
    state: *const Reference, _persistent: *const Reference) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        let callback = base.paired_callback()?;
        let state = saved_bundle(state)?;
        callback.on_save_instance_state(state.as_ref(), None, false)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original superclass restoration; the null Window test precedes Bundle dereference.
/// # Safety
/// Same live Activity and nullable SDK Bundle on its synchronous callback owner.
// API: M:android.app.Activity#onRestoreInstanceState(android.os.Bundle)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_restore_instance_state(activity: *const Reference,
    state: *const Reference) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        let state = saved_bundle(state)?;
        base.super_on_restore_instance_state(state.as_ref())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original public superclass call on the same Activity and Configuration.
/// # Safety
/// Both original references stay rooted on the callback owner through RETURN.
// API: M:android.app.Activity#onConfigurationChanged(android.content.res.Configuration)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_configuration_changed(activity: *const Reference,
    configuration: *const Reference) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        let callback = base.paired_callback()?;
        let configuration = configuration.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let configuration = crate::native_configuration::ConfigurationReference::from_borrowed_reference(configuration)?;
        base.super_on_configuration_changed(&callback, &configuration)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original persistent superclass overload calls the one-argument virtual only
/// for a real nonnull saved state; persistentState is intentionally not read.
/// # Safety
/// Same component/image and nullable SDK state objects on their original owner.
// API: M:android.app.Activity#onRestoreInstanceState(android.os.Bundle,android.os.PersistableBundle)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_restore_instance_state_persistent(activity: *const Reference,
    state: *const Reference, _persistent: *const Reference) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        if let Some(state) = state.as_ref() {
            let callback = base.paired_callback()?;
            let state = crate::native_bundle_object::BundleReference::from_borrowed_reference(state)
                .ok_or_else(|| CallbackFailure::new(InvalidActivitySavedState))?;
            callback.on_restore_instance_state(Some(&state), None, false)?;
        }
        Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original protected superclass onResume, not an APP transport completion marker.
/// # Safety
/// activity is the exact live SDK component on its original callback calling owner.
// API: M:android.app.Activity#onResume()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_resume(activity: *const Reference) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        let callback = base.paired_callback()?;
        base.super_on_resume(&callback)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// The real protected onStop body over this factory's same base and component.
/// # Safety
/// activity is the live SDK receiver on its original synchronous owner.
// API: M:android.app.Activity#onStop()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_stop(activity: *const Reference) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        let callback = base.paired_callback()?;
        base.super_on_stop(&callback)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Explicit superclass cleanup, separate from dropping the derived component.
/// # Safety
/// This exact component/image remains live on its original calling owner.
// API: M:android.app.Activity#onDestroy()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_destroy(activity: *const Reference) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        let callback = base.paired_callback()?;
        base.super_on_destroy(&callback)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original protected superclass onPause, preserving callback/IPC error identity.
/// # Safety
/// activity is the same live component; its image lease covers the whole superclass call.
// API: M:android.app.Activity#onPause()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_pause(activity: *const Reference) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        let callback = base.paired_callback()?;
        base.super_on_pause(&callback)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original protected superclass onPostResume over the same component/base pair.
/// # Safety
/// activity is the original live object on its synchronous lifecycle calling owner.
// API: M:android.app.Activity#onPostResume()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_post_resume(activity: *const Reference) -> *mut c_void {
    let result = (|| {
        let base = receiver(activity)?;
        let callback = base.paired_callback()?;
        base.super_on_post_resume(&callback)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original public Activity.onEnterAnimationComplete superclass; not the virtual APP call.
/// # Safety
/// activity is the same live SDK object rooted on its original callback owner.
// API: M:android.app.Activity#onEnterAnimationComplete()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_enter_animation_complete(activity: *const Reference)
    -> *mut c_void {
    receiver(activity).and_then(|base| base.super_on_enter_animation_complete()).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original public Activity.onAttachedToWindow superclass.
/// # Safety
/// activity is the same live SDK object rooted on its callback owner.
// API: M:android.app.Activity#onAttachedToWindow()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_attached_to_window(activity: *const Reference)
    -> *mut c_void {
    receiver(activity).and_then(|base| base.super_on_attached_to_window()).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original public Activity.onDetachedFromWindow superclass.
/// # Safety
/// activity is the same live SDK object rooted on its callback owner.
// API: M:android.app.Activity#onDetachedFromWindow()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_detached_from_window(activity: *const Reference)
    -> *mut c_void {
    receiver(activity).and_then(|base| base.super_on_detached_from_window()).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original public Activity.onWindowFocusChanged superclass.
/// # Safety
/// activity is the same live SDK object rooted on its callback owner.
// API: M:android.app.Activity#onWindowFocusChanged(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_window_focus_changed(activity: *const Reference,
    has_focus: bool) -> *mut c_void {
    receiver(activity).and_then(|base| base.super_on_window_focus_changed(has_focus)).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

#[derive(Debug)]
struct InvalidActivityReceiver;
impl std::fmt::Display for InvalidActivityReceiver {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Activity SDK received no original constructor/component object")
    }
}
impl std::error::Error for InvalidActivityReceiver {}

#[derive(Debug)]
struct InvalidActivityTheme;
impl std::fmt::Display for InvalidActivityTheme {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Activity Theme SDK return has no paired original owner/API handle")
    }
}
impl std::error::Error for InvalidActivityTheme {}

#[derive(Debug)]
struct InvalidActivityBaseContext;
impl std::fmt::Display for InvalidActivityBaseContext {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Activity attachBaseContext SDK argument has no original owner facet")
    }
}
impl std::error::Error for InvalidActivityBaseContext {}

#[derive(Debug)]
struct InvalidActivitySavedState;
impl std::fmt::Display for InvalidActivitySavedState {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Activity callback state is not the original Bundle owner's SDK lease")
    }
}
impl std::error::Error for InvalidActivitySavedState {}

#[derive(Debug)]
struct InvalidActivityContentView;
impl std::fmt::Display for InvalidActivityContentView {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Activity content View has no paired original View SDK allocation")
    }
}
impl std::error::Error for InvalidActivityContentView {}

/// # Safety
/// Borrow the same Activity source and actual Frame MotionEvent on MAIN through RETURN.
// API: M:android.app.Activity#dispatchTouchEvent(android.view.MotionEvent)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_dispatch_touch_event(activity: *const Reference,
    event: *const c_void, handled: *mut bool) -> *mut c_void {
    let result = (|| {
        let event = event.cast::<crate::native_motion_event::MotionEvent>().as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        receiver(activity)?.super_dispatch_touch_event(event)
    })();
    match result { Ok(value) => { handled.write(value); std::ptr::null_mut() }, Err(error) => error.into_owned_handle() }
}

unsafe fn call_activity_key_event(activity: *const Reference, event: *const c_void, handled: *mut bool,
    invoke: unsafe fn(&ActivityBaseReference, &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure>)
    -> *mut c_void {
    let result = (|| {
        let event = event.cast::<crate::native_key_event::KeyEvent>().as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        invoke(&receiver(activity)?, event)
    })();
    match result {
        Ok(value) => { handled.write(value); std::ptr::null_mut() },
        Err(failure) => failure.into_owned_handle(),
    }
}

/// # Safety
/// Both operands are the original Activity and KeyEvent on the Activity's main owner.
// API: M:android.app.Activity#dispatchKeyEvent(android.view.KeyEvent)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_dispatch_key_event(activity: *const Reference,
    event: *const c_void, handled: *mut bool) -> *mut c_void {
    call_activity_key_event(activity, event, handled, ActivityBaseReference::super_dispatch_key_event)
}

/// # Safety
/// Same original Activity and borrowed shortcut KeyEvent on their UI owner.
// API: M:android.app.Activity#dispatchKeyShortcutEvent(android.view.KeyEvent)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_dispatch_key_shortcut_event(activity: *const Reference,
    event: *const c_void, handled: *mut bool) -> *mut c_void {
    call_activity_key_event(activity, event, handled, ActivityBaseReference::super_dispatch_key_shortcut_event)
}

/// # Safety
/// Same original Activity and borrowed shortcut KeyEvent on their UI owner.
// API: M:android.app.Activity#onKeyShortcut(int,android.view.KeyEvent)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_key_shortcut(activity: *const Reference,
    code: i32, event: *const c_void, handled: *mut bool) -> *mut c_void {
    let result = (|| {
        let event = event.cast::<crate::native_key_event::KeyEvent>().as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        receiver(activity)?.super_on_key_shortcut(code, event)
    })();
    match result { Ok(value) => { handled.write(value); std::ptr::null_mut() }, Err(error) => error.into_owned_handle() }
}

/// # Safety
/// Same Activity source and original event borrowed through the inherited callback.
// API: M:android.app.Activity#onKeyDown(int,android.view.KeyEvent)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_key_down(activity: *const Reference,
    event: *const c_void, handled: *mut bool) -> *mut c_void {
    call_activity_key_event(activity, event, handled, ActivityBaseReference::super_on_key_down)
}

/// # Safety
/// Same Activity source and original event borrowed through the inherited callback.
// API: M:android.app.Activity#onKeyUp(int,android.view.KeyEvent)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_key_up(activity: *const Reference,
    event: *const c_void, handled: *mut bool) -> *mut c_void {
    call_activity_key_event(activity, event, handled, ActivityBaseReference::super_on_key_up)
}
/// # Safety
/// Same MAIN Activity/source and actual Frame event until callback/failure RETURN.
// API: M:android.app.Activity#onTouchEvent(android.view.MotionEvent)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_touch_event(activity: *const Reference,
    event: *const c_void, handled: *mut bool) -> *mut c_void {
    let result = (|| {
        let event = event.cast::<crate::native_motion_event::MotionEvent>().as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        receiver(activity)?.super_on_touch_event(event)
    })();
    match result { Ok(value) => { handled.write(value); std::ptr::null_mut() }, Err(error) => error.into_owned_handle() }
}
/// # Safety
/// Same actual Activity/source on MAIN through RETURN.
// API: M:android.app.Activity#onUserInteraction()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_user_interaction(activity: *const Reference) -> *mut c_void {
    receiver(activity).and_then(|base| base.super_on_user_interaction()).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original Activity.onTrimMemory superclass callback.
/// # Safety
/// Same live Activity on its original lifecycle owner.
// API: M:android.app.Activity#onTrimMemory(int)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_on_trim_memory(activity:*const Reference,level:i32)->*mut c_void{
    let result=(||{receiver(activity)?.on_trim_memory(level)})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
