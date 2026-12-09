// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/ContextThemeWrapper.java
// Copyright (C) 2006 The Android Open Source Project

//! ContextThemeWrapper(Context, XML theme) over the original inflater Context.
//! Its mBase facade is inward; escaped Views/Factory2 arguments root the actual
//! base component independently, avoiding Activity→View→wrapper→Activity cycles.
#[cfg(native_framework_libcore)]
use crate::native_package_manager_reference;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{ContextThemeWrapper, Fields};
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{Resources, Theme};
use crate::native_view::{ContextSupport, ContextSupportBinding, ViewContext};
use std::{ffi::c_void, sync::{Arc, Mutex}};

/// The original XML-created ContextThemeWrapper, with precisely one set of
/// resources/Theme/inflater fields in its original owner, not a Theme-only copy.
pub struct InflationThemeContext {
    wrapper: Arc<ContextThemeWrapper>,
    base: Arc<dyn ViewContext>,
    support: Mutex<Option<ContextSupportBinding<ContextLease>>>,
    same: std::sync::Weak<Self>,
}

impl InflationThemeContext {
    /// Original getSystemService(LAYOUT_INFLATER_SERVICE) over this same wrapper.
    /// The Window facet supplies LayoutInflater.from(mBase), because an inflater
    /// Context is not permitted to interpret another owner's Window trait layout.
    /// # Safety
    /// Invoke on this wrapper/base's original main owner with its outward Context
    /// and factory sources retained across the original cloneInContext callback.
    pub unsafe fn layout_inflater_from(self: &Arc<Self>,
        from_base: impl FnOnce() -> Result<Arc<crate::native_layout_inflater::LayoutInflater>, CallbackFailure>)
        -> Result<Arc<crate::native_layout_inflater::LayoutInflater>, CallbackFailure> {
        let existing = self.wrapper.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).inflater.clone();
        if let Some(existing) = existing { return Ok(existing); }
        let original = from_base()?;
        let context: Arc<dyn ViewContext> = self.clone();
        // This wrapper owns the cache; the clone's mContext is the inward
        // reverse edge. reference() retains this exact wrapper before escape.
        let inflater = original.clone_for_context_cache(&context)?;
        let previous = std::mem::replace(&mut self.wrapper.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).inflater, Some(inflater.clone()));
        drop(previous);
        Ok(inflater)
    }

    /// Original constructor only stores the actual mBase and theme resource ID.
    /// It neither obtains a Theme nor asserts configuration before construction.
    /// # Safety
    /// base is this inflater's actual live Context facet. Its caller retains the
    /// component/image on the original serialized XML owner throughout construction.
    pub unsafe fn new(base: Arc<dyn ViewContext>, resource: u32)
        -> Result<Arc<Self>, CallbackFailure> {
        Ok(Arc::new_cyclic(|same| Self {
            wrapper: Arc::new(ContextThemeWrapper { fields: Mutex::new(Fields {
                base: None, typed_base: None, view_base: Some(base.clone()),
                theme_resource: resource, resources: None, override_configuration: None,
                theme: None, inflater: None,
            }) }), base, support: Mutex::new(None), same: same.clone(),
        }))
    }

    /// Original mTheme assignment of the (Context, Theme) constructor.
    pub(crate) fn set_theme_object(&self, theme: Option<Theme>) { self.wrapper.set_theme_object(theme) }

    /// Original ContextThemeWrapper(Context, Resources.Theme) constructor.
    ///
    /// The caller retains the actual base Context and component during construction.
    pub(crate) unsafe fn new_with_theme(base: Arc<dyn ViewContext>, theme: Theme)
        -> Result<Arc<Self>, CallbackFailure> {
        let context = unsafe { Self::new(base, 0)? };
        context.set_theme_object(Some(theme));
        Ok(context)
    }

    unsafe fn theme(&self) -> Result<Option<Theme>, CallbackFailure> {
        self.wrapper.theme(&|| self.wrapper.resources(), &|theme, resource, _first|
            theme.apply_style(resource, true))
    }

    unsafe fn assert_configuration(&self, consumer: &str) -> Result<(), CallbackFailure> {
        crate::native_strictmode_runtime::NativeStrictMode::assert_configuration_context(consumer,
            || self.base.is_configuration_context(), || Err(CallbackFailure::new(
                WrapperDiagnosticUnpaired)))
    }
}

struct LegacyContextLease {
    _context: Arc<InflationThemeContext>,
    // Last, so the complete wrapper/member destructors return before a last
    // escaped base component/image root can retire.
    _base: SharedReference,
}

