// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless Activity SDK calls to the original resident Framework owner.
//! APP code never adopts that owner's Arc/Rc layout or constructs a second Activity base.

#[cfg(not(native_framework_libcore))]
extern crate self as native_activity_client;
#[cfg(not(native_framework_libcore))]
extern crate native_window_client;

use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
#[cfg(native_framework_libcore)]
use crate::{native_interpolator_client, native_key_event_client, native_motion_event_client};
use native_interpolator_client::Interpolator;
use native_key_event_client::BorrowedKeyEvent;
use native_motion_event_client::BorrowedMotionEvent;
use native_system_resources_client::{Resources, ResourcesSdkView, Theme, XmlParserSdkView};
use std::{ffi::c_void, mem::MaybeUninit};
/// Shared same-cohort Activity image layouts.
#[doc(hidden)]
pub mod image_abi;
/// Typed APP-side Activity factory and callbacks.
#[cfg(not(native_framework_libcore))]
pub mod image;
mod back_client;
#[cfg(not(native_framework_libcore))]
mod action_bar_client;
#[cfg(not(native_framework_libcore))]
pub use action_bar_client::{ActionBar, ActionBarLayoutParams, ActionBarTab, MenuVisibilityListener, OnNavigationListener};
mod cold_client;
mod home_snapshot_client;
#[cfg(not(native_framework_libcore))]
pub use home_snapshot_client::invalidate_home_task_snapshot;
#[cfg(not(native_framework_libcore))]
pub use back_client::{BackInvokedCallback,BackInvokedDispatcher};
#[cfg(not(native_framework_libcore))]
pub mod source_abi;
#[cfg(native_framework_libcore)]
pub use crate::native_activity::source_abi;
#[cfg(not(native_framework_libcore))]
pub mod inflation_abi;
#[cfg(native_framework_libcore)]
pub use crate::native_activity::inflation_abi;
pub use source_abi::Source as ActivitySource;

impl ActivitySource {
    /// Constructs a typed AccessibilityDelegate retaining this Activity only at outward use.
    pub fn new_accessibility_delegate<T: 'static>(
        &self,
        class: &'static native_view_client::AccessibilityDelegateClass<T>,
        value: T,
    ) -> Result<native_view_client::AccessibilityDelegate, CallbackFailure> {
        class.for_activity_source(value, self.field_source())
    }

    fn sdk_base(&self) -> Result<Activity, CallbackFailure> {
        Ok(Activity(self.rooted()?, None, None))
    }

    /// Retains this original Activity for requests to its task owner.
    pub fn task_reference(&self) -> Result<ActivityTaskReference, CallbackFailure> {
        self.rooted_shared().map(ActivityTaskReference)
    }

    /// Gets the original LauncherApps service from this retained Activity Context.
    pub fn launcher_apps(&self) -> Result<Option<native_context_sdk::LauncherApps>, CallbackFailure> {
        self.sdk_base()?.launcher_apps()
    }

    /// Gets the original Activity Context's wallpaper service, including from its worker.
    pub fn wallpaper_manager(&self)
        -> Result<Option<native_wallpaper_manager_client::ContextWallpaperManager>, CallbackFailure> {
        self.sdk_base()?.wallpaper_manager()
    }

    /// Uses the original Activity's cached widget service while its source remains retained.
    pub fn with_app_widget_manager<R>(&self,
        action: impl FnOnce(Option<native_context_sdk::AppWidgetManager>) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        let activity = self.sdk_base()?;
        action(activity.app_widget_manager()?)
    }

    /// Invokes the inherited Factory2 overload from this retained Activity source.
    ///
    /// # Safety
    /// The synchronous arguments, including any parser loan, belong to this
    /// original inflation caller and retain their issuers through the call.
    pub unsafe fn on_create_view(&self, parent: Option<&native_view_client::View<'_>>,
        name: Option<&[u16]>, context: Option<&native_view_client::ConstructorContext>,
        attributes: Option<&XmlParserSdkView>) -> Result<Option<Reference>, CallbackFailure> {
        self.sdk_base()?.on_create_view(parent, name, context, attributes)
    }


    /// Retains the original Activity metadata issued by its checked constructor Context.
    pub fn from_context_component(component: native_view_client::ContextComponent) -> Self {
        let (object, root, field_source, allocation_identity) = component.into_activity_source_parts();
        // This Context result seals the two matching resident leases and their root operation.
        unsafe {
            Self {
                object: SharedReference::from_owned(object),
                root,
                field_source: SharedReference::from_owned(field_source),
                allocation_identity,
            }
        }
    }
}

