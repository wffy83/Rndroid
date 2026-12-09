// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The actual Activity Context consumed by its own Window and PhoneLayoutInflater.
//! No Context/Theme/resource state is copied here. The inward self-edges are weak; every
//! original synchronous APP callback and outward reference retains the factory component.
#[cfg(native_framework_libcore)]
use crate::native_graphics_drawable::DrawableInstanceHandle;
#[cfg(not(native_framework_libcore))]
use native_drawable_factory_client::DrawableInstanceHandle;
#[cfg(native_framework_libcore)]
use crate::native_package_manager_reference;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity::{ActivityBase, ActivityBaseReference, ActivityCallbackBinding, ActivityCallbackReference};
use native_handler_runtime::CallbackFailure;
use crate::native_layout_inflater::LayoutInflater;
use native_system_resources_client::{Resources, ThemedTypedArray};
use std::sync::{Arc, Weak};

pub(super) struct ActivityWindowContext {
    activity: Weak<ActivityBase>,
    callback: ActivityCallbackBinding,
    // Arc trait coercion is not trait-object upcasting (Rust 1.68). The same allocating
    // facet supplies its actual Arc, never a second wrapper or another Context identity.
    self_reference: Weak<ActivityWindowContext>,
}

impl ActivityWindowContext {
    /// Used by actual Activity.attach after assigning its ActivityInfo. The callback is the
    /// once-created capability of this factory's same Activity; no H/APP getter is involved.
    pub(super) fn new(activity: &ActivityBaseReference, callback: &ActivityCallbackReference)
        -> Arc<Self> {
        Arc::new_cyclic(|this| Self { activity: Arc::downgrade(&activity.0),
            callback: callback.inward_binding(), self_reference: this.clone() })
    }

    fn activity(&self) -> Result<ActivityBaseReference, CallbackFailure> {
        self.activity.upgrade().map(ActivityBaseReference)
            .ok_or_else(|| CallbackFailure::new(ReleasedActivityContext))
    }
}