#[derive(Debug)]
struct InvalidBaseInflater;
impl std::fmt::Display for InvalidBaseInflater {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("ContextThemeWrapper base returned a foreign cached LayoutInflater")
    }
}
impl std::error::Error for InvalidBaseInflater {}
// API: C:android.view.ContextThemeWrapper#<init>(android.content.Context,int)
unsafe extern "C" fn retain(raw: *const c_void) {
    Arc::increment_strong_count(raw.cast::<LegacyContextLease>());
}
// API: C:android.view.ContextThemeWrapper#<init>(android.content.Context,int)
unsafe extern "C" fn release(raw: *const c_void) {
    drop(Arc::from_raw(raw.cast::<LegacyContextLease>()));
}

struct ContextLease {
    _context: Arc<InflationThemeContext>,
    // Last: the exact typed base support outlives this wrapper and every
    // inherited member release, through the original foreign owner RETURN.
    _origin: ContextSupport,
}
impl crate::native_view_configuration::ConfigurationContext for InflationThemeContext {
    unsafe fn assert_configuration_context(&self, method: &str) -> Result<(), CallbackFailure> {
        self.assert_configuration(method)
    }
    unsafe fn configuration_resources(&self) -> Result<Resources, CallbackFailure> {
        self.wrapper.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn configuration_display_id(&self) -> Result<i32, CallbackFailure> {
        self.base.configuration_display_id()
    }
}

impl ViewContext for InflationThemeContext {
    unsafe fn start_activity(&self, intent: &native_application_abi::Reference)
        -> Result<(), crate::native_activity::StartActivityError> {
        unsafe { self.base.start_activity(intent) }
    }

    fn capture_context_owner(&self) -> Result<Option<crate::native_view::ContextOwnerPayloadPin>,
        native_application_abi::fields::PayloadCaptureStatus> {
        // Same immutable inherited base. Do not reacquire Actor/Fields or
        // discard a partial Actor pin in this second, pure owner stage.
        self.base.capture_context_owner()
    }
    fn capture_context_payload(&self) -> Result<crate::native_view::ContextPayloadPin,
        native_application_abi::fields::PayloadCaptureStatus> {
        use native_application_abi::fields::PayloadCaptureStatus;
        // The exact immutable mBase supplies the same raw component pin in
        // either Activity mode; selected complete support is a separate method.
        let origin = ViewContext::capture_context_payload(self.base.as_ref())?;
        let context = self.same.upgrade().ok_or(PayloadCaptureStatus::RequiredContextRetired)?;
        Ok(unsafe { crate::native_view::ContextPayloadPin::with_origin(context, &origin) })
    }
    fn context_payload_pin(&self) -> Result<Option<crate::native_view::ContextPayloadPin>, CallbackFailure> {
        let Some(origin) = self.base.context_payload_pin()? else { return Ok(None); };
        let context = self.same.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedWrapper))?;
        // This pins the same XML wrapper and its actual inherited state only.
        // ContextLease keeps the independent base support through release RETURN.
        Ok(Some(unsafe { crate::native_view::ContextPayloadPin::with_origin(context, &origin) }))
    }
    fn context_support(&self) -> Result<Option<ContextSupport>, CallbackFailure> {
        let Some(origin) = self.base.context_support()? else { return Ok(None); };
        let context = self.same.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedWrapper))?;
        let cached = self.support.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(ContextSupportBinding::rooted);
        let value = match cached {
            Some(value) if Arc::ptr_eq(&value._context, &context)
                && std::ptr::eq(Arc::as_ptr(&value._context.base) as *const (), Arc::as_ptr(&self.base) as *const ())
                && value._origin.component_identity() == origin.component_identity() => value,
            cached => {
                drop(cached);
                let value = origin.pair_outward(ContextLease { _context: context.clone(), _origin: origin.clone() });
                let old = self.support.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .replace(value.inward_binding());
                drop(old);
                value
            },
        };
        // Canonical wrapper Reference owns the complete pair, with the same
        // actual base support and component fence. No legacy rooted call can
        // manufacture this selected support or reopen a retired bare value.
        let origin = value._origin.clone();
        let payload = unsafe { crate::native_view::ContextPayloadPin::with_origin(context, &origin.payload_pin()) };
        Ok(Some(unsafe { origin.with_context(payload, value.into_reference()) }))
    }
    fn audio_manager(&self) -> Result<Option<Arc<dyn crate::native_audio_manager_client::AudioManagerForView>>, CallbackFailure> {
        self.base.audio_manager()
    }
    fn sensor_manager(&self,create:&crate::native_sensor_manager_reference::SensorManagerFactory)
        ->Result<Option<crate::native_sensor_manager_reference::SensorManagerReference>,CallbackFailure>{self.base.sensor_manager(create)}
    fn user_id(&self)->Result<i32,CallbackFailure>{self.base.user_id()}