extern "C" {
    fn native_activity_sdk_get_launcher_apps(activity: *const Reference,
        output: *mut native_context_sdk::LauncherApps, present: *mut bool) -> *mut c_void;
    fn native_activity_sdk_get_window_manager(activity: *const Reference,
        output: *mut Reference, present: *mut bool) -> *mut c_void;
    fn native_activity_sdk_get_base_context(activity: *const Reference,
        output: *mut Reference, present: *mut bool) -> *mut c_void;
    fn native_activity_sdk_get_last_non_configuration_instance(activity: *const Reference,
        output: *mut Reference, present: *mut bool) -> *mut c_void;
    fn native_activity_sdk_on_create_description(activity: *const Reference,
        output: *mut Reference, present: *mut bool) -> *mut c_void;
    fn native_activity_sdk_get_layout_inflater(activity: *const Reference,
        output: *mut native_layout_inflater_client::LayoutInflaterLease) -> *mut c_void;
    fn native_activity_sdk_set_content_view(activity: *const Reference, view: *const Reference) -> *mut c_void;
    fn native_activity_sdk_on_content_changed(activity: *const Reference) -> *mut c_void;
    fn native_activity_sdk_finish(activity: *const Reference) -> *mut c_void;
    fn native_activity_sdk_recreate(activity: *const Reference) -> *mut c_void;
    fn native_activity_sdk_is_finishing(activity: *const Reference, output: *mut bool) -> *mut c_void;
    fn native_activity_sdk_is_destroyed(activity: *const Reference, output: *mut bool) -> *mut c_void;
    fn native_activity_sdk_on_state_not_saved(activity: *const Reference) -> *mut c_void;
    fn native_activity_sdk_on_top_resumed_activity_changed(activity: *const Reference,
        is_top_resumed: bool) -> *mut c_void;
    fn native_activity_sdk_get_window(activity: *const Reference,
        present: *mut bool, output: *mut crate::native_window_client::WindowSdkView) -> *mut c_void;
    fn native_activity_sdk_context_menu_registration(activity: &Reference, view: &Reference, register: bool) -> *mut c_void;
    fn native_activity_sdk_close_context_menu(activity: &Reference) -> *mut c_void;
    fn native_activity_sdk_get_wallpaper_manager(activity: *const Reference,
        present: *mut bool, output: *mut native_wallpaper_manager_client::WallpaperManagerSdkView)
        -> *mut c_void;
    fn native_activity_sdk_attach_base_context(activity: *const Reference,
        context: *const Reference) -> *mut c_void;
    fn native_activity_sdk_on_create_view(activity: *const Reference,
        parent: *const native_view_client::View<'_>, name: *const u16, length: usize,
        context: *const native_view_client::ConstructorContext, attributes: *const XmlParserSdkView,
        present: *mut bool, output: *mut Reference) -> *mut c_void;
    fn native_activity_sdk_on_create_view_legacy(activity: *const Reference,
        name: *const u16, length: usize, context: *const Reference, attributes: *const XmlParserSdkView,
        present: *mut bool, output: *mut Reference) -> *mut c_void;
    fn native_activity_sdk_new(output: *mut native_view_client::ConstructorContext,
        source: *mut ActivitySource) -> *mut c_void;
    fn native_activity_sdk_on_create(activity: *const Reference, state: *const Reference)
        -> *mut c_void;
    fn native_activity_sdk_on_create_persistent(activity: *const Reference,
        state: *const Reference, persistent_state: *const Reference) -> *mut c_void;
    fn native_activity_sdk_on_post_create(activity: *const Reference, state: *const Reference)
        -> *mut c_void;
    fn native_activity_sdk_on_post_create_persistent(activity: *const Reference,
        state: *const Reference, persistent_state: *const Reference) -> *mut c_void;
    fn native_activity_sdk_on_title_changed(activity: *const Reference,
        title: *const u16, length: usize, color: i32) -> *mut c_void;
    fn native_activity_sdk_get_resources(activity: *const Reference,
        output: *mut ResourcesSdkView, present: *mut bool) -> *mut c_void;
    fn native_activity_sdk_get_content_resolver(activity: *const Reference,
        output: *mut native_application_abi::ContentResolver) -> *mut c_void;
    fn native_activity_sdk_get_user_manager(activity: *const Reference,
        output: *mut native_context_sdk::UserManager, present: *mut bool) -> *mut c_void;
    fn native_activity_sdk_get_power_manager(activity: *const Reference,
        output: *mut native_context_sdk::PowerManager, present: *mut bool) -> *mut c_void;
    fn native_activity_sdk_get_package_manager(activity: *const Reference,
        output: *mut native_context_sdk::PackageManager, present: *mut bool) -> *mut c_void;
    fn native_activity_sdk_get_package_name(activity: *const Reference,
        emit: unsafe extern "C" fn(*mut c_void, *const u8, usize), output: *mut c_void)
        -> *mut c_void;
    fn native_activity_sdk_set_theme(activity: *const Reference, resource: u32) -> *mut c_void;
    fn native_activity_sdk_get_intent(activity: *const Reference,
        output: *mut Reference, present: *mut bool) -> *mut c_void;
    fn native_activity_sdk_get_theme(activity: *const Reference,
        output: *mut Theme, present: *mut bool) -> *mut c_void;
    fn native_activity_sdk_on_apply_theme_resource(activity: *const Reference,
        theme: *const Theme, resource: u32, first: bool) -> *mut c_void;
    fn native_activity_sdk_on_start(activity: *const Reference) -> *mut c_void;
    fn native_activity_sdk_on_restart(activity: *const Reference) -> *mut c_void;
    fn native_activity_sdk_on_save_instance_state(activity: *const Reference,
        state: *const Reference) -> *mut c_void;
    fn native_activity_sdk_on_save_instance_state_persistent(activity: *const Reference,
        state: *const Reference, persistent: *const Reference) -> *mut c_void;
    fn native_activity_sdk_on_restore_instance_state(activity: *const Reference,
        state: *const Reference) -> *mut c_void;
    fn native_activity_sdk_on_configuration_changed(activity: *const Reference,
        configuration: *const Reference) -> *mut c_void;
    fn native_activity_sdk_on_restore_instance_state_persistent(activity: *const Reference,
        state: *const Reference, persistent: *const Reference) -> *mut c_void;
    fn native_activity_sdk_on_resume(activity: *const Reference) -> *mut c_void;
    fn native_activity_sdk_on_pause(activity: *const Reference) -> *mut c_void;
    fn native_activity_sdk_on_stop(activity: *const Reference) -> *mut c_void;
    fn native_activity_sdk_on_destroy(activity: *const Reference) -> *mut c_void;
    fn native_activity_sdk_on_window_attributes_changed(activity: *const Reference,
        attributes: *const Reference) -> *mut c_void;
    fn native_activity_sdk_on_post_resume(activity: *const Reference) -> *mut c_void;
    fn native_activity_sdk_on_trim_memory(activity: *const Reference, level:i32) -> *mut c_void;
    fn native_activity_sdk_on_enter_animation_complete(activity: *const Reference) -> *mut c_void;
    fn native_activity_sdk_on_attached_to_window(activity: *const Reference) -> *mut c_void;
    fn native_activity_sdk_on_detached_from_window(activity: *const Reference) -> *mut c_void;
    fn native_activity_sdk_on_window_focus_changed(activity: *const Reference, has_focus: bool) -> *mut c_void;
}

/// One superclass object created by the original public Activity constructor. The derived
/// APP is separately owned by the actual factory component and main-H record, never by H new.
#[derive(Clone)]
pub struct Activity(Reference, Option<(SharedReference, native_view_client::object_abi::ContextClassProject)>, Option<ActivitySource>);