impl crate::native_view_configuration::ConfigurationContext for ActivityWindowContext {
    unsafe fn assert_configuration_context(&self, method: &str) -> Result<(), CallbackFailure> {
        crate::native_strictmode_runtime::NativeStrictMode::assert_configuration_context(method,
            || self.activity()?.0.context.is_configuration_context(), || {
                let callback = self.callback.retain()?;
                Ok(callback.object_to_string()?.unwrap_or_else(|| "null".to_utf16_vec()))
            })
    }
    unsafe fn configuration_resources(&self) -> Result<Resources, CallbackFailure> {
        self.callback.context_resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn configuration_display_id(&self) -> Result<i32, CallbackFailure> {
        self.activity()?.0.context.display_id()
    }
}

impl crate::native_context_theme_wrapper::ActivityOuterContext for ActivityWindowContext {
    fn sensor_outer_source(&self)->Result<crate::native_sensor_manager_reference::OuterContextSource,CallbackFailure>{
        let source=self.activity()?.inward_source_metadata();
        Ok(crate::native_sensor_manager_reference::OuterContextSource::activity(
            source.allocation_identity,source.object,source.root,source.field_source))
    }
    fn display_id(&self) -> Result<i32, CallbackFailure> {
        self.activity()?.0.context.display_id()
    }
    fn display(&self) -> Result<Option<native_display_client::Display>, CallbackFailure> {
        // The upgraded Frame Activity owns this inherited base Context.
        self.activity().and_then(|activity| activity.0.context.display())
    }
    fn main_looper_queue(&self) -> Result<Option<native_handler_runtime::MessageQueue>, CallbackFailure> {
        self.activity()?.0.context.main_looper_queue()
    }
    fn main_thread_handler(&self) -> Result<Option<native_handler_runtime::Handler>, CallbackFailure> {
        self.activity()?.0.context.main_thread_handler()
    }
    fn retained_context(&self) -> Result<native_application_abi::Reference, CallbackFailure> {
        Ok(self.callback.retain()?.as_reference())
    }
    fn resources(&self) -> Result<Option<Resources>, CallbackFailure> {
        self.callback.context_resources_on_calling_thread()
    }
    fn content_capture_options(&self)
        -> Result<Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>, CallbackFailure> {
        self.activity()?.0.context.content_capture_options()
    }
    fn content_capture_component(&self) -> Result<crate::native_intent::ComponentName, CallbackFailure> {
        self.activity()?.component()
    }
}

impl crate::native_view::ViewContext for ActivityWindowContext {
    fn dialog_window_context(&self) -> Result<Option<Arc<dyn crate::native_window::WindowContext>>, CallbackFailure> {
        let context = self.self_reference.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedActivityContext))?;
        Ok(Some(context))
    }
    unsafe fn start_activity(&self, intent: &native_application_abi::Reference)
        -> Result<(), crate::native_activity::StartActivityError> {
        let activity = self.activity()?;
        super::activity_launch::start_attached_activity(&activity, self, intent, None)
    }

    fn capture_context_owner(&self) -> Result<Option<crate::native_view::ContextOwnerPayloadPin>,
        native_application_abi::fields::PayloadCaptureStatus> { Ok(None) }

    fn context_support(&self) -> Result<Option<crate::native_view::ContextSupport>, CallbackFailure> {
        self.callback.context_support()
    }
    fn capture_context_payload(&self) -> Result<crate::native_view::ContextPayloadPin,
        native_application_abi::fields::PayloadCaptureStatus> {
        self.callback.try_payload_pin().map(|pin| pin.context_payload_pin())
            .ok_or(native_application_abi::fields::PayloadCaptureStatus::RequiredContextRetired)
    }
    fn context_payload_pin(&self) -> Result<Option<crate::native_view::ContextPayloadPin>, CallbackFailure> {
        self.callback.payload_pin().map(|payload| Some(payload.context_payload_pin()))
    }
    fn sensor_manager(&self,create:&crate::native_sensor_manager_reference::SensorManagerFactory)
        ->Result<Option<crate::native_sensor_manager_reference::SensorManagerReference>,CallbackFailure>{self.activity()?.0.context.sensor_manager(create)}
    fn user_id(&self)->Result<i32,CallbackFailure>{self.activity()?.0.context.user_id()}
    fn window_manager_reference(&self) -> Result<Option<native_application_abi::Reference>, CallbackFailure> {
        let _component = self.callback.retain()?;
        let activity = self.activity()?;
        // The Activity image's base-context slot uses this resident superclass getter.
        if activity.super_get_base_context()?.is_none() {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"System services not available to Activities before onCreate()".to_utf16_vec())));
        }
        unsafe { activity.super_get_window_manager() }
    }
    fn display(&self)->Result<Option<native_display_client::Display>,CallbackFailure>{crate::native_context_theme_wrapper::ActivityOuterContext::display(self)}
    fn display_no_verify(&self)->Result<Option<native_display_client::Display>,CallbackFailure>{self.activity()?.0.context.display_no_verify()}
    fn search_manager(&self)->Result<Option<::native_search_manager_client::SearchManager>,CallbackFailure>{
        self.activity()?.0.context.search_manager()
    }
    fn app_widget_manager(&self)->Result<Option<::native_context_sdk_abi::AppWidgetManagerHandle>,CallbackFailure>{
        self.activity()?.0.context.app_widget_manager()
    }
    fn autofill_manager(&self)
        -> Result<Option<crate::native_autofill_manager_reference::AutofillManagerReference>, CallbackFailure> {
        self.activity()?.0.context.autofill_manager()
    }
    fn text_classification_settings(&self)
        -> Result<Arc<crate::native_text_classification_constants::TextClassificationConstants>, CallbackFailure> {
        self.activity()?.0.context.text_classification_settings()
    }
    unsafe fn bind_service(&self, intent: Option<&native_application_abi::Reference>,
        connection: Option<&native_context_sdk::ServiceConnection>, flags: i32)
        -> Result<bool, CallbackFailure> {
        self.activity()?.0.context.bind_service(intent, connection, flags)
    }
    unsafe fn unbind_service(&self, connection: Option<&native_context_sdk::ServiceConnection>)
        -> Result<(), CallbackFailure> {
        self.activity()?.0.context.unbind_service(connection)
    }
    fn accessibility_manager(&self)->Result<Option<native_accessibility_manager_client::AccessibilityManager>,CallbackFailure>{
        self.activity()?.0.context.accessibility_manager()
    }
    fn audio_manager(&self) -> Result<Option<Arc<dyn crate::native_audio_manager_client::AudioManagerForView>>, CallbackFailure> {
        self.activity()?.0.context.audio_manager()
    }
    fn register_receiver(&self, receiver: &native_context_sdk::NativeBroadcastReceiverObject,
        registration: native_context_sdk::ReceiverRegistrationSpec,
        handler: Option<&native_handler_runtime::Handler>)
        -> Result<Option<native_context_sdk::Intent>, CallbackFailure> {
        self.activity()?.0.context.register_receiver(receiver, registration, handler)
    }
    fn unregister_receiver(&self, receiver: &native_context_sdk::NativeBroadcastReceiverObject)
        -> Result<(), CallbackFailure> {
        self.activity()?.0.context.unregister_receiver(receiver)
    }
    fn context_class(&self)->Result<crate::native_view::context_class_metadata::ContextClass,CallbackFailure>{
        let activity=self.activity()?;let source=activity.inward_source_metadata();
        Ok(crate::native_view::context_class_metadata::ContextClass{
            name:self.callback.actual_class_metadata_name()?,is_wrapper:true,
            component:Some(crate::native_view::context_class_metadata::Component{
                allocation_identity:source.allocation_identity,
                object:source.object.into_reference(),root:source.root,field_source:source.field_source.into_reference(),
            }),
        })
    }
    unsafe fn wrapper_base_context(&self)->Result<Option<(Arc<dyn crate::native_view::ViewContext>,native_application_abi::SharedReference)>,CallbackFailure>{
        let callback=self.callback.retain()?;
        let reference=callback.get_base_context()?;
        match reference{
            Some(reference)=>{
                let base=self.activity()?.0.context.typed_base_for_reference(reference.as_reference())?;
                let context = base.clone().view_context()?;
                Ok(Some((context, base.context_reference())))
            },None=>Ok(None),
        }
    }
    fn application_context_sdk(&self)->Result<Option<native_application_abi::ApplicationContextResult>,CallbackFailure>{
        self.activity()?.0.context.application_context_sdk()
    }
    unsafe fn layout_inflater_reference(&self)
        -> Result<native_application_abi::Reference, CallbackFailure> {
        crate::native_window::WindowContext::layout_inflater(self)?.reference().map(|value| value.as_reference())
    }
    unsafe fn wallpaper_manager(&self)
        ->Result<Option<native_wallpaper_manager_client::ContextWallpaperManager>,CallbackFailure>{
        self.activity()?.0.context.wallpaper_manager()
    }
    unsafe fn declared_view_constructors(&self)
        -> Result<Option<Arc<dyn crate::native_view::DeclaredViewConstructors>>, CallbackFailure> {
        Ok(Some(self.callback.retain()?.declared_view_constructors()))
    }
    fn content_resolver(&self) -> Result<native_application_abi::ContentResolver, CallbackFailure> {
        self.activity()?.0.context.content_resolver()
    }
    fn op_package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.activity()?.0.context.op_package_name()
    }
    fn next_autofill_id(&self) -> Result<i32, CallbackFailure> {
        Ok(self.activity()?.autofill_controller().next_autofill_id())
    }
    fn back_activity_info(&self) -> Result<Option<Option<(bool, bool)>>, CallbackFailure> {
        let activity = self.activity()?;
        let info = activity.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .activity_info.clone();
        Ok(Some(info.map(|info| (info.activity_private_flags & 0x0c != 0,
            info.activity_private_flags & 0x04 != 0))))
    }
    fn application_predictive_back_enabled(&self) -> Result<bool, CallbackFailure> {
        self.activity()?.0.context.application_on_back_invoked_callback_enabled()
    }
    fn content_capture_options(&self)
        -> Result<Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>, CallbackFailure> {
        self.activity()?.0.context.content_capture_options()
    }
    fn update_display(&self, display_id: i32) -> Result<(), CallbackFailure> {
        self.activity()?.0.context.update_display(display_id)
    }
    fn main_thread_handler(&self) -> Result<Option<native_handler_runtime::Handler>, CallbackFailure> {
        self.activity()?.0.context.main_thread_handler()
    }
    fn package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        Ok(Some(self.activity()?.0.context.package_name()?.to_utf16_vec()))
    }
    fn package_manager(&self)
        -> Result<Option<native_package_manager_reference::PackageManagerReference>, CallbackFailure> {
        self.activity()?.0.context.package_manager_typed_reference()
    }
    fn application_package_manager(&self)
        -> Result<Option<crate::native_context_impl::NativeContextPackageManager>, CallbackFailure> {
        self.activity()?.0.context.application_package_manager()
    }
    fn base_package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.activity()?.0.context.base_package_name()
    }
    fn input_method_manager(&self)
        -> Result<Option<crate::native_input_method_manager_reference::InputMethodManagerReference>, CallbackFailure> {
        self.activity()?.0.context.input_method_manager()
    }
    /// Same original Context's IMM, without another service or state owner.
    fn input_method_manager_sdk(&self) -> Result<Option<native_input_method_manager_client::InputMethodManager>, CallbackFailure>{
        self.activity()?.0.context.input_method_manager_sdk()
    }

    fn accessibility_constructor_context(&self)
        -> Result<Arc<dyn native_accessibility_manager_client::ConstructorContext + Send + Sync>, CallbackFailure> {
        self.activity()?.0.context.accessibility_constructor_context()
    }
    fn is_configuration_context(&self) -> Result<bool, CallbackFailure> {
        self.activity()?.0.context.is_configuration_context()
    }
    fn default_theme_resource(&self, resource: u32) -> Result<u32, CallbackFailure> {
        self.activity()?.0.context.default_theme_resource(resource)
    }
    unsafe fn wrap_theme(self: Arc<Self>, resource: u32)
        -> Result<Arc<dyn crate::native_view::ViewContext>, CallbackFailure> {
        crate::native_context_theme_wrapper::InflationThemeContext::new(self, resource)
            .map(|context| context as Arc<dyn crate::native_view::ViewContext>)
    }
    unsafe fn assert_layout_inflater_context(&self) -> Result<(), CallbackFailure> {
        crate::native_strictmode_runtime::NativeStrictMode::assert_configuration_context("LayoutInflater",
            || self.activity()?.0.context.is_configuration_context(), || {
                let callback = self.callback.retain()?;
                Ok(callback.object_to_string()?.unwrap_or_else(|| "null".to_utf16_vec()))
            })
    }
    fn retained_context(&self) -> Result<native_application_abi::SharedReference, CallbackFailure> {
        Ok(self.callback.retain()?.shared_reference())
    }
    unsafe fn view_resources(&self) -> Result<Option<Resources>, CallbackFailure> {
        self.callback.context_resources()
    }
    unsafe fn view_theme(&self) -> Result<Option<native_system_resources_client::Theme>, CallbackFailure> {
        self.callback.context_theme()
    }
    fn application_target_sdk(&self) -> Result<i32, CallbackFailure> {
        self.activity()?.0.context.application_target_sdk()
    }
    fn application_flags(&self) -> Result<u32, CallbackFailure> {
        self.activity()?.0.context.application_flags()
    }
    fn is_restricted(&self) -> Result<bool, CallbackFailure> {
        self.activity()?.0.context.is_restricted()
    }
    fn can_load_unsafe_resources(&self) -> Result<bool, CallbackFailure> {
        self.activity()?.0.context.can_load_unsafe_resources()
    }
    fn autofill_compatibility_enabled(&self) -> Result<bool, CallbackFailure> {
        Ok(self.activity()?.0.context.autofill_options()?.as_ref()
            .map_or(false, |options| options.compat_mode_enabled))
    }
    unsafe fn accessibility_enabled(&self) -> Result<bool, CallbackFailure> {
        crate::native_view::context_accessibility_enabled(self,
            self.activity()?.0.context.accessibility_constructor_context()?)
    }
}

