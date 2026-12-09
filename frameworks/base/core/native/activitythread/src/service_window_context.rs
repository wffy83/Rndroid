// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The actual Service Context used by its own WindowProviderService/WindowManager.
//! Inherited ContextWrapper calls read the same mBase at their original call point.
//! Outward references retain the complete Service/component/image, not that base alone.
#[cfg(native_framework_libcore)]
use crate::native_graphics_drawable::DrawableInstanceHandle;
#[cfg(not(native_framework_libcore))]
use native_drawable_factory_client::DrawableInstanceHandle;
#[cfg(native_framework_libcore)]
use crate::native_package_manager_reference;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{lock_unpoisoned, NativeApplicationContext, ServiceRecord};
use crate::native_context_theme_wrapper::BaseContext;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{Resources, Theme};
use std::sync::Arc;

fn invariant(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}


/// Inward Window facet of the same Service allocation. Dialog's theme wrapper may
/// retain this interface, but it must not permanently root Service -> Dialog -> Service.
/// Escaping/active Window uses retain the actual ServiceRecord through context_reference.
pub(super) struct ServiceWindowContext {
    service: std::sync::Weak<ServiceRecord>,
    same: std::sync::Weak<Self>,
}
impl ServiceWindowContext {
    fn service(&self) -> Result<Arc<ServiceRecord>, CallbackFailure> {
        self.service.upgrade().ok_or_else(|| invariant("Service Window facet lost its original whole object"))
    }
    fn same(&self) -> Result<Arc<Self>, CallbackFailure> {
        self.same.upgrade().ok_or_else(|| invariant("Service Window facet lost its same constructor allocation"))
    }
    // The resident facet contains only an inward Weak. Every synchronous
    // virtual call promotes the original complete Service before entering the
    // foreign image.
    fn wallpaper_call<T>(&self, call: impl FnOnce(&Arc<ServiceRecord>) -> Result<T, CallbackFailure>)
        -> Result<T, CallbackFailure> {
        let service = self.service()?;
        call(&service)
    }
}
impl crate::native_wallpaper_service::wrappers::WallpaperServiceCallbacks for ServiceWindowContext {
    fn active_reference(&self) -> Result<native_application_abi::SharedReference, CallbackFailure> {
        Ok(self.service()?.shared_reference())
    }
    fn wallpaper_manager(&self)
        -> Result<Option<crate::native_context_impl::NativeContextWallpaperManager>, CallbackFailure> {
        self.wallpaper_call(|service| unsafe { service.attached_base()?.wallpaper_manager() }
            .map_err(crate::native_context_impl::WallpaperConstructionError::into_callback_failure))
    }
    fn engine_looper(&self) -> Result<Option<native_handler_runtime::MessageQueue>, CallbackFailure> {
        self.wallpaper_call(|service| unsafe { service.wallpaper_image.as_ref()
            .ok_or_else(|| invariant("WallpaperService lost its constructor worker virtuals"))?
            .provide_engine_looper() })
    }
    fn main_queue(&self) -> Result<native_handler_runtime::MessageQueue, CallbackFailure> {
        self.wallpaper_call(|service| Ok(service.attached_base()?.main_thread_handler()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?.queue()))
    }
    fn display_manager(&self)
        -> Result<Option<crate::native_context_impl::NativeContextDisplayManager>, CallbackFailure> {
        self.wallpaper_call(|service| service.attached_base()?.display_manager()
            .map(Some).map_err(crate::native_display_manager_global::creation_failure))
    }
    fn has_system_feature(&self, name: &str) -> Result<bool, CallbackFailure> {
        self.wallpaper_call(|service| service.attached_base()?.package_manager()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .has_system_feature(Some(name), 0)
            .map_err(native_binder_failure_sdk::status_to_callback_failure))
    }
    fn create_engine(&self)
        -> Result<Option<Arc<dyn crate::native_wallpaper_service::wrappers::EngineObject>>, CallbackFailure> {
        self.wallpaper_call(|service| {
            let result = unsafe { service.wallpaper_image.as_ref()
                .ok_or_else(|| invariant("WallpaperService lost its constructor worker virtuals"))?
                .create_engine() }?;
            result.map(|result| {
                let (subclass, source) = result.into_subclass_and_source();
                crate::native_wallpaper_service::adopt_engine_subclass(subclass, source)
            }).transpose()
        })
    }
    fn wallpaper_info_text(&self, manager: &crate::native_context_impl::NativeContextWallpaperManager)
        -> Result<Vec<u16>, CallbackFailure> {
        self.wallpaper_call(|_| manager.wallpaper_info_text())
    }
    fn context(&self) -> Result<NativeApplicationContext, CallbackFailure> {
        self.wallpaper_call(|service| service.attached_base())
    }
    fn class_name(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.wallpaper_call(|service| Ok(service.wallpaper_class.as_ref()
            .ok_or_else(|| invariant("WallpaperService omitted its actual constructor class"))?.name.clone()))
    }
}
impl ServiceRecord {
    pub(super) fn window_context(self: &Arc<Self>) -> Arc<ServiceWindowContext> {
        self.window_context.get_or_init(|| Arc::new_cyclic(|same| ServiceWindowContext {
            service: Arc::downgrade(self), same: same.clone(),
        })).clone()
    }
}
impl crate::native_abstract_input_method_service::internal::ServiceContext for ServiceRecord {
    fn application_context(&self)
        -> Result<Option<crate::native_context_theme_wrapper::ApplicationContextReference>, CallbackFailure> {
        BaseContext::application_context(&self.attached_base()?)
    }
    fn target_sdk_version(&self) -> Result<i32, CallbackFailure> {
        BaseContext::application_info_target_sdk(&self.attached_base()?)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
}
impl crate::native_abstract_input_method_service::internal::ServiceContext for ServiceWindowContext {
    fn application_context(&self)
        -> Result<Option<crate::native_context_theme_wrapper::ApplicationContextReference>, CallbackFailure> {
        crate::native_abstract_input_method_service::internal::ServiceContext::application_context(
            self.service()?.as_ref())
    }
    fn target_sdk_version(&self) -> Result<i32, CallbackFailure> {
        crate::native_abstract_input_method_service::internal::ServiceContext::target_sdk_version(
            self.service()?.as_ref())
    }
}
impl crate::native_abstract_input_method_service::service::InputMethodServiceCallbacks for ServiceWindowContext {
    unsafe fn theme_context(&self, resource: u32)
        -> Result<crate::native_context_theme_wrapper_sdk::ContextThemeWrapper, CallbackFailure> {
        crate::native_context_theme_wrapper::new_sdk(self.same()?, resource)
    }
    fn input_method_session_factory_overridden(&self) -> Result<bool, CallbackFailure> {
        let service = self.service()?;
        // Same Service image's compile-time method table, queried at the original
        // pre-trace reflection point; no image storage borrow spans its callback.
        unsafe { service.input_method_image.as_ref().ok_or_else(|| invariant(
            "InputMethodService lost its actual subclass method-table capability"))?
            .input_method_session_factory_overridden() }
    }
    fn active_service(&self) -> Result<Arc<dyn crate::native_abstract_input_method_service::internal::ServiceContext>,
        CallbackFailure> { Ok(self.service()?) }
    fn active_reference(&self) -> Result<native_application_abi::SharedReference, CallbackFailure> {
        Ok(self.service()?.shared_reference())
    }
    fn resources(&self) -> Result<Option<Resources>, CallbackFailure> {
        // Same attached Service/Context and synchronous original main owner.
        unsafe { crate::native_view::ViewContext::view_resources(self.service()?.as_ref()) }
    }
    fn default_shared_preferences(&self)
        -> Result<native_shared_preferences_client::NativeSharedPreferences, CallbackFailure> {
        let service = self.service()?;
        let base = service.attached_base()?;
        crate::native_preference_manager::get_default_shared_preferences(&base)
    }
    fn user_unlocked(&self) -> Result<Option<bool>, CallbackFailure> {
        let base = self.service()?.attached_base()?;
        let failure = native_binder_failure_sdk::status_to_callback_failure;
        base.user_manager().map_err(failure)?.map(|manager|
            manager.is_user_unlocked(base.user_id() as i32).map_err(failure)).transpose()
    }
    fn shared_preferences(&self, name: &str, mode: u32)
        -> Result<native_shared_preferences_client::NativeSharedPreferences, CallbackFailure> {
        self.service()?.attached_base()?.get_shared_preferences_named_mode(name, mode)
    }
    fn audio_manager(&self) -> Result<Option<crate::native_audio_manager_client::AudioManagerReference>, CallbackFailure> {
        Ok(Some(self.service()?.attached_base()?.audio_manager_sdk_reference()))
    }
    fn vibrator(&self) -> Result<Option<native_vibrator_reference::VibratorReference>, CallbackFailure> {
        self.service()?.attached_base()?.vibrator().map(|manager| Some(manager.sdk_reference()))
            .map_err(crate::native_vibrator_client::into_callback_failure)
    }
    fn accessibility_manager(&self)
        -> Result<Option<native_accessibility_manager_client::AccessibilityManager>, CallbackFailure> {
        self.service()?.attached_base()?.accessibility_manager()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn ime_component(&self) -> Result<crate::native_intent::ComponentName, CallbackFailure> {
        let service = self.service()?;
        // Evaluation order is getPackageName, then actual getClass().getName.
        let package = BaseContext::package_name(&service.attached_base()?)?;
        let class = &service.input_method_class.as_ref().ok_or_else(||
            invariant("IME constructor omitted its actual class identity"))?.name;
        let class = String::from_utf16(class).map_err(|_| invariant(
            "actual IME class cannot cross the existing UTF-8 ComponentName boundary"))?;
        Ok(crate::native_intent::ComponentName::new(package, class))
    }
    fn package_name(&self) -> Result<Vec<u16>, CallbackFailure> {
        Ok(BaseContext::package_name(&self.service()?.attached_base()?)?.to_utf16_vec())
    }
    fn files_directory_path(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.service()?.attached_base()?.files_directory_path()
    }
    fn check_self_permission(&self, permission: &str) -> Result<i32, CallbackFailure> {
        self.service()?.attached_base()?.check_self_permission(permission)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn package_manager(&self) -> Result<Option<crate::native_context_impl::NativeContextPackageManager>, CallbackFailure> {
        self.service()?.attached_base()?.package_manager()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn application_flags(&self) -> Result<u32, CallbackFailure> {
        self.service()?.attached_base()?.application_flags()
    }
    fn application_source_directory(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.service()?.attached_base()?.application_source_directory()
    }
    fn content_resolver(&self) -> Result<crate::native_content_runtime::NativeContentResolver, CallbackFailure> {
        self.service()?.attached_base()?.content_resolver().map_err(crate::native_context_impl::resource_context_boundary)
    }
    fn main_handler(&self) -> Result<native_handler_runtime::Handler, CallbackFailure> {
        self.service()?.attached_base()?.main_thread_handler()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    unsafe fn register_receiver(&self, receiver: &native_application_abi::Reference,
        registration: native_context_sdk_abi::ReceiverRegistrationSpec,
        handler: Option<&native_handler_runtime::Handler>)
        -> Result<Option<native_context_sdk_abi::Intent>, CallbackFailure> {
        self.service()?.attached_base()?.register_receiver_sdk(receiver, registration, handler)
    }
    unsafe fn unregister_receiver(&self, receiver: &native_application_abi::Reference)
        -> Result<(), CallbackFailure> {
        self.service()?.attached_base()?.unregister_receiver_sdk(receiver)
    }
    fn set_theme(&self, resource: u32) -> Result<(), CallbackFailure> {
        self.service()?.attached_base()?.set_theme(resource)
    }
    fn input_method_manager(&self) -> Result<Option<crate::native_input_method_manager_reference::InputMethodManagerReference>, CallbackFailure> {
        crate::native_view::ViewContext::input_method_manager(self.service()?.as_ref())
    }
    unsafe fn layout_inflater(&self) -> Result<Arc<crate::native_layout_inflater::LayoutInflater>, CallbackFailure> {
        self.service()?.attached_base()?.layout_inflater_for_outer(self.same()?)
    }
    unsafe fn theme_attributes(&self) -> Result<native_system_resources_client::NullAttributeSetTypedArray, CallbackFailure> {
        crate::native_view::ViewContext::view_theme(self.service()?.as_ref())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .obtain_null_attribute_set_classified(&native_system_resources_client::styleables::INPUTMETHODSERVICE, 0, 0)
    }
    fn window_manager(&self) -> Result<Option<Arc<crate::native_window_manager_impl::WindowManagerImpl>>,
        CallbackFailure> {
        // Original WindowProviderService override; never the inherited base's
        // independent ContextImpl WindowManager cache.
        Ok(self.service()?.superclass()?.window_provider().window_manager())
    }
    fn window_context(&self) -> Result<Arc<dyn crate::native_window::WindowContext>, CallbackFailure> {
        Ok(self.same()?)
    }
    fn on_initialize_interface(&self) -> Result<(), CallbackFailure> {
        self.image_virtual(native_service_context_client::SERVICE_ON_INITIALIZE_INTERFACE,
            "InputMethodService.onInitializeInterface")
    }
    fn on_bind_input(&self) -> Result<(), CallbackFailure> {
        self.image_virtual(native_service_context_client::SERVICE_ON_BIND_INPUT, "InputMethodService.onBindInput")
    }
    fn on_unbind_input(&self) -> Result<(), CallbackFailure> {
        self.image_virtual(native_service_context_client::SERVICE_ON_UNBIND_INPUT, "InputMethodService.onUnbindInput")
    }
    fn on_finish_input(&self) -> Result<(), CallbackFailure> {
        self.image_virtual(native_service_context_client::SERVICE_ON_FINISH_INPUT, "InputMethodService.onFinishInput")
    }
    fn on_start_input(&self, info: Option<&Arc<crate::native_editor_info::EditorInfo>>, restarting: bool)
        -> Result<(), CallbackFailure> {
        self.start_input_virtual(crate::native_input_method_service_client::ON_START_INPUT,
            info, restarting, "InputMethodService.onStartInput")
    }
    fn on_start_input_view(&self, info: Option<&Arc<crate::native_editor_info::EditorInfo>>, restarting: bool)
        -> Result<(), CallbackFailure> {
        self.start_input_virtual(crate::native_input_method_service_client::ON_START_INPUT_VIEW,
            info, restarting, "InputMethodService.onStartInputView")
    }
    fn on_start_candidates_view(&self, info: Option<&Arc<crate::native_editor_info::EditorInfo>>, restarting: bool)
        -> Result<(), CallbackFailure> {
        self.start_input_virtual(crate::native_input_method_service_client::ON_START_CANDIDATES_VIEW,
            info, restarting, "InputMethodService.onStartCandidatesView")
    }
    fn on_finish_input_view(&self, finishing: bool) -> Result<(), CallbackFailure> {
        self.image_virtual_payload(native_service_context_client::SERVICE_ON_FINISH_INPUT_VIEW,
            &[u8::from(finishing)], "InputMethodService.onFinishInputView")
    }
    fn on_create_input_view(&self) -> Result<Option<crate::native_view::ViewReference>, CallbackFailure> {
        use crate::native_input_method_service_client::{CreateInputViewResult, ON_CREATE_INPUT_VIEW};
        let mut view = std::mem::MaybeUninit::uninit();
        let mut present = false;
        let arguments = CreateInputViewResult { view: view.as_mut_ptr(), present: &mut present };
        let payload = unsafe { std::slice::from_raw_parts(
            (&arguments as *const CreateInputViewResult).cast(), std::mem::size_of::<CreateInputViewResult>()) };
        let result = self.image_virtual_payload(ON_CREATE_INPUT_VIEW, payload,
            "InputMethodService.onCreateInputView");
        // Any reference already transferred by the image is released on the
        // same main owner even if the image reported a later callback failure.
        let view = present.then(|| unsafe { view.assume_init() });
        result?;
        view.map(|view| unsafe { crate::native_view::ViewReference::from_borrowed_reference(&view) }
            .ok_or_else(|| invariant("onCreateInputView returned a different reference type"))).transpose()
    }
    fn on_evaluate_fullscreen_mode(&self) -> Result<bool, CallbackFailure> {
        let mut fullscreen = u8::MAX;
        let output = &mut fullscreen as *mut u8;
        let payload = unsafe { std::slice::from_raw_parts(
            (&output as *const *mut u8).cast(), std::mem::size_of_val(&output)) };
        self.image_virtual_payload(crate::native_input_method_service_client::ON_EVALUATE_FULLSCREEN_MODE,
            payload, "InputMethodService.onEvaluateFullscreenMode")?;
        match fullscreen {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(invariant("onEvaluateFullscreenMode did not return a boolean")),
        }
    }
    fn update_fullscreen_mode(&self) -> Result<(), CallbackFailure> {
        self.image_virtual(crate::native_input_method_service_client::UPDATE_FULLSCREEN_MODE,
            "InputMethodService.updateFullscreenMode")
    }
    fn set_input_view(&self, view: &crate::native_view::ViewReference) -> Result<(), CallbackFailure> {
        let view = crate::native_view::object_owner::result(view.clone());
        let borrowed: *const crate::native_view::object_abi::Object = &view;
        let payload = unsafe { std::slice::from_raw_parts(
            (&borrowed as *const *const crate::native_view::object_abi::Object).cast(),
            std::mem::size_of_val(&borrowed)) };
        self.image_virtual_payload(crate::native_input_method_service_client::SET_INPUT_VIEW,
            payload, "InputMethodService.setInputView")
    }
    fn on_window_shown(&self) -> Result<(), CallbackFailure> {
        self.image_virtual_payload(crate::native_input_method_service_client::ON_WINDOW_VISIBILITY,
            &[1], "InputMethodService.onWindowShown")
    }
    fn on_window_hidden(&self) -> Result<(), CallbackFailure> {
        self.image_virtual_payload(crate::native_input_method_service_client::ON_WINDOW_VISIBILITY,
            &[0], "InputMethodService.onWindowHidden")
    }
    fn on_update_selection(&self, old: [i32; 2], new: [i32; 2], composing: [i32; 2])
        -> Result<(), CallbackFailure> {
        use crate::native_input_method_service_client::{UpdateSelectionArguments, ON_UPDATE_SELECTION};
        let arguments = UpdateSelectionArguments { old, new, composing };
        let payload = unsafe { std::slice::from_raw_parts(
            (&arguments as *const UpdateSelectionArguments).cast(), std::mem::size_of_val(&arguments)) };
        self.image_virtual_payload(ON_UPDATE_SELECTION, payload, "InputMethodService.onUpdateSelection")
    }
    fn on_finish_candidates_view(&self, finishing: bool) -> Result<(), CallbackFailure> {
        self.image_virtual_payload(native_service_context_client::SERVICE_ON_FINISH_CANDIDATES_VIEW,
            &[u8::from(finishing)], "InputMethodService.onFinishCandidatesView")
    }
    fn on_key_before_super(&self, arguments: crate::native_abstract_input_method_service::service_abi::KeyArguments)
        -> Result<(), CallbackFailure> {
        let payload = unsafe { std::slice::from_raw_parts(
            (&arguments as *const crate::native_abstract_input_method_service::service_abi::KeyArguments).cast(),
            std::mem::size_of::<crate::native_input_method_service_client::KeyArguments>()) };
        self.image_virtual_payload(crate::native_input_method_service_client::ON_KEY_BEFORE_SUPER,
            payload, if arguments.down { "InputMethodService.onKeyDown" } else { "InputMethodService.onKeyUp" })
    }
    unsafe fn on_compute_insets(&self, insets: &Arc<crate::native_abstract_input_method_service::insets::Insets>)
        -> Result<(), CallbackFailure> {
        let reference = insets.as_reference();
        let payload = std::slice::from_raw_parts(
            (&reference as *const crate::native_abstract_input_method_service::insets_abi::InsetsReference).cast::<u8>(),
            std::mem::size_of::<crate::native_abstract_input_method_service::insets_abi::InsetsReference>());
        self.image_virtual_payload(native_service_context_client::SERVICE_ON_COMPUTE_INSETS,
            payload, "InputMethodService.onComputeInsets")
    }
}
impl ServiceWindowContext {
    fn start_input_virtual(&self, operation: u32, info: Option<&Arc<crate::native_editor_info::EditorInfo>>,
        restarting: bool, stage: &'static str) -> Result<(), CallbackFailure> {
        let info = info.map(|info| info.sdk_reference());
        let arguments = crate::native_input_method_service_client::StartInputArguments {
            editor: info.as_ref().map_or(std::ptr::null(), |info| info), restarting,
        };
        let payload = unsafe { std::slice::from_raw_parts(
            (&arguments as *const crate::native_input_method_service_client::StartInputArguments).cast::<u8>(),
            std::mem::size_of::<crate::native_input_method_service_client::StartInputArguments>()) };
        self.image_virtual_payload(operation, payload, stage)
    }
    fn image_virtual(&self, operation: u32, stage: &'static str) -> Result<(), CallbackFailure> {
        self.image_virtual_payload(operation, &[], stage)
    }
    fn image_virtual_payload(&self, operation: u32, payload: &[u8], stage: &'static str) -> Result<(), CallbackFailure> {
        let service = self.service()?;
        // These callbacks are entered by this same IME's HandlerCaller on AT.mH.
        // Hold the whole Service/component/Application/image, not just its base.
        unsafe { service.input_method_image.as_ref()
            .ok_or_else(|| invariant("InputMethodService lost its actual image virtual callback root"))?
            .input_method_virtual(operation, payload, stage) }
    }
}
impl crate::native_view_configuration::ConfigurationContext for ServiceWindowContext {
    unsafe fn assert_configuration_context(&self, method: &str) -> Result<(), CallbackFailure> {
        crate::native_view_configuration::ConfigurationContext::assert_configuration_context(self.service()?.as_ref(), method)
    }
    unsafe fn configuration_resources(&self) -> Result<Resources, CallbackFailure> {
        crate::native_view_configuration::ConfigurationContext::configuration_resources(self.service()?.as_ref())
    }
    fn configuration_display_id(&self) -> Result<i32, CallbackFailure> {
        crate::native_view_configuration::ConfigurationContext::configuration_display_id(self.service()?.as_ref())
    }
}
macro_rules! inherited_service_view {
    ($($name:ident -> $result:ty;)*) => {$(
        fn $name(&self) -> Result<$result, CallbackFailure> {
            crate::native_view::ViewContext::$name(self.service()?.as_ref())
        }
    )*};
}
impl crate::native_view::ViewContext for ServiceWindowContext {
    fn dialog_window_context(&self) -> Result<Option<Arc<dyn crate::native_window::WindowContext>>, CallbackFailure> {
        Ok(Some(self.same()?))
    }
    fn application_package_manager(&self)
        -> Result<Option<crate::native_context_impl::NativeContextPackageManager>, CallbackFailure> {
        crate::native_view::ViewContext::application_package_manager(self.service()?.as_ref())
    }

    unsafe fn start_activity(&self, intent: &native_application_abi::Reference)
        -> Result<(), crate::native_activity::StartActivityError> {
        unsafe { crate::native_view::ViewContext::start_activity(self.service()?.as_ref(), intent) }
    }

    unsafe fn declared_view_constructors(&self)
        -> Result<Option<Arc<dyn crate::native_view::DeclaredViewConstructors>>, CallbackFailure> {
        crate::native_view::ViewContext::declared_view_constructors(self.service()?.as_ref())
    }
    fn sensor_manager(&self,create:&crate::native_sensor_manager_reference::SensorManagerFactory)
        ->Result<Option<crate::native_sensor_manager_reference::SensorManagerReference>,CallbackFailure>{crate::native_view::ViewContext::sensor_manager(self.service()?.as_ref(),create)}
    fn user_id(&self)->Result<i32,CallbackFailure>{crate::native_view::ViewContext::user_id(self.service()?.as_ref())}
fn window_manager_reference(&self)->Result<Option<native_application_abi::Reference>,CallbackFailure>{
crate::native_view::ViewContext::window_manager_reference(self.service()?.as_ref())
    }
    fn display(&self)->Result<Option<native_display_client::Display>,CallbackFailure>{crate::native_view::ViewContext::display(self.service()?.as_ref())}
    fn display_no_verify(&self)->Result<Option<native_display_client::Display>,CallbackFailure>{self.service()?.attached_base()?.display_no_verify()}
    fn search_manager(&self)->Result<Option<::native_search_manager_client::SearchManager>,CallbackFailure>{
        BaseContext::search_manager(&self.service()?.attached_base()?)
    }
    fn app_widget_manager(&self)->Result<Option<::native_context_sdk_abi::AppWidgetManagerHandle>,CallbackFailure>{
        BaseContext::app_widget_manager(&self.service()?.attached_base()?)
    }
    fn autofill_manager(&self)
        -> Result<Option<crate::native_autofill_manager_reference::AutofillManagerReference>, CallbackFailure> {
        crate::native_view::ViewContext::autofill_manager(self.service()?.as_ref())
    }
    fn text_classification_settings(&self)
        -> Result<Arc<crate::native_text_classification_constants::TextClassificationConstants>, CallbackFailure> {
        crate::native_view::ViewContext::text_classification_settings(self.service()?.as_ref())
    }
    unsafe fn bind_service(&self, intent: Option<&native_application_abi::Reference>,
        connection: Option<&native_context_sdk::ServiceConnection>, flags: i32)
        -> Result<bool, CallbackFailure> {
        crate::native_view::ViewContext::bind_service(self.service()?.as_ref(), intent, connection, flags)
    }
    unsafe fn unbind_service(&self, connection: Option<&native_context_sdk::ServiceConnection>)
        -> Result<(), CallbackFailure> {
        crate::native_view::ViewContext::unbind_service(self.service()?.as_ref(), connection)
    }
    unsafe fn layout_inflater_reference(&self)
        -> Result<native_application_abi::Reference, CallbackFailure> {
        crate::native_window::WindowContext::layout_inflater(self)?.reference().map(|value| value.as_reference())
    }
    unsafe fn wallpaper_manager(&self)
        ->Result<Option<native_wallpaper_manager_client::ContextWallpaperManager>,CallbackFailure>{
        crate::native_view::ViewContext::wallpaper_manager(self.service()?.as_ref())
    }
    inherited_service_view! {
        content_resolver -> native_application_abi::ContentResolver;
        retained_context -> native_application_abi::SharedReference;
        package_name -> Option<Vec<u16>>;
        base_package_name -> Option<Vec<u16>>;
        op_package_name -> Option<Vec<u16>>;
        next_autofill_id -> i32;
        main_thread_handler -> Option<native_handler_runtime::Handler>;
        package_manager -> Option<native_package_manager_reference::PackageManagerReference>;
        input_method_manager -> Option<crate::native_input_method_manager_reference::InputMethodManagerReference>;
        input_method_manager_sdk -> Option<native_input_method_manager_client::InputMethodManager>;
        is_configuration_context -> bool;
        application_target_sdk -> i32;
        application_flags -> u32;
        is_restricted -> bool;
        can_load_unsafe_resources -> bool;
        autofill_compatibility_enabled -> bool;
        back_activity_info -> Option<Option<(bool, bool)>>;
        application_predictive_back_enabled -> bool;
        content_capture_options -> Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>;
        accessibility_constructor_context -> Arc<dyn native_accessibility_manager_client::ConstructorContext + Send + Sync>;
    }
    fn update_display(&self, display: i32) -> Result<(), CallbackFailure> {
        crate::native_view::ViewContext::update_display(self.service()?.as_ref(), display)
    }
    fn default_theme_resource(&self, resource: u32) -> Result<u32, CallbackFailure> {
        crate::native_view::ViewContext::default_theme_resource(self.service()?.as_ref(), resource)
    }
    unsafe fn wrap_theme(self: Arc<Self>, resource: u32) -> Result<Arc<dyn crate::native_view::ViewContext>, CallbackFailure> {
        crate::native_context_theme_wrapper::InflationThemeContext::new(self, resource)
            .map(|context| context as Arc<dyn crate::native_view::ViewContext>)
    }
    unsafe fn assert_layout_inflater_context(&self) -> Result<(), CallbackFailure> {
        crate::native_view::ViewContext::assert_layout_inflater_context(self.service()?.as_ref())
    }
    unsafe fn view_resources(&self) -> Result<Option<Resources>, CallbackFailure> {
        crate::native_view::ViewContext::view_resources(self.service()?.as_ref())
    }
    unsafe fn view_theme(&self) -> Result<Option<Theme>, CallbackFailure> {
        crate::native_view::ViewContext::view_theme(self.service()?.as_ref())
    }
    unsafe fn accessibility_enabled(&self) -> Result<bool, CallbackFailure> {
        crate::native_view::ViewContext::accessibility_enabled(self.service()?.as_ref())
    }
}
impl crate::native_window::WindowContext for ServiceWindowContext {
    fn view_context(&self) -> Result<Arc<dyn crate::native_view::ViewContext>, CallbackFailure> { Ok(self.same()?) }
    fn context_reference(&self) -> Result<native_application_abi::Reference, CallbackFailure> { Ok(self.service()?.reference()) }
    fn package_name(&self) -> Result<Vec<u16>, CallbackFailure> {
        BaseContext::package_name(&self.service()?.attached_base()?).map(|name| name.to_utf16_vec())
    }
    fn application_context(&self) -> Result<Option<crate::native_context_theme_wrapper::ApplicationContextReference>, CallbackFailure> {
        BaseContext::application_context(&self.service()?.attached_base()?)
    }
    fn display_no_verify(&self) -> Result<Option<native_display_client::Display>, CallbackFailure> {
        BaseContext::display_no_verify(&self.service()?.attached_base()?)
    }
    fn is_ui_context(&self) -> Result<bool, CallbackFailure> {
        // This actual facet is bound only to the constructor-issued WindowProvider superclass.
        self.service()?.superclass()?;
        Ok(true) // Original WindowProviderService.isUiContext, not ContextImpl's default.
    }
    unsafe fn resources(&self) -> Result<Option<Resources>, CallbackFailure> {
        crate::native_view::ViewContext::view_resources(self)
    }
    unsafe fn window_style(&self) -> Result<native_system_resources_client::ThemedTypedArray, CallbackFailure> {
        crate::native_view::ViewContext::view_theme(self)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .obtain_styled_attributes_null_classified(&native_system_resources_client::styleables::WINDOW, 0, 0)
    }
    unsafe fn layout_inflater(&self) -> Result<Arc<crate::native_layout_inflater::LayoutInflater>, CallbackFailure> {
        let service = self.service()?;
        service.attached_base()?.layout_inflater_for_outer(self.same()?)
    }
    fn global_setting(&self, name: &str, fallback: i32) -> Result<i32, CallbackFailure> {
        BaseContext::global_setting(&self.service()?.attached_base()?, name, fallback)
    }
    fn has_picture_in_picture_feature(&self) -> Result<bool, CallbackFailure> {
        BaseContext::has_system_feature(&self.service()?.attached_base()?, "android.software.picture_in_picture")
    }
    unsafe fn context_color(&self, id: u32) -> Result<i32, CallbackFailure> {
        let resources = crate::native_view::ViewContext::view_resources(self)?;
        let theme = crate::native_view::ViewContext::view_theme(self)?;
        resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .color_with_theme(id, theme.as_ref()).map(|color| color as i32)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)
    }
    unsafe fn context_drawable(&self, id: u32)
        -> Result<Option<DrawableInstanceHandle>, CallbackFailure> {
        let resources = crate::native_view::ViewContext::view_resources(self)?;
        let theme = crate::native_view::ViewContext::view_theme(self)?;
        crate::native_system_resources::reference_drawable_for_density(
            resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?.borrowed_handle(), id, 0,
            theme.as_ref().map_or(std::ptr::null(), Theme::borrowed_handle))
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)
    }
    fn has_watch_feature(&self) -> Result<bool, CallbackFailure> {
        BaseContext::has_system_feature(&self.service()?.attached_base()?, "android.hardware.type.watch")
    }
}

impl ServiceRecord {
    fn retained_service(&self) -> Result<Arc<Self>, CallbackFailure> {
        self.self_reference.upgrade().ok_or_else(||
            invariant("Service Context lost its constructor-issued whole object"))
    }
    fn attached_base(&self) -> Result<NativeApplicationContext, CallbackFailure> {
        self._context.base_context().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    // Same constructor allocation kept by mBase; never wrap a cloned value view.
    fn attached_base_arc(&self) -> Result<Arc<NativeApplicationContext>, CallbackFailure> {
        let base = lock_unpoisoned(&self._context.base_context).clone();
        base.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn superclass(&self)
        -> Result<&crate::native_abstract_input_method_service::AbstractInputMethodService, CallbackFailure> {
        self.abstract_input_method.as_deref().ok_or_else(||
            invariant("WindowProvider facet has no actual constructor-issued superclass"))
    }
    fn object_text(&self) -> Result<Vec<u16>, CallbackFailure> {
        if let Some(image) = &self.input_method_image {
            // Actual original main callback can legally reenter Object.toString
            // without relocking the mutable NativeService lifecycle envelope.
            let _service = self.retained_service()?;
            return unsafe { image.object_to_string_utf16() };
        }
        lock_unpoisoned(&self.instance).object_to_string_utf16()
    }
}

impl crate::native_window_token_client::WindowTokenContext for ServiceRecord {
    fn window_token_context_kind(&self) -> crate::native_window_token_client::WindowTokenContextKind {
        // Only the actual constructor-issued superclass attaches this facet.
        crate::native_window_token_client::WindowTokenContextKind::WindowProviderService
    }
    fn is_input_method_service(&self) -> bool { self.abstract_input_method.is_some() }
    fn display_id(&self) -> Result<i32, CallbackFailure> {
        BaseContext::display_id(&self.attached_base()?)
    }
    fn update_display(&self, display_id: i32) -> Result<(), CallbackFailure> {
        self.attached_base()?.update_display(display_id)
    }
    fn dispatch_configuration_changed(&self, config: &crate::native_configuration::ConfigurationReference)
        -> Result<(), CallbackFailure> {
        lock_unpoisoned(&self.instance).window_configuration_changed(config)
    }
    fn resource_configuration_text(&self) -> Result<Vec<u16>, CallbackFailure> {
        crate::native_window_token_client::WindowTokenContext::resource_configuration_text(&self.attached_base()?)
    }
    fn destroy(&self) -> Result<(), CallbackFailure> {
        // Context.destroy is empty and ContextWrapper/WindowProviderService do
        // not override it. AT handleStopService owns detachAndCleanUp and H119;
        // a token-removal callback must not invent early Service/base cleanup.
        Ok(())
    }
}

impl crate::native_window_manager_impl::WindowManagerContext for ServiceRecord {
    fn with_metrics_configuration(&self,
        read: &mut dyn FnMut(&crate::native_configuration::ConfigurationReference)
            -> crate::native_window_manager_impl::MetricsConfiguration)
        -> Result<crate::native_window_manager_impl::MetricsConfiguration, CallbackFailure> {
        crate::native_window_manager_impl::WindowManagerContext::with_metrics_configuration(
            &self.attached_base()?, read)
    }
    fn metrics_token(&self) -> Result<Option<binder::SpIBinder>, CallbackFailure> {
        crate::native_window_manager_impl::WindowManagerContext::metrics_token(&self.attached_base()?)
    }
    fn metrics_display_id(&self) -> Result<i32, CallbackFailure> {
        BaseContext::display_id(&self.attached_base()?)
    }
    fn root_view_context(self: Arc<Self>)
        -> Result<Arc<dyn crate::native_view::ViewContext>, CallbackFailure> { Ok(self) }
    fn display_no_verify(&self) -> Result<Option<native_display_client::Display>, CallbackFailure> {
        self.attached_base()?.get_display_no_verify().map_err(|message|
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message)))
    }
    fn user_id(&self) -> i32 {
        // This manager is published only after successful attachBaseContext.
        // mBase remains attached after stop; no default identity replaces it.
        self._context.base_context().expect("initialized Service WindowManager has its original mBase")
            .user_id() as i32
    }
    fn window_provider(&self) -> Option<&dyn crate::native_window_manager_impl::WindowProviderTypeCheck> {
        self.abstract_input_method.as_ref().map(|_| self as &dyn crate::native_window_manager_impl::WindowProviderTypeCheck)
    }
}

impl crate::native_window_manager_impl::WindowProviderTypeCheck for ServiceRecord {
    fn assert_window_type_matches(&self, window_type: i32) -> Result<(), CallbackFailure> {
        if (1000..=1999).contains(&window_type) { return Ok(()); }
        let provider = self.superclass()?;
        if provider.window_type() == window_type { return Ok(()); }
        let message = format!("Window type mismatch. Window Context's window type is {}, while LayoutParams' type is set to {}. Please create another Window Context via createWindowContext(getDisplay(), {}, null) to add window with type:{}",
            provider.window_type(), window_type, window_type, window_type);
        let exception = native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec()));
        let options = provider.window_context_options();
        if !options.get_boolean("android.windowContext.isWindowProviderService", false)? {
            return Err(exception);
        }
        crate::native_strictmode_runtime::NativeStrictMode::on_incorrect_context_used(
            "WindowContext's window type must match type in WindowManager.LayoutParams",
            native_binder_failure_sdk::callback_failure_local_exception(exception))
    }
}


impl crate::native_view_configuration::ConfigurationContext for ServiceRecord {
    unsafe fn assert_configuration_context(&self, method: &str) -> Result<(), CallbackFailure> {
        crate::native_strictmode_runtime::NativeStrictMode::assert_configuration_context(method,
            || Ok(self.attached_base()?.is_configuration_context()), || self.object_text())
    }
    unsafe fn configuration_resources(&self) -> Result<Resources, CallbackFailure> {
        BaseContext::resources(&self.attached_base()?)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn configuration_display_id(&self) -> Result<i32, CallbackFailure> {
        BaseContext::display_id(&self.attached_base()?)
    }
}

impl crate::native_view::ViewContext for ServiceRecord {
    fn application_package_manager(&self)
        -> Result<Option<crate::native_context_impl::NativeContextPackageManager>, CallbackFailure> {
        self.attached_base()?.package_manager().map_err(native_binder_failure_sdk::status_to_callback_failure)
    }