fn inherited_resources(base: &Reference) -> Result<Option<Resources>, CallbackFailure> {
    let mut view = MaybeUninit::uninit();
    let mut present = false;
    let failure = unsafe { native_activity_sdk_get_resources(base, view.as_mut_ptr(), &mut present) };
    if failure.is_null() {
        Ok(if present { Some(Resources::from_sdk_view(unsafe { view.assume_init() })) } else { None })
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}

/// The original Activity lease for task requests that use its resident Binder token.
#[derive(Clone)]
pub struct ActivityTaskReference(SharedReference);

impl ActivityTaskReference {
    /// Borrows this lease while a callback is submitted with its original Activity source.
    pub fn as_source(&self) -> &Reference { self.0.as_reference() }
    /// The original Activity task source, including off-thread final release.
    pub fn shared_source(&self) -> &SharedReference { &self.0 }

    /// Requests orientation for the same Activity token.
    pub fn set_requested_orientation(&self, orientation: i32) -> Result<(), CallbackFailure> {
        set_requested_orientation(self.0.as_reference(), orientation)
    }
}

fn set_requested_orientation(activity: &Reference, orientation: i32) -> Result<(), CallbackFailure> {
    extern "C" {
        fn native_activity_sdk_set_requested_orientation(activity: *const Reference,
            orientation: i32) -> *mut c_void;
    }
    let failure = unsafe { native_activity_sdk_set_requested_orientation(activity, orientation) };
    if failure.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}

/// A complete Activity lease exposing its original cross-thread dispatch operation.
#[derive(Clone)]
pub struct ActivityUiThread(SharedReference);

impl ActivityUiThread {
    /// Runs this Runnable on the original Activity's UI thread.
    pub fn run_on_ui_thread(&self, runnable: &native_handler_runtime::runnable_abi::SharedRunnable<'_>)
        -> Result<(), CallbackFailure>
    {
        extern "C" {
            fn native_activity_sdk_run_on_ui_thread(activity: *const Reference,
                runnable: *const native_handler_runtime::runnable_abi::Runnable) -> *mut c_void;
        }
        let descriptor = runnable.descriptor();
        unsafe {
            let failure = native_activity_sdk_run_on_ui_thread(self.0.as_reference(), &descriptor);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }
}

/// Same Framework ActivityManager.TaskDescription allocated by its original constructor.
pub struct TaskDescription(Reference);

impl TaskDescription {
    /// Legacy TaskDescription(label, bitmap, primaryColor), with nullable label and Bitmap.
    pub fn new_with_bitmap(label: Option<&[u16]>, bitmap: Option<&native_bitmap_client::Bitmap>,
        primary_color: i32) -> Result<Self, CallbackFailure> {
        extern "C" {
            fn native_task_description_sdk_new_bitmap(label: *const u16, length: usize,
                bitmap: *const Reference, color: i32, output: *mut Reference) -> *mut c_void;
        }
        let (label, length) = label.map_or((std::ptr::null(), 0), |label| (label.as_ptr(), label.len()));
        let bitmap = bitmap.map_or(std::ptr::null(), |bitmap| bitmap.as_reference());
        let mut output = std::mem::MaybeUninit::uninit();
        unsafe {
            let failure = native_task_description_sdk_new_bitmap(label, length, bitmap,
                primary_color, output.as_mut_ptr());
            if !failure.is_null() { return Err(CallbackFailure::from_owned_handle(failure)); }
            Ok(Self(output.assume_init()))
        }
    }
}

impl Activity {
    /// Retains this same Activity for its original UI thread dispatch operation.
    ///
    pub fn ui_thread(&self) -> ActivityUiThread {
        ActivityUiThread(unsafe { SharedReference::from_owned(self.0.clone()) })
    }

    /// Original Activity.setTaskDescription on the same Activity receiver.
    pub fn set_task_description(&self, description: Option<&TaskDescription>) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_activity_sdk_set_task_description(activity: *const Reference,
                description: *const Reference) -> *mut c_void;
        }
        let description = description.map_or(std::ptr::null(), |description| &description.0);
        unsafe {
            let failure = native_activity_sdk_set_task_description(&self.0, description);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }
    /// Dispatches a KeyEvent borrowed from original Framework input delivery.
    pub fn dispatch_key_event(&self, event: BorrowedKeyEvent<'_>) -> Result<bool, CallbackFailure> {
        self.call_key_event(event, native_activity_sdk_dispatch_key_event)
    }

    /// Dispatches the original shortcut KeyEvent to this Activity's Window hierarchy.
    pub fn dispatch_key_shortcut_event(&self, event: BorrowedKeyEvent<'_>) -> Result<bool, CallbackFailure> {
        self.call_key_event(event, native_activity_sdk_dispatch_key_shortcut_event)
    }

    /// Invokes Activity's inherited shortcut handling, including the installed ActionBar.
    pub fn on_key_shortcut(&self, code: i32, event: BorrowedKeyEvent<'_>) -> Result<bool, CallbackFailure> {
        let mut handled = false;
        let failure = unsafe { native_activity_sdk_on_key_shortcut(&self.0, code, event.as_raw(), &mut handled) };
        if failure.is_null() { Ok(handled) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Invokes the original Activity superclass key-down handler.
    pub fn on_key_down(&self, event: BorrowedKeyEvent<'_>) -> Result<bool, CallbackFailure> {
        self.call_key_event(event, native_activity_sdk_on_key_down)
    }

    /// Invokes the original Activity superclass key-up handler.
    pub fn on_key_up(&self, event: BorrowedKeyEvent<'_>) -> Result<bool, CallbackFailure> {
        self.call_key_event(event, native_activity_sdk_on_key_up)
    }

    fn call_key_event(&self, event: BorrowedKeyEvent<'_>,
        invoke: unsafe extern "C" fn(*const Reference, *const c_void, *mut bool) -> *mut c_void)
        -> Result<bool, CallbackFailure> {
        let mut handled = false;
        let failure = unsafe { invoke(&self.0, event.as_raw(), &mut handled) };
        if failure.is_null() { Ok(handled) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Original AnimationUtils.loadInterpolator using this Activity's Context.
    pub fn load_interpolator(&self, resource: u32) -> Result<Option<Interpolator>, CallbackFailure> {
        extern "C" {
            fn native_animation_utils_load_interpolator(context: *const Reference, resource: u32,
                output: *mut *const c_void) -> *mut c_void;
        }
        let mut output = std::ptr::null();
        let failure = unsafe { native_animation_utils_load_interpolator(&self.0, resource, &mut output) };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        Ok((!output.is_null()).then(|| unsafe { Interpolator::from_owned_handle(output) }))
    }

    /// Original startActivity(Intent, Bundle) on the attached Activity.
    pub fn start_activity(&self, intent: &native_intent_sdk::Intent,
        options: Option<&native_bundle_object_client::Bundle>) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_activity_sdk_start_activity(activity: *const Reference, intent: *const Reference,
                options: *const Reference) -> *mut c_void;
        }
        let options = options.map(native_bundle_object_client::Bundle::as_reference);
        let failure = unsafe { native_activity_sdk_start_activity(&self.0, intent.as_reference(),
            options.as_ref().map_or(std::ptr::null(), std::ptr::from_ref)) };
        if failure.is_null() { Ok(()) } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }

    /// Gets the Activity's original AppWidgetManager.
    pub fn app_widget_manager(&self) -> Result<Option<native_context_sdk::AppWidgetManager>, CallbackFailure> {
        extern "C" {
            fn native_activity_sdk_get_app_widget_manager(activity: *const Reference,
                output: *mut native_context_sdk::AppWidgetManagerHandle,
                present: *mut bool) -> *mut c_void;
        }
        self.manager_result(native_activity_sdk_get_app_widget_manager)
            .map(|manager| manager.map(native_context_sdk::AppWidgetManager::from_sdk_handle))
    }
    /// Sets orientation for the Activity's original token.
    pub fn set_requested_orientation(&self, orientation: i32) -> Result<(), CallbackFailure> {
        set_requested_orientation(&self.0, orientation)
    }

    /// Retains the resident base Activity for original Binder task requests.
    pub fn task_reference(&self) -> ActivityTaskReference {
        // The base issuer supports retain/release through its resident atomic lease.
        ActivityTaskReference(unsafe { SharedReference::from_owned(self.base_reference()) })
    }

    /// Returns the original Application context, if attached.
    pub fn application_context(&self)
        -> Result<Option<native_application_client::ApplicationContext>, CallbackFailure> {
        extern "C" {
            fn native_activity_sdk_get_application_context(activity: *const Reference, output: *mut c_void,
                receive: native_application_abi::ApplicationContextReceiver) -> *mut c_void;
        }
        let mut failure = std::ptr::null_mut();
        let result = unsafe { native_application_abi::ApplicationContextResult::collect(|receive, output| {
            failure = native_activity_sdk_get_application_context(&self.0, output, receive);
        }) };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        Ok(result.expect("synchronous same Activity getApplicationContext result").map(Into::into))
    }
    /// Returns the FragmentManager owned by this Activity and its Window.
    #[cfg(not(native_framework_libcore))]
    pub fn fragment_manager(&self) -> Result<native_fragment_client::FragmentManager, CallbackFailure> {
        extern "C" {
            fn native_activity_sdk_get_fragment_manager(activity: *const Reference,
                output: *mut native_fragment_client::FragmentManager) -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        let failure = unsafe { native_activity_sdk_get_fragment_manager(&self.0, output.as_mut_ptr()) };
        if failure.is_null() {
            Ok(unsafe { output.assume_init() })
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// Original Activity registration through its same token and ActivityClient.
    /// No SDK Binder controller or duplicate registration state is introduced.
    pub fn register_remote_animations(&self,
        definition: Option<&native_remote_animation_client::RemoteAnimationDefinition>)
        -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_activity_sdk_register_remote_animations(activity: *const Reference,
                definition: *const Reference) -> *mut c_void;
        }
        unsafe {
            let failure = native_activity_sdk_register_remote_animations(&self.0,
                definition.map_or(std::ptr::null(), |definition| definition.as_reference()));
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }
    /// Unregisters remote animations on the original token.
    pub fn unregister_remote_animations(&self) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_activity_sdk_unregister_remote_animations(activity: *const Reference) -> *mut c_void;
        }
        unsafe {
            let failure = native_activity_sdk_unregister_remote_animations(&self.0);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }
    /// Gets the original WindowManager service.
    pub fn window_manager(&self) -> Result<Option<native_context_sdk::WindowManager>, CallbackFailure> {
        let value = self.window_manager_reference()?;
        // This API itself issued the shared, original Activity manager reference.
        Ok(value.map(|reference| unsafe { native_context_sdk::WindowManager::from_activity_reference(reference) }))
    }

    fn window_manager_reference(&self) -> Result<Option<Reference>, CallbackFailure> {
        unsafe { self.nullable_object(native_activity_sdk_get_window_manager) }
    }

    /// Gets the original base context, if attached.
    pub fn base_context(&self) -> Result<Option<Reference>, CallbackFailure> {
        unsafe {
            self.nullable_object(native_activity_sdk_get_base_context)
        }
    }

    /// Returns the Activity’s retained configuration object, if present.
    pub fn last_non_configuration_instance(&self) -> Result<Option<Reference>, CallbackFailure> {
        unsafe {
            self.nullable_object(native_activity_sdk_get_last_non_configuration_instance)
        }
    }

    /// Superclass nullable CharSequence callback; the object is not converted into String.
    pub fn on_create_description(&self) -> Result<Option<Reference>, CallbackFailure> {
        unsafe { self.nullable_object(native_activity_sdk_on_create_description) }
    }

    unsafe fn nullable_object(&self, getter: unsafe extern "C" fn(
        *const Reference, *mut Reference, *mut bool) -> *mut c_void)
        -> Result<Option<Reference>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let mut present = MaybeUninit::uninit();
        let failure = getter(&self.0, output.as_mut_ptr(), present.as_mut_ptr());
        if !failure.is_null() { return Err(CallbackFailure::from_owned_handle(failure)); }
        Ok(if present.assume_init() { Some(output.assume_init()) } else { None })
    }

    /// Gets the original PhoneWindow’s LayoutInflater.
    pub fn layout_inflater(&self)
        -> Result<native_layout_inflater_client::LayoutInflater, CallbackFailure> {
        unsafe {
            let mut output = MaybeUninit::uninit();
            let failure = native_activity_sdk_get_layout_inflater(&self.0, output.as_mut_ptr());
            if !failure.is_null() { return Err(CallbackFailure::from_owned_handle(failure)); }
            Ok(native_layout_inflater_client::LayoutInflater::from_lease(output.assume_init()))
        }
    }
    /// Installs the View in the original Window.
    pub fn set_content_view(&self, view: Option<&native_view_client::View>)
        -> Result<(), CallbackFailure> {
        unsafe {
            let failure = native_activity_sdk_set_content_view(&self.0,
                view.map_or(std::ptr::null(), |view| view.as_reference() as *const Reference));
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }
    /// Inherited registerReceiver on this exact Activity's original ContextWrapper base.
    /// The base retains its paired component while the existing Context registration runs.
    pub fn register_receiver(&self, receiver: &native_context_sdk::NativeBroadcastReceiverObject,
        registration: native_context_sdk::ReceiverRegistrationSpec,
        handler: Option<&native_handler_runtime::Handler>)
        -> Result<Option<native_context_sdk::Intent>, CallbackFailure> {
        use binder::unstable_api::AsNative;
        extern "C" {
            fn native_activity_sdk_register_receiver(activity: *const Reference,
                receiver: *const Reference, input: *mut std::ffi::c_void,
                handler: *const std::ffi::c_void) -> *mut std::ffi::c_void;
        }
        let mut parcel = binder::binder_impl::Parcel::new();
        registration.write_to(&mut parcel.borrowed()).map_err(|error|
            native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        let failure = unsafe {
            native_activity_sdk_register_receiver(&self.0, receiver.as_reference(),
                parcel.as_native_mut().cast(), handler.map_or(std::ptr::null(), |handler|
                    handler.clone().into_owned_native_handle()))
        };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        unsafe { parcel.set_data_position(0) }.map_err(|error|
            native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        if parcel.read::<bool>().map_err(|error|
            native_binder_failure_sdk::status_to_callback_failure(error.into()))? {
            native_context_sdk::Intent::read_from(&parcel.borrowed()).map(Some).map_err(|error|
                native_binder_failure_sdk::status_to_callback_failure(error.into()))
        } else { Ok(None) }
    }
    /// Explicit original unregisterReceiver; receiver Drop never performs this operation.
    pub fn unregister_receiver(&self, receiver: &native_context_sdk::NativeBroadcastReceiverObject)
        -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_activity_sdk_unregister_receiver(activity: *const Reference,
                receiver: *const Reference) -> *mut std::ffi::c_void;
        }
        let failure = unsafe { native_activity_sdk_unregister_receiver(&self.0, receiver.as_reference()) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Inherited Context.sendBroadcast(Intent) on this Activity's attached Context.
    pub fn send_broadcast(&self, intent: &native_intent_sdk::Intent) -> Result<(), CallbackFailure> {
        unsafe {
            use binder::unstable_api::AsNative;
            extern "C" {
                fn native_activity_sdk_send_broadcast(
                    activity: *const Reference,
                    input: *mut std::ffi::c_void,
                ) -> *mut std::ffi::c_void;
            }
            let mut parcel = binder::binder_impl::Parcel::new();
            let mut borrowed = parcel.borrowed();
            borrowed.write(&1i32).map_err(|error|
                native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
            intent.write_to_parcel(&mut borrowed)?;
            let failure = native_activity_sdk_send_broadcast(&self.0, parcel.as_native_mut().cast());
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }
    /// Original inherited onContentChanged superclass dispatch.
    pub fn on_content_changed(&self) -> Result<(), CallbackFailure> {
        unsafe {
            let failure = native_activity_sdk_on_content_changed(&self.0);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }
    /// The actual inherited finish transaction and Autofill suffix on this same Activity.
    /// The paired component is retained by the Framework through the call.
    pub fn finish(&self) -> Result<(), CallbackFailure> {
        let failure = unsafe { native_activity_sdk_finish(&self.0) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Original Activity.recreate on this same instance and main Looper.
    /// The SDK receiver stays on its owning thread through enqueue.
    pub fn recreate(&self) -> Result<(), CallbackFailure> {
        let failure = unsafe { native_activity_sdk_recreate(&self.0) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Actual inherited Activity.isFinishing body on this same constructor base.
    /// The SDK lease retains the original Activity through this read.
    pub fn is_finishing(&self) -> Result<bool, CallbackFailure> {
        let mut value = false;
        let failure = unsafe { native_activity_sdk_is_finishing(&self.0, &mut value) };
        if failure.is_null() { Ok(value) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Actual inherited Activity.isDestroyed, not a cached Record or APP-side boolean.
    /// The SDK lease retains the original Activity through this read.
    pub fn is_destroyed(&self) -> Result<bool, CallbackFailure> {
        let mut value = false;
        let failure = unsafe { native_activity_sdk_is_destroyed(&self.0, &mut value) };
        if failure.is_null() { Ok(value) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// The selected APP's real inherited Activity.onStateNotSaved superclass call.
    pub fn on_state_not_saved(&self) -> Result<(), CallbackFailure> {
        unsafe {
            let failure = native_activity_sdk_on_state_not_saved(&self.0);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }

    /// Original inherited callback; this does not performResume or mark a super-call flag.
    pub fn on_top_resumed_activity_changed(&self, is_top_resumed: bool)
        -> Result<(), CallbackFailure> {
        unsafe {
            let failure = native_activity_sdk_on_top_resumed_activity_changed(&self.0, is_top_resumed);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }

    /// Returns the original Window, if present.
    pub fn window(&self) -> Result<Option<crate::native_window_client::Window>, CallbackFailure> {
        unsafe {
            let mut present = false;
            let mut output = MaybeUninit::uninit();
            let failure = native_activity_sdk_get_window(&self.0, &mut present, output.as_mut_ptr());
            if !failure.is_null() { return Err(CallbackFailure::from_owned_handle(failure)); }
            Ok(if present { Some(crate::native_window_client::Window::from_sdk_view(output.assume_init())) } else { None })
        }
    }

    /// Starts a primary contextual action mode on this Activity's original DecorView.
    pub fn start_action_mode<T: native_view_client::action_mode::ActionModeCallback>(
        &self, callback: std::rc::Rc<T>,
    ) -> Result<Option<native_view_client::action_mode::ActionMode>, CallbackFailure> {
        self.window()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .decor_view()?.start_action_mode(callback)
    }

    /// Installs this Activity's context-menu creation callback on the View.
    pub fn register_for_context_menu(&self, view: &native_view_client::View<'_>) -> Result<(), CallbackFailure> {
        self.context_menu_registration(view, true)
    }

    /// Clears the View's current context-menu creation listener.
    pub fn unregister_for_context_menu(&self, view: &native_view_client::View<'_>) -> Result<(), CallbackFailure> {
        self.context_menu_registration(view, false)
    }

    fn context_menu_registration(&self, view: &native_view_client::View<'_>, register: bool) -> Result<(), CallbackFailure> {
        let failure = unsafe { native_activity_sdk_context_menu_registration(&self.0, view.as_reference(), register) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Opens the supplied View's context menu through its normal parent path.
    pub fn open_context_menu(&self, view: &native_view_client::View<'_>) -> Result<(), CallbackFailure> {
        view.show_context_menu().map(|_| ())
    }

    /// Closes the most recently opened context menu of this Activity's Window.
    pub fn close_context_menu(&self) -> Result<(), CallbackFailure> {
        let failure = unsafe { native_activity_sdk_close_context_menu(&self.0) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Gets the original wallpaper service from this Activity.
    pub fn wallpaper_manager(&self)
        -> Result<Option<native_wallpaper_manager_client::ContextWallpaperManager>, CallbackFailure> {
        unsafe {
            let mut present = false;
            let mut output = MaybeUninit::uninit();
            let failure = native_activity_sdk_get_wallpaper_manager(&self.0, &mut present, output.as_mut_ptr());
            if !failure.is_null() { return Err(CallbackFailure::from_owned_handle(failure)); }
            Ok(if present { Some(native_wallpaper_manager_client::ContextWallpaperManager::from_sdk_view(
                output.assume_init())) } else { None })
        }
    }
    /// Actual inherited onCreate(Bundle); nullable state is borrowed without a Parcel copy.
    pub fn on_create(&self, state: Option<&native_application_abi::ActivitySavedState>) -> Result<(), CallbackFailure> {
        let failure = unsafe { native_activity_sdk_on_create(&self.0,
            state.map_or(std::ptr::null(), |state| state.as_reference())) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// The separate public persistent overload; its null argument still selects this
    /// overload when APP code called it, rather than being inferred from value shape.
    pub fn on_create_persistent(&self, state: Option<&native_application_abi::ActivitySavedState>,
        persistent_state: Option<&native_application_abi::ActivityPersistentState>) -> Result<(), CallbackFailure> {
        let failure = unsafe { native_activity_sdk_on_create_persistent(&self.0,
            state.map_or(std::ptr::null(), |state| state.as_reference()),
            persistent_state.map_or(std::ptr::null(), |state| state.as_reference())) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Actual inherited single-argument onPostCreate; only its real body marks mCalled.
    pub fn on_post_create(&self, state: Option<&native_application_abi::ActivitySavedState>) -> Result<(), CallbackFailure> {
        let failure = unsafe { native_activity_sdk_on_post_create(&self.0,
            state.map_or(std::ptr::null(), |state| state.as_reference())) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Actual public overload, with a nullable PersistentBundle and virtual one-arg suffix.
    pub fn on_post_create_persistent(&self, state: Option<&native_application_abi::ActivitySavedState>,
        persistent_state: Option<&native_application_abi::ActivityPersistentState>) -> Result<(), CallbackFailure> {
        let failure = unsafe { native_activity_sdk_on_post_create_persistent(&self.0,
            state.map_or(std::ptr::null(), |state| state.as_reference()),
            persistent_state.map_or(std::ptr::null(), |state| state.as_reference())) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Actual inherited title callback, preserving nullable UTF16 without lossy conversion.
    pub fn on_title_changed(&self, title: Option<&[u16]>, color: i32)
        -> Result<(), CallbackFailure> {
        unsafe {
            let failure = native_activity_sdk_on_title_changed(&self.0,
                title.map_or(std::ptr::null(), |title| title.as_ptr()), title.map_or(0, |title| title.len()), color);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }

    /// The inherited Activity.attachBaseContext override, including a legal null base.
    pub fn attach_base_context(&self, context: Option<&native_application_abi::ContextArgument>)
        -> Result<(), CallbackFailure> {
        let failure = unsafe { native_activity_sdk_attach_base_context(&self.0,
            context.map_or(std::ptr::null(), |context| context.as_reference())) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Actual inherited Factory2 dispatch to the selected component's legacy override.
    /// The returned lease preserves the original View and its provider's code lifetime.
    /// # Safety
    /// Arguments name the live original objects on this component's synchronous owner.
    /// Non-null attributes pair the same Parser object lease and Cursor handle.
    /// A captured AttributeSet clones that lease, not the cursor or its position.
    pub unsafe fn on_create_view(&self, parent: Option<&native_view_client::View<'_>>, name: Option<&[u16]>,
        context: Option<&native_view_client::ConstructorContext>, attributes: Option<&XmlParserSdkView>)
        -> Result<Option<Reference>, CallbackFailure> {
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        let failure = native_activity_sdk_on_create_view(&self.0,
            parent.map_or(std::ptr::null(), |parent| parent),
            name.map_or(std::ptr::null(), |name| name.as_ptr()), name.map_or(0, |name| name.len()),
            context.map_or(std::ptr::null(), |context| context),
            attributes.map_or(std::ptr::null(), |attributes| attributes),
            &mut present, output.as_mut_ptr());
        if !failure.is_null() { return Err(CallbackFailure::from_owned_handle(failure)); }
        Ok(if present { Some(output.assume_init()) } else { None })
    }

    /// Actual inherited Activity.onCreateView(String, Context, AttributeSet), distinct
    /// from its Factory2 overload. The original superclass returns null, not a new View.
    pub fn on_create_view_legacy(&self, name: Option<&[u16]>,
        context: Option<&native_application_abi::ContextArgument>,
        attributes: Option<&XmlParserSdkView>) -> Result<Option<Reference>, CallbackFailure> {
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        unsafe {
            let failure = native_activity_sdk_on_create_view_legacy(&self.0,
                name.map_or(std::ptr::null(), |name| name.as_ptr()), name.map_or(0, |name| name.len()),
                context.map_or(std::ptr::null(), |context| context.as_reference()),
                attributes.map_or(std::ptr::null(), |attributes| attributes),
                &mut present, output.as_mut_ptr());
            if !failure.is_null() { return Err(CallbackFailure::from_owned_handle(failure)); }
            Ok(if present { Some(output.assume_init()) } else { None })
        }
    }
    /// The selected APP's inherited Activity Window.Callback. The original Framework
    /// receiver tests mParent/mDecor; no APP facade claims a detached or default Decor.
    pub fn on_window_attributes_changed(&self, attributes: Option<&native_window_layout_params_sdk::LayoutParams>)
        -> Result<(), CallbackFailure> {
        let failure = unsafe {
            native_activity_sdk_on_window_attributes_changed(&self.0,
                attributes.map_or(std::ptr::null(), |attributes| attributes.as_reference()))
        };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// The original Activity() call, used exactly once by the APP-derived constructor.
    pub fn new() -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let mut source = MaybeUninit::uninit();
        let failure = unsafe { native_activity_sdk_new(output.as_mut_ptr(), source.as_mut_ptr()) };
        if failure.is_null() {
            let output = unsafe { output.assume_init() };
            // The Activity constructor issued the original paired Context and base leases.
            let (projection, object, class_metadata) = output.into_owner_parts();
            Ok(Self(object.into_reference(), Some((projection, class_metadata)), Some(unsafe { source.assume_init() })))
        }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Original constructor's owned base lease for the Activity-specific factory result.
    /// This does not retain the separately created derived component/image or rebuild it.
    pub fn base_reference(&self) -> Reference { self.0.clone() }

    /// Same original Activity Context receiver; not an Application substitute.
    pub fn launcher_apps(&self) -> Result<Option<native_context_sdk::LauncherApps>, CallbackFailure> {
        self.manager_result(native_activity_sdk_get_launcher_apps)
    }

    /// Same constructor's inward source issuer, never a strong self-root or a
    /// current Activity lookup. A borrowed superclass does not manufacture it.
    pub fn inward_source(&self)->Option<ActivitySource>{self.2.clone()}
    /// Gets the original display using the attached context’s visual check.
    pub fn display(&self)->Result<Option<native_display_client::Display>,CallbackFailure> {
        extern "C"{fn native_activity_sdk_get_display(activity:*const Reference,present:*mut bool,
            output:*mut native_display_client::Display)->*mut c_void;}
        unsafe {
            let mut present=false;let mut output=std::mem::MaybeUninit::uninit();
            let failure=native_activity_sdk_get_display(&self.0,&mut present,output.as_mut_ptr());
            if !failure.is_null(){return Err(CallbackFailure::from_owned_handle(failure));}
            Ok(if present{Some(output.assume_init())}else{None})
        }
    }

    /// Original initialized Activity field, including later mode dispatches.
    /// The SDK lease retains the original Activity through this read.
    pub fn is_in_multi_window_mode(&self)->Result<bool,CallbackFailure>{
        extern "C" { fn native_activity_sdk_is_in_multi_window_mode(
            activity:*const Reference,output:*mut bool)->*mut c_void; }
        let mut output=false;
        let failure = unsafe { native_activity_sdk_is_in_multi_window_mode(&self.0,&mut output) };
        if failure.is_null(){Ok(output)}else{Err(unsafe { CallbackFailure::from_owned_handle(failure) })}
    }

    /// Same Activity Context argument for an actual derived View constructor call.
    /// Only the original allocating constructor issues this facet. Borrowing a
    /// lifecycle receiver does not manufacture a second Context/Activity projection.
    pub fn constructor_context(&self)
        -> Result<native_view_client::ConstructorContext, CallbackFailure> {
        let (projection,class_metadata) = self.1.clone().ok_or_else(|| CallbackFailure::new(
            MissingActivityConstructorContext))?;
        // This metadata was issued with the same Activity base retained by self.
        Ok(unsafe { native_view_client::ConstructorContext::from_owner_parts(
            projection, SharedReference::from_owned(self.0.clone()), class_metadata,
        ) })
    }

    /// Retains the original Activity's deferred ContentResolver lookup for a worker.
    pub fn content_resolver_lookup(&self) -> Result<native_view_client::ContentResolverLookup, CallbackFailure> {
        Ok(self.constructor_context()?.into_content_resolver_lookup())
    }

    /// The inherited getter, selected by the APP's actual virtual getResources table body.
    pub fn resources(&self) -> Result<Option<Resources>, CallbackFailure> {
        inherited_resources(&self.0)
    }

    /// The actual ContextWrapper delegate; provider/cache state remains in its Context owner.
    pub fn content_resolver(&self)
        -> Result<native_content_resolver_sdk::ContentResolverClient, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let failure = unsafe { native_activity_sdk_get_content_resolver(&self.0, output.as_mut_ptr()) };
        if failure.is_null() {
            Ok(unsafe { native_content_resolver_sdk::ContentResolverClient::from_owned(output.assume_init()) })
        } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Same original inherited Context.getSystemService(UserManager.class) result.
    pub fn user_manager(&self) -> Result<Option<native_context_sdk::UserManager>, CallbackFailure> {
        self.manager_result(native_activity_sdk_get_user_manager)
    }

    /// Same cached PowerManager; no APP service lookup or local display state is introduced.
    pub fn power_manager(&self) -> Result<Option<native_context_sdk::PowerManager>, CallbackFailure> {
        self.manager_result(native_activity_sdk_get_power_manager)
    }

    /// Original ApplicationPackageManager from this attached Activity Context.
    pub fn package_manager(&self) -> Result<Option<native_context_sdk::PackageManager>, CallbackFailure> {
        self.manager_result(native_activity_sdk_get_package_manager)
    }

    fn manager_result<T>(&self, call: unsafe extern "C" fn(*const Reference,
        *mut T, *mut bool) -> *mut c_void) -> Result<Option<T>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let mut present = false;
        let failure = unsafe { call(&self.0, output.as_mut_ptr(), &mut present) };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        Ok(if present { Some(unsafe { output.assume_init() }) } else { None })
    }

    /// Original Activity.getIntent; the same Intent object on every call.
    pub fn intent(&self) -> Result<Option<native_intent_sdk::Intent>, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::<Reference>::uninit();
        let mut present = false;
        let failure = unsafe { native_activity_sdk_get_intent(&self.0, output.as_mut_ptr(), &mut present) };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        Ok(present.then(|| unsafe { native_intent_sdk::Intent::from_owned_reference(output.assume_init()) }))
    }
    /// The actual inherited getPackageName, read at its original call point.
    pub fn package_name(&self) -> Result<String, CallbackFailure> {
        // API: M:android.content.Context#getPackageName()
        unsafe extern "C" fn receive(output: *mut c_void, bytes: *const u8, length: usize) {
            let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(bytes, length) };
            *output.cast::<Option<String>>() = Some(std::str::from_utf8_unchecked(bytes).to_owned());
        }
        let mut result = None;
        let failure = unsafe { native_activity_sdk_get_package_name(&self.0, receive,
            (&mut result as *mut Option<String>).cast()) };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        Ok(result.expect("same original package-name getter completed synchronously"))
    }

    /// Original Activity.setTheme, including the same PhoneWindow's suffix.
    /// Framework retains the original component through its window callbacks.
    pub fn set_theme(&self, resource: u32) -> Result<(), CallbackFailure> {
        let failure = unsafe { native_activity_sdk_set_theme(&self.0, resource) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Gets the Theme through the Activity’s original virtual method.
    pub fn theme(&self) -> Result<Option<Theme>, CallbackFailure> {
        unsafe {
            let mut view = MaybeUninit::uninit();
            let mut present = false;
            let failure = native_activity_sdk_get_theme(&self.0, view.as_mut_ptr(), &mut present);
            if !failure.is_null() { return Err(CallbackFailure::from_owned_handle(failure)); }
            if !present { return Ok(None); }
            Ok(Some(view.assume_init()))
        }
    }

    /// Actual super.onApplyThemeResource with the same Theme object and its task submission.
    pub fn on_apply_theme_resource(&self, theme: &Theme, resource: u32, first: bool)
        -> Result<(), CallbackFailure> {
        unsafe {
            let failure = native_activity_sdk_on_apply_theme_resource(&self.0, theme, resource, first);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }

    /// Original final setDefaultKeyMode, including its same Builder/Selection field.
    pub fn set_default_key_mode(&self,mode:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_activity_sdk_set_default_key_mode(activity:*const Reference,mode:i32)->*mut c_void;}
        unsafe {
            let failure=native_activity_sdk_set_default_key_mode(&self.0,mode);
            if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
        }
    }

    /// Actual super.onStart: it does not infer super-call completion from APP transport.
    pub fn on_start(&self) -> Result<(), CallbackFailure> {
        unsafe {
            let failure = native_activity_sdk_on_start(&self.0);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }

    /// Actual original super.onRestart; the derived callback must invoke this itself.
    pub fn on_restart(&self) -> Result<(), CallbackFailure> {
        unsafe {
            let failure = native_activity_sdk_on_restart(&self.0);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }

    /// Same original super.onSaveInstanceState, preserving nullable state and owned failure.
    pub fn on_save_instance_state(&self, state: Option<&native_application_abi::ActivitySavedState>) -> Result<(), CallbackFailure> {
        let failure = unsafe { native_activity_sdk_on_save_instance_state(&self.0,
            state.map_or(std::ptr::null(), |state| state.as_reference())) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original persistent overload; its superclass calls the actual one-argument override.
    pub fn on_save_instance_state_persistent(&self, state: Option<&native_application_abi::ActivitySavedState>, persistent: Option<&native_application_abi::ActivityPersistentState>)
        -> Result<(), CallbackFailure> {
        let failure = unsafe { native_activity_sdk_on_save_instance_state_persistent(&self.0,
            state.map_or(std::ptr::null(), |state| state.as_reference()),
            persistent.map_or(std::ptr::null(), |state| state.as_reference())) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Original superclass hierarchy restoration; no mCalled write is inferred.
    pub fn on_restore_instance_state(&self, state: Option<&native_application_abi::ActivitySavedState>) -> Result<(), CallbackFailure> {
        let failure = unsafe { native_activity_sdk_on_restore_instance_state(&self.0,
            state.map_or(std::ptr::null(), |state| state.as_reference())) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Original public superclass configuration callback on this same Activity.
    pub fn on_configuration_changed(&self, configuration: &native_configuration_client::Configuration) -> Result<(), CallbackFailure> {
        let failure = unsafe { native_activity_sdk_on_configuration_changed(&self.0, configuration.as_reference()) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original persistent superclass overload, distinct even for a null persistent state.
    pub fn on_restore_instance_state_persistent(&self, state: Option<&native_application_abi::ActivitySavedState>, persistent: Option<&native_application_abi::ActivityPersistentState>)
        -> Result<(), CallbackFailure> {
        let failure = unsafe { native_activity_sdk_on_restore_instance_state_persistent(&self.0,
            state.map_or(std::ptr::null(), |state| state.as_reference()),
            persistent.map_or(std::ptr::null(), |state| state.as_reference())) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Actual super.onResume, including Framework transition and lifecycle dispatch.
    pub fn on_resume(&self) -> Result<(), CallbackFailure> {
        unsafe {
            let failure = native_activity_sdk_on_resume(&self.0);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }

    /// Actual super.onPause; no caller marks mCalled on a successful table return.
    pub fn on_pause(&self) -> Result<(), CallbackFailure> {
        unsafe {
            let failure = native_activity_sdk_on_pause(&self.0);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }

    /// Actual super.onStop, preserving the original mCalled/Autofill/voice failure prefix.
    pub fn on_stop(&self) -> Result<(), CallbackFailure> {
        unsafe {
            let failure = native_activity_sdk_on_stop(&self.0);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }

    /// Actual superclass onDestroy; final release is not an equivalent lifecycle call.
    pub fn on_destroy(&self) -> Result<(), CallbackFailure> {
        unsafe {
            let failure = native_activity_sdk_on_destroy(&self.0);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }

    /// Original default inherited onPostResume, not a table-transport success substitute.
    pub fn on_trim_memory(&self, level:i32)->Result<(),CallbackFailure>{
        unsafe {
            let failure=native_activity_sdk_on_trim_memory(&self.0,level);
            if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
        }
    }
    /// Actual superclass onPostResume on the same live Activity.
    pub fn on_post_resume(&self) -> Result<(), CallbackFailure> {
        unsafe {
            let failure = native_activity_sdk_on_post_resume(&self.0);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }

    /// The original empty Activity superclass onEnterAnimationComplete body.
    pub fn on_enter_animation_complete(&self) -> Result<(), CallbackFailure> {
        unsafe {
            let failure = native_activity_sdk_on_enter_animation_complete(&self.0);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }

    /// Original public Activity.onAttachedToWindow superclass.
    pub fn on_attached_to_window(&self) -> Result<(), CallbackFailure> {
        unsafe {
            let failure = native_activity_sdk_on_attached_to_window(&self.0);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }

    /// Original public Activity.onDetachedFromWindow superclass.
    pub fn on_detached_from_window(&self) -> Result<(), CallbackFailure> {
        unsafe {
            let failure = native_activity_sdk_on_detached_from_window(&self.0);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }
    /// Original public Activity.onWindowFocusChanged superclass.
    pub fn on_window_focus_changed(&self, has_focus: bool) -> Result<(), CallbackFailure> {
        unsafe {
            let failure = native_activity_sdk_on_window_focus_changed(&self.0, has_focus);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }
}

extern "C" {
    fn native_activity_sdk_dispatch_key_event(activity: *const Reference, event: *const c_void,
        output: *mut bool) -> *mut c_void;
    fn native_activity_sdk_dispatch_key_shortcut_event(activity: *const Reference, event: *const c_void,
        output: *mut bool) -> *mut c_void;
    fn native_activity_sdk_on_key_shortcut(activity: *const Reference, code: i32, event: *const c_void,
        output: *mut bool) -> *mut c_void;
    fn native_activity_sdk_on_key_down(activity: *const Reference, event: *const c_void,
        output: *mut bool) -> *mut c_void;
    fn native_activity_sdk_on_key_up(activity: *const Reference, event: *const c_void,
        output: *mut bool) -> *mut c_void;
}

#[derive(Debug)]
struct MissingActivityConstructorContext;
impl std::fmt::Display for MissingActivityConstructorContext {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("borrowed Activity receiver has no allocating constructor Context facet")
    }
}
impl std::error::Error for MissingActivityConstructorContext {}

impl Activity {
    /// Inherited Activity.dispatchTouchEvent on the current Activity owner.
    pub fn dispatch_touch_event(&self, event: BorrowedMotionEvent<'_>) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_activity_sdk_dispatch_touch_event(value: *const Reference,
                event: *const c_void, output: *mut bool) -> *mut c_void;
        }
        let mut handled = false;
        let failure = unsafe { native_activity_sdk_dispatch_touch_event(&self.0, event.as_raw(), &mut handled) };
        if failure.is_null() { Ok(handled) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Inherited Activity.onTouchEvent on the current Activity owner.
    pub fn on_touch_event(&self, event: BorrowedMotionEvent<'_>) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_activity_sdk_on_touch_event(value: *const Reference,
                event: *const c_void, output: *mut bool) -> *mut c_void;
        }
        let mut handled = false;
        let failure = unsafe { native_activity_sdk_on_touch_event(&self.0, event.as_raw(), &mut handled) };
        if failure.is_null() { Ok(handled) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Runs the inherited Activity user-interaction callback.
    pub fn on_user_interaction(&self) -> Result<(), CallbackFailure> {
        extern "C" { fn native_activity_sdk_on_user_interaction(activity: *const Reference) -> *mut c_void; }
        unsafe {
            let failure = native_activity_sdk_on_user_interaction(&self.0);
            if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }
}