impl crate::native_window::WindowContext for ActivityWindowContext {
    fn package_name(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.activity()?.0.context.package_name()
            .map(|name| name.to_utf16_vec())
    }
    fn application_context(&self)
        -> Result<Option<crate::native_context_theme_wrapper::ApplicationContextReference>, CallbackFailure> {
        self.activity()?.0.context.application_context()
    }
    fn display_no_verify(&self)
        -> Result<Option<native_display_client::Display>, CallbackFailure> {
        self.activity()?.0.context.display_no_verify()
    }
    fn is_ui_context(&self) -> Result<bool, CallbackFailure> {
        self.activity()?.0.context.is_ui_context()
    }
    fn view_context(&self) -> Result<Arc<dyn crate::native_view::ViewContext>, CallbackFailure> {
        self.self_reference.upgrade().map(|context| context as Arc<dyn crate::native_view::ViewContext>)
            .ok_or_else(|| CallbackFailure::new(ReleasedActivityContext))
    }
    fn context_reference(&self) -> Result<native_application_abi::Reference, CallbackFailure> {
        // Even before r.activity publication, this is the actual derived object's lease,
        // not the base-only constructor Reference or an Application_base projection.
        Ok(self.callback.retain()?.as_reference())
    }

    unsafe fn resources(&self) -> Result<Option<Resources>, CallbackFailure> {
        self.callback.context_resources()
    }