    unsafe fn start_activity(&self, intent: &native_application_abi::Reference)
        -> Result<(), crate::native_activity::StartActivityError> {
        let base = self.attached_base()?;
        crate::native_activity::activity_launch::start_context_activity(self, &base, intent)
    }

    unsafe fn declared_view_constructors(&self)
        -> Result<Option<Arc<dyn crate::native_view::DeclaredViewConstructors>>, CallbackFailure> {
        Ok(self._application.declared_view_constructors())
    }
    fn sensor_manager(&self,create:&crate::native_sensor_manager_reference::SensorManagerFactory)
        ->Result<Option<crate::native_sensor_manager_reference::SensorManagerReference>,CallbackFailure>{BaseContext::sensor_manager(&self.attached_base()?,create)}
    fn user_id(&self)->Result<i32,CallbackFailure>{BaseContext::user_id(&self.attached_base()?)}
    fn window_manager_reference(&self)->Result<Option<native_application_abi::Reference>,CallbackFailure>{
        if self.abstract_input_method.is_some(){
self.superclass()?.window_provider().window_manager().map(|manager|manager.reference(None)
                .map(|manager|unsafe{manager.sdk_reference()})).transpose()
        }else{self.attached_base_arc()?.window_manager().map(|manager|Some(unsafe{manager.sdk_reference()}))}
    }
    fn display(&self)->Result<Option<native_display_client::Display>,CallbackFailure>{self.attached_base()?.get_display()}
    fn display_no_verify(&self)->Result<Option<native_display_client::Display>,CallbackFailure>{self.attached_base()?.display_no_verify()}
    fn search_manager(&self)->Result<Option<::native_search_manager_client::SearchManager>,CallbackFailure>{
        BaseContext::search_manager(&self.attached_base()?)
    }
    fn app_widget_manager(&self)->Result<Option<::native_context_sdk_abi::AppWidgetManagerHandle>,CallbackFailure>{
        BaseContext::app_widget_manager(&self.attached_base()?)
    }
    fn autofill_manager(&self)
        -> Result<Option<crate::native_autofill_manager_reference::AutofillManagerReference>, CallbackFailure> {
        BaseContext::autofill_manager(&self.attached_base()?)
    }
    fn text_classification_settings(&self)
        -> Result<Arc<crate::native_text_classification_constants::TextClassificationConstants>, CallbackFailure> {
        BaseContext::text_classification_settings(&self.attached_base()?)
    }
    unsafe fn bind_service(&self, intent: Option<&native_application_abi::Reference>,
        connection: Option<&native_context_sdk::ServiceConnection>, flags: i32)
        -> Result<bool, CallbackFailure> {
        BaseContext::bind_service(&self.attached_base()?, intent, connection, flags)
    }
    unsafe fn unbind_service(&self, connection: Option<&native_context_sdk::ServiceConnection>)
        -> Result<(), CallbackFailure> { BaseContext::unbind_service(&self.attached_base()?, connection) }
    unsafe fn layout_inflater_reference(&self)
        -> Result<native_application_abi::Reference, CallbackFailure> {
        let same = self.retained_service()?;
        let inflater = self.attached_base()?.layout_inflater_for_outer(same.window_context())?;
        inflater.reference().map(|value| value.as_reference())
    }
    unsafe fn wallpaper_manager(&self)
        ->Result<Option<native_wallpaper_manager_client::ContextWallpaperManager>,CallbackFailure>{
        BaseContext::wallpaper_manager(&self.attached_base()?)
    }
    fn content_resolver(&self) -> Result<native_application_abi::ContentResolver, CallbackFailure> {
        BaseContext::content_resolver(&self.attached_base()?)
    }
    fn update_display(&self, id: i32) -> Result<(), CallbackFailure> { self.attached_base()?.update_display(id) }
    fn retained_context(&self) -> Result<native_application_abi::SharedReference, CallbackFailure> {
        Ok(self.retained_service()?.shared_reference())
    }
    fn base_package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        BaseContext::base_package_name(&self.attached_base()?)
    }
    fn package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        BaseContext::package_name(&self.attached_base()?).map(|name| Some(name.to_utf16_vec()))
    }
    fn op_package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        BaseContext::op_package_name(&self.attached_base()?)
    }
    fn next_autofill_id(&self) -> Result<i32, CallbackFailure> {
        BaseContext::next_autofill_id(&self.attached_base()?)
    }
    fn main_thread_handler(&self) -> Result<Option<native_handler_runtime::Handler>, CallbackFailure> {
        BaseContext::main_thread_handler(&self.attached_base()?)
    }
    fn package_manager(&self) -> Result<Option<native_package_manager_reference::PackageManagerReference>, CallbackFailure> {
        BaseContext::package_manager_typed_reference(&self.attached_base()?)
    }
    fn input_method_manager(&self) -> Result<Option<crate::native_input_method_manager_reference::InputMethodManagerReference>, CallbackFailure> {
        self.attached_base()?.input_method_manager()
    }
    /// Same original Context IMM through its allocating owner's SDK projection.
    fn input_method_manager_sdk(&self) -> Result<Option<native_input_method_manager_client::InputMethodManager>, CallbackFailure>{
        self.attached_base()?.input_method_manager_sdk()
    }

    fn is_configuration_context(&self) -> Result<bool, CallbackFailure> { Ok(self.attached_base()?.is_configuration_context()) }
    fn default_theme_resource(&self, resource: u32) -> Result<u32, CallbackFailure> {
        BaseContext::default_theme_resource(&self.attached_base()?, resource)
    }
    unsafe fn wrap_theme(self: Arc<Self>, resource: u32) -> Result<Arc<dyn crate::native_view::ViewContext>, CallbackFailure> {
        crate::native_context_theme_wrapper::InflationThemeContext::new(self, resource)
            .map(|context| context as Arc<dyn crate::native_view::ViewContext>)
    }
    unsafe fn assert_layout_inflater_context(&self) -> Result<(), CallbackFailure> {
        crate::native_strictmode_runtime::NativeStrictMode::assert_configuration_context("LayoutInflater",
            || Ok(self.attached_base()?.is_configuration_context()), || self.object_text())
    }
    unsafe fn view_resources(&self) -> Result<Option<Resources>, CallbackFailure> {
        BaseContext::resources(&self.attached_base()?)
    }
    unsafe fn view_theme(&self) -> Result<Option<Theme>, CallbackFailure> {
        BaseContext::theme(&self.attached_base()?)
    }
    fn application_target_sdk(&self) -> Result<i32, CallbackFailure> {
        BaseContext::application_target_sdk(&self.attached_base()?)
    }
    fn application_flags(&self) -> Result<u32, CallbackFailure> { self.attached_base()?.application_flags() }
    fn back_activity_info(&self) -> Result<Option<Option<(bool, bool)>>, CallbackFailure> {
        // The actual object is this Service, not an Activity; Checker unwraps
        // ContextWrapper to its same ContextImpl and ends at that real non-Activity.
        Ok(None)
    }
    fn application_predictive_back_enabled(&self) -> Result<bool, CallbackFailure> {
        self.attached_base()?.application_on_back_invoked_callback_enabled()
    }
    fn is_restricted(&self) -> Result<bool, CallbackFailure> { Ok(self.attached_base()?.is_restricted()) }
    fn can_load_unsafe_resources(&self) -> Result<bool, CallbackFailure> { self.attached_base()?.can_load_unsafe_resources() }
    fn autofill_compatibility_enabled(&self) -> Result<bool, CallbackFailure> {
        Ok(self.attached_base()?.autofill_options().as_ref().map_or(false, |options| options.compat_mode_enabled))
    }
    fn content_capture_options(&self) -> Result<Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>, CallbackFailure> {
        Ok(self.attached_base()?.content_capture_options())
    }
    unsafe fn accessibility_enabled(&self) -> Result<bool, CallbackFailure> {
        crate::native_view::context_accessibility_enabled(self, Arc::new(self.attached_base()?))
    }
    fn accessibility_constructor_context(&self)
        -> Result<Arc<dyn native_accessibility_manager_client::ConstructorContext + Send + Sync>, CallbackFailure> {
        Ok(Arc::new(self.attached_base()?))
    }
}

