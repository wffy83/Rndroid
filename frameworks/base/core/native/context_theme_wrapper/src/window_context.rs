// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContextThemeWrapper's Window facet over the original Dialog constructor object.
//! Theme/resources/inflater state lives only in InflationThemeContext's one wrapper;
//! this type transports its other original Context interfaces, not a second Context.
#[cfg(native_framework_libcore)]
use crate::native_graphics_drawable::DrawableInstanceHandle;
#[cfg(not(native_framework_libcore))]
use native_drawable_factory_client::DrawableInstanceHandle;
#[cfg(native_framework_libcore)]
use crate::native_package_manager_reference;
use crate::native_context_theme_wrapper::{ApplicationContextReference, InflationThemeContext};
use native_handler_runtime::CallbackFailure;
use crate::native_layout_inflater::LayoutInflater;
use native_system_resources_client::{Resources, Theme, ThemedTypedArray};
use crate::native_view::ViewContext;
use crate::native_window::WindowContext;
use std::sync::{Arc, Weak};

/// Original ContextThemeWrapper(Context, theme) selected by Dialog.
pub struct WindowThemeContext {
    theme: Arc<InflationThemeContext>,
    base: Arc<dyn WindowContext>,
    same: Weak<Self>,
}
impl WindowThemeContext {
    /// # Safety
    /// The base is the actual caller Context's inward facet, not a base-only
    /// replacement or an outward Service lease stored back into that Service.
    /// Its whole allocation/image stays rooted through construction and use.
    pub unsafe fn new(base: Arc<dyn WindowContext>, resource: u32)
        -> Result<Arc<Self>, CallbackFailure> {
        let view_base = base.view_context()?;
        let theme = InflationThemeContext::new(view_base, resource)?;
        Ok(Arc::new_cyclic(|same| Self { theme, base, same: same.clone() }))
    }
    fn same(&self) -> Result<Arc<Self>, CallbackFailure> {
        self.same.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedThemeContext))
    }

    pub(crate) fn set_resolved_theme(&self, theme: Theme) {
        self.theme.set_theme_object(Some(theme));
    }
}
impl crate::native_view_configuration::ConfigurationContext for WindowThemeContext {
    unsafe fn assert_configuration_context(&self, method: &str) -> Result<(), CallbackFailure> {
        crate::native_view_configuration::ConfigurationContext::assert_configuration_context(
            self.theme.as_ref(), method)
    }
    unsafe fn configuration_resources(&self) -> Result<Resources, CallbackFailure> {
        crate::native_view_configuration::ConfigurationContext::configuration_resources(self.theme.as_ref())
    }
    fn configuration_display_id(&self) -> Result<i32, CallbackFailure> {
        crate::native_view_configuration::ConfigurationContext::configuration_display_id(self.theme.as_ref())
    }
}

// Each entry delegates the original inherited call to the SAME theme-wrapper
// object. No new cache, getter call, synthesized default, or trait upcast occurs.
macro_rules! inherited_view {
    ($($name:ident -> $result:ty;)*) => {$(
        fn $name(&self) -> Result<$result, CallbackFailure> { ViewContext::$name(self.theme.as_ref()) }
    )*};
}
impl ViewContext for WindowThemeContext {
    fn dialog_window_context(&self) -> Result<Option<Arc<dyn WindowContext>>, CallbackFailure> {
        Ok(Some(self.same()?))
    }
    unsafe fn start_activity(&self, intent: &native_application_abi::Reference)
        -> Result<(), crate::native_activity::StartActivityError> {
        unsafe { self.theme.start_activity(intent) }
    }