    unsafe fn window_style(&self) -> Result<ThemedTypedArray, CallbackFailure> {
        // Context.obtainStyledAttributes is final, but its getTheme call is virtual.
        // An APP's actual getTheme override is not replaced by the Framework super body;
        // the returned same Theme lease stays live through the original obtain call.
        let theme = self.callback.context_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        theme.obtain_styled_attributes_null(&native_system_resources_client::styleables::WINDOW,
            0, 0).map_err(crate::native_activity::theme::theme_diagnostic)
    }

    unsafe fn layout_inflater(&self) -> Result<Arc<LayoutInflater>, CallbackFailure> {
        let callback = self.callback.retain()?;
        let context: Arc<dyn crate::native_view::ViewContext> = self.self_reference.upgrade()
            .ok_or_else(|| CallbackFailure::new(ReleasedActivityContext))?;
        callback.base_reference().0.context.layout_inflater(context)
    }

    fn global_setting(&self, name: &str, fallback: i32) -> Result<i32, CallbackFailure> {
        self.activity()?.0.context.global_setting(name, fallback)
    }

    fn has_picture_in_picture_feature(&self) -> Result<bool, CallbackFailure> {
        self.activity()?.0.context.has_system_feature("android.software.picture_in_picture")
    }

    unsafe fn context_color(&self, id: u32) -> Result<i32, CallbackFailure> {
        // Context.getColor evaluates receiver then its virtual Theme argument;
        // only the resulting Resources call dereferences a legal null receiver.
        let resources = self.callback.context_resources()?;
        let theme = self.callback.context_theme()?;
        resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .color_with_theme(id, theme.as_ref()).map(|color| color as i32).map_err(resource_failure)
    }

    unsafe fn context_drawable(&self, id: u32)
        -> Result<Option<DrawableInstanceHandle>, CallbackFailure> {
        let resources = self.callback.context_resources()?;
        let theme = self.callback.context_theme()?;
        let resources = resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::native_system_resources::reference_drawable_for_density(resources.borrowed_handle(),
            id, 0, theme.as_ref().map_or(std::ptr::null(), |theme| theme.borrowed_handle()))
            .map_err(resource_failure)
    }

    fn has_watch_feature(&self) -> Result<bool, CallbackFailure> {
        self.activity()?.0.context.has_system_feature("android.hardware.type.watch")
    }
}

fn resource_failure(mut error: native_system_resources_client::ResourceReadError) -> CallbackFailure {
    match error.original.take() {
        Some(original) => native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
        None => CallbackFailure::new(error),
    }
}

#[derive(Debug)]
struct ReleasedActivityContext;
impl std::fmt::Display for ReleasedActivityContext {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Native Activity Context lost its constructor-owned base")
    }
}
impl std::error::Error for ReleasedActivityContext {}