fn window_manager_reference(&self)->Result<Option<Reference>,CallbackFailure>{self.base.window_manager_reference()}
    fn display(&self)->Result<Option<native_display_client::Display>,CallbackFailure>{ViewContext::display(self.base.as_ref())}
    fn display_no_verify(&self)->Result<Option<native_display_client::Display>,CallbackFailure>{self.base.display_no_verify()}
    fn search_manager(&self)->Result<Option<::native_search_manager_client::SearchManager>,CallbackFailure>{
        self.base.search_manager()
    }
    fn app_widget_manager(&self)->Result<Option<::native_context_sdk_abi::AppWidgetManagerHandle>,CallbackFailure>{
        self.base.app_widget_manager()
    }
    fn autofill_manager(&self)
        -> Result<Option<crate::native_autofill_manager_reference::AutofillManagerReference>, CallbackFailure> {
        self.base.autofill_manager()
    }
    fn text_classification_settings(&self)
        -> Result<Arc<crate::native_text_classification_constants::TextClassificationConstants>, CallbackFailure> {
        self.base.text_classification_settings()
    }
    unsafe fn bind_service(&self, intent: Option<&Reference>,
        connection: Option<&native_context_sdk::ServiceConnection>, flags: i32)
        -> Result<bool, CallbackFailure> { self.base.bind_service(intent, connection, flags) }
    unsafe fn unbind_service(&self, connection: Option<&native_context_sdk::ServiceConnection>)
        -> Result<(), CallbackFailure> { self.base.unbind_service(connection) }
    fn accessibility_manager(&self)->Result<Option<native_accessibility_manager_client::AccessibilityManager>,CallbackFailure>{
        self.base.accessibility_manager()
    }
    fn register_receiver(&self, receiver: &native_context_sdk::NativeBroadcastReceiverObject,
        registration: native_context_sdk::ReceiverRegistrationSpec,
        handler: Option<&native_handler_runtime::Handler>)
        -> Result<Option<native_context_sdk::Intent>, CallbackFailure> {
        self.base.register_receiver(receiver, registration, handler)
    }
    fn unregister_receiver(&self, receiver: &native_context_sdk::NativeBroadcastReceiverObject)
        -> Result<(), CallbackFailure> {
        self.base.unregister_receiver(receiver)
    }
    fn context_class(&self)->Result<crate::native_view::context_class_metadata::ContextClass,CallbackFailure>{
        Ok(crate::native_view::context_class_metadata::ContextClass{
            name:Arc::new("android.view.ContextThemeWrapper".to_utf16_vec()),
            is_wrapper:true,component:None,
        })
    }
    unsafe fn wrapper_base_context(&self)->Result<Option<(Arc<dyn ViewContext>, SharedReference)>,CallbackFailure>{
        // This exact XML wrapper has no getBaseContext override. Read its
        // SAME mBase through the real inherited method, then return its facet.
        self.wrapper.shared_base_context().map(|object|object.map(|object|(self.base.clone(),object)))
    }
    fn application_context_sdk(&self)->Result<Option<native_application_abi::ApplicationContextResult>,CallbackFailure>{
        self.base.application_context_sdk()
    }
    unsafe fn layout_inflater_reference(&self) -> Result<Reference, CallbackFailure> {
        let same = self.same.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedWrapper))?;
        let inflater = same.layout_inflater_from(|| {
            let reference = self.base.layout_inflater_reference()?;
            crate::native_layout_inflater::LayoutInflaterReference::from_borrowed_reference(&reference)
                .map(|value| value.inflater().clone())
                .ok_or_else(|| CallbackFailure::new(InvalidBaseInflater))
        })?;
        inflater.reference().map(|value| value.as_reference())
    }
    unsafe fn wallpaper_manager(&self)
        ->Result<Option<native_wallpaper_manager_client::ContextWallpaperManager>,CallbackFailure>{
        self.base.wallpaper_manager()
    }
    unsafe fn declared_view_constructors(&self)
        -> Result<Option<Arc<dyn crate::native_view::DeclaredViewConstructors>>, CallbackFailure> {
        self.base.declared_view_constructors()
    }
    fn content_resolver(&self) -> Result<native_application_abi::ContentResolver, CallbackFailure> {
        self.base.content_resolver()
    }
    fn back_activity_info(&self) -> Result<Option<Option<(bool, bool)>>, CallbackFailure> {
        self.base.back_activity_info()
    }
    fn application_predictive_back_enabled(&self) -> Result<bool, CallbackFailure> {
        self.base.application_predictive_back_enabled()
    }
    fn update_display(&self, display_id: i32) -> Result<(), CallbackFailure> {
        self.base.update_display(display_id)
    }
    fn main_thread_handler(&self) -> Result<Option<native_handler_runtime::Handler>, CallbackFailure> {
        self.base.main_thread_handler()
    }
    fn package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.base.package_name()
    }
    fn op_package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.base.op_package_name()
    }
    fn next_autofill_id(&self) -> Result<i32, CallbackFailure> { self.base.next_autofill_id() }
    fn package_manager(&self)
        -> Result<Option<native_package_manager_reference::PackageManagerReference>, CallbackFailure> {
        self.base.package_manager()
    }
    fn application_package_manager(&self)
        -> Result<Option<crate::native_context_impl::NativeContextPackageManager>, CallbackFailure> {
        self.base.application_package_manager()
    }
    fn base_package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.base.base_package_name()
    }
    fn input_method_manager(&self)
        -> Result<Option<crate::native_input_method_manager_reference::InputMethodManagerReference>, CallbackFailure> {
        // ContextThemeWrapper only substitutes its LayoutInflater service; every
        // other service delegates to this same base, without wrapper resources.
        self.base.input_method_manager()
    }
    /// Same original Context's IMM, without another service or state owner.
    fn input_method_manager_sdk(&self) -> Result<Option<native_input_method_manager_client::InputMethodManager>, CallbackFailure>{
        // ContextThemeWrapper only substitutes its LayoutInflater service; every
        // other service delegates to this same base, without wrapper resources.
        self.base.input_method_manager_sdk()
    }

    fn retained_context(&self) -> Result<SharedReference, CallbackFailure> {
        if let Some(support) = self.context_support()? { return Ok(support.shared_reference()); }
        let context = self.same.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedWrapper))?;
        let source = self.base.retained_context()?;
        Ok(unsafe { SharedReference::from_owned(Reference::from_raw_parts(
            Arc::into_raw(Arc::new(LegacyContextLease { _context: context, _base: source })).cast(),
            retain, release,
        )) })
    }
    fn is_configuration_context(&self) -> Result<bool, CallbackFailure> {
        self.base.is_configuration_context()
    }
    fn default_theme_resource(&self, resource: u32) -> Result<u32, CallbackFailure> {
        self.wrapper.default_theme_resource(resource)
    }
    unsafe fn wrap_theme(self: Arc<Self>, resource: u32)
        -> Result<Arc<dyn ViewContext>, CallbackFailure> {
        Self::new(self, resource).map(|context| context as Arc<dyn ViewContext>)
    }
    unsafe fn assert_layout_inflater_context(&self) -> Result<(), CallbackFailure> {
        self.assert_configuration("LayoutInflater")
    }
    unsafe fn view_resources(&self) -> Result<Option<Resources>, CallbackFailure> {
        self.wrapper.resources()
    }
    unsafe fn view_theme(&self) -> Result<Option<Theme>, CallbackFailure> { self.theme() }
    fn application_target_sdk(&self) -> Result<i32, CallbackFailure> {
        self.base.application_target_sdk()
    }
    fn application_flags(&self) -> Result<u32, CallbackFailure> { self.base.application_flags() }
    fn is_restricted(&self) -> Result<bool, CallbackFailure> { self.base.is_restricted() }
    fn can_load_unsafe_resources(&self) -> Result<bool, CallbackFailure> {
        self.base.can_load_unsafe_resources()
    }
    fn autofill_compatibility_enabled(&self) -> Result<bool, CallbackFailure> {
        self.base.autofill_compatibility_enabled()
    }
    fn content_capture_options(&self)
        -> Result<Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>, CallbackFailure> {
        self.base.content_capture_options()
    }
    unsafe fn accessibility_enabled(&self) -> Result<bool, CallbackFailure> {
        crate::native_view::context_accessibility_enabled(self, self.base.accessibility_constructor_context()?)
    }
    fn accessibility_constructor_context(&self)
        -> Result<Arc<dyn native_accessibility_manager_client::ConstructorContext + Send + Sync>, CallbackFailure> {
        self.base.accessibility_constructor_context()
    }
}

#[derive(Debug)]
struct ReleasedWrapper;
impl std::fmt::Display for ReleasedWrapper {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("active XML wrapper lost its original same-object allocation")
    }
}
impl std::error::Error for ReleasedWrapper {}

#[derive(Debug)]
struct WrapperDiagnosticUnpaired;
impl std::fmt::Display for WrapperDiagnosticUnpaired {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("ContextThemeWrapper Object.toString for StrictMode bad-context diagnostic is unpaired")
    }
}
impl std::error::Error for WrapperDiagnosticUnpaired {}