    fn audio_manager(&self) -> Result<Option<Arc<dyn crate::native_audio_manager_client::AudioManagerForView>>, CallbackFailure> {
        self.theme.audio_manager()
    }
    fn sensor_manager(&self,create:&crate::native_sensor_manager_reference::SensorManagerFactory)
        ->Result<Option<crate::native_sensor_manager_reference::SensorManagerReference>,CallbackFailure>{self.theme.sensor_manager(create)}
    fn user_id(&self)->Result<i32,CallbackFailure>{self.theme.user_id()}
fn window_manager_reference(&self)->Result<Option<native_application_abi::Reference>,CallbackFailure>{self.theme.window_manager_reference()}
    fn display(&self)->Result<Option<native_display_client::Display>,CallbackFailure>{ViewContext::display(self.theme.as_ref())}
    fn display_no_verify(&self)->Result<Option<native_display_client::Display>,CallbackFailure>{self.theme.display_no_verify()}
    fn search_manager(&self)->Result<Option<::native_search_manager_client::SearchManager>,CallbackFailure>{
        self.theme.search_manager()
    }
    fn app_widget_manager(&self)->Result<Option<::native_context_sdk_abi::AppWidgetManagerHandle>,CallbackFailure>{
        self.theme.app_widget_manager()
    }
    fn autofill_manager(&self)
        -> Result<Option<crate::native_autofill_manager_reference::AutofillManagerReference>, CallbackFailure> {
        self.theme.autofill_manager()
    }
    fn text_classification_settings(&self)
        -> Result<Arc<crate::native_text_classification_constants::TextClassificationConstants>, CallbackFailure> {
        self.theme.text_classification_settings()
    }
    unsafe fn bind_service(&self, intent: Option<&native_application_abi::Reference>,
        connection: Option<&native_context_sdk::ServiceConnection>, flags: i32)
        -> Result<bool, CallbackFailure> { self.theme.bind_service(intent, connection, flags) }
    unsafe fn unbind_service(&self, connection: Option<&native_context_sdk::ServiceConnection>)
        -> Result<(), CallbackFailure> { self.theme.unbind_service(connection) }
    fn accessibility_manager(&self)->Result<Option<native_accessibility_manager_client::AccessibilityManager>,CallbackFailure>{
        self.theme.accessibility_manager()
    }
    fn register_receiver(&self, receiver: &native_context_sdk::NativeBroadcastReceiverObject,
        registration: native_context_sdk::ReceiverRegistrationSpec,
        handler: Option<&native_handler_runtime::Handler>)
        -> Result<Option<native_context_sdk::Intent>, CallbackFailure> {
        self.theme.register_receiver(receiver, registration, handler)
    }
    fn unregister_receiver(&self, receiver: &native_context_sdk::NativeBroadcastReceiverObject)
        -> Result<(), CallbackFailure> {
        self.theme.unregister_receiver(receiver)
    }
    fn context_class(&self)->Result<crate::native_view::context_class_metadata::ContextClass,CallbackFailure>{
        self.theme.context_class()
    }
    unsafe fn wrapper_base_context(&self)->Result<Option<(Arc<dyn ViewContext>,native_application_abi::SharedReference)>,CallbackFailure>{
        self.theme.wrapper_base_context()
    }
    fn application_context_sdk(&self)->Result<Option<native_application_abi::ApplicationContextResult>,CallbackFailure>{
        self.theme.application_context_sdk()
    }
    unsafe fn layout_inflater_reference(&self)
        -> Result<native_application_abi::Reference, CallbackFailure> {
        WindowContext::layout_inflater(self)?.reference().map(|value| value.as_reference())
    }
    unsafe fn wallpaper_manager(&self)
        ->Result<Option<native_wallpaper_manager_client::ContextWallpaperManager>,CallbackFailure>{
        self.theme.wallpaper_manager()
    }
    unsafe fn declared_view_constructors(&self)
        -> Result<Option<Arc<dyn crate::native_view::DeclaredViewConstructors>>, CallbackFailure> {
        self.theme.declared_view_constructors()
    }
    inherited_view! {
        content_resolver -> native_application_abi::ContentResolver;
        retained_context -> native_application_abi::SharedReference;
        package_name -> Option<Vec<u16>>;
        base_package_name -> Option<Vec<u16>>;
        op_package_name -> Option<Vec<u16>>;
        next_autofill_id -> i32;
        main_thread_handler -> Option<native_handler_runtime::Handler>;
        package_manager -> Option<native_package_manager_reference::PackageManagerReference>;
        application_package_manager -> Option<crate::native_context_impl::NativeContextPackageManager>;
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
    fn update_display(&self, id: i32) -> Result<(), CallbackFailure> { self.theme.update_display(id) }
    fn default_theme_resource(&self, resource: u32) -> Result<u32, CallbackFailure> {
        self.theme.default_theme_resource(resource)
    }
    unsafe fn wrap_theme(self: Arc<Self>, resource: u32) -> Result<Arc<dyn ViewContext>, CallbackFailure> {
        InflationThemeContext::new(self, resource).map(|context| context as Arc<dyn ViewContext>)
    }
    unsafe fn assert_layout_inflater_context(&self) -> Result<(), CallbackFailure> {
        self.theme.assert_layout_inflater_context()
    }
    unsafe fn view_resources(&self) -> Result<Option<Resources>, CallbackFailure> { self.theme.view_resources() }
    unsafe fn view_theme(&self) -> Result<Option<Theme>, CallbackFailure> { self.theme.view_theme() }
    unsafe fn accessibility_enabled(&self) -> Result<bool, CallbackFailure> { self.theme.accessibility_enabled() }
}
impl WindowContext for WindowThemeContext {
    fn view_context(&self) -> Result<Arc<dyn ViewContext>, CallbackFailure> { Ok(self.same()?) }
    fn context_reference(&self) -> Result<native_application_abi::Reference, CallbackFailure> {
        ViewContext::retained_context(self.theme.as_ref()).map(native_application_abi::SharedReference::into_reference)
    }
    fn package_name(&self) -> Result<Vec<u16>, CallbackFailure> { WindowContext::package_name(self.base.as_ref()) }
    fn application_context(&self) -> Result<Option<ApplicationContextReference>, CallbackFailure> {
        self.base.application_context()
    }
    fn display_no_verify(&self) -> Result<Option<native_display_client::Display>, CallbackFailure> {
        WindowContext::display_no_verify(self.base.as_ref())
    }
    fn is_ui_context(&self) -> Result<bool, CallbackFailure> { self.base.is_ui_context() }
    unsafe fn resources(&self) -> Result<Option<Resources>, CallbackFailure> { self.theme.view_resources() }
    unsafe fn window_style(&self) -> Result<ThemedTypedArray, CallbackFailure> {
        self.theme.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .obtain_styled_attributes_null_classified(&native_system_resources_client::styleables::WINDOW, 0, 0)
    }
    unsafe fn layout_inflater(&self) -> Result<Arc<LayoutInflater>, CallbackFailure> {
        self.theme.layout_inflater_from(|| self.base.layout_inflater())
    }
    fn global_setting(&self, name: &str, fallback: i32) -> Result<i32, CallbackFailure> {
        self.base.global_setting(name, fallback)
    }
    fn has_picture_in_picture_feature(&self) -> Result<bool, CallbackFailure> {
        self.base.has_picture_in_picture_feature()
    }
    unsafe fn context_color(&self, id: u32) -> Result<i32, CallbackFailure> {
        let resources = self.theme.view_resources()?;
        let theme = self.theme.view_theme()?;
        resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .color_with_theme(id, theme.as_ref()).map(|color| color as i32)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)
    }
    unsafe fn context_drawable(&self, id: u32)
        -> Result<Option<DrawableInstanceHandle>, CallbackFailure> {
        let resources = self.theme.view_resources()?;
        let theme = self.theme.view_theme()?;
        crate::native_system_resources::reference_drawable_for_density(
            resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?.borrowed_handle(),
            id, 0, theme.as_ref().map_or(std::ptr::null(), Theme::borrowed_handle))
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)
    }
    fn has_watch_feature(&self) -> Result<bool, CallbackFailure> { self.base.has_watch_feature() }
}
#[derive(Debug)]
struct ReleasedThemeContext;
impl std::fmt::Display for ReleasedThemeContext {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Dialog's original theme-wrapper facet lost its same object")
    }
}
impl std::error::Error for ReleasedThemeContext {}
