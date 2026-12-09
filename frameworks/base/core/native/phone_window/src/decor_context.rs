// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DecorContext: its inherited base is the Application's display/configuration
//! Context, while resource/service getters keep the original weak Activity Context edge.
#[cfg(native_framework_libcore)]
use crate::native_package_manager_reference;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_context_theme_wrapper::{ApplicationContextReference, ContextThemeWrapper};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{Resources, Theme};
use crate::native_view::{ContextSupport, ContextSupported, ContextSupportBinding, ViewContext};
use crate::native_window::{Window, WindowContext};
use std::ffi::c_void;
use std::sync::{Arc, Mutex, Weak};

pub(super) struct DecorContext {
    wrapper: Arc<ContextThemeWrapper>,
    fields: Mutex<Fields>,
    support: Mutex<Option<ContextSupportBinding<ContextLease>>>,
    this: Weak<DecorContext>,
}
struct Fields {
    // Original mPhoneWindow/mContext relations. Outward leases separately retain the
    // same Window's actual Context; storing that root here would form a known cycle.
    window: Weak<Window>,
    context: Weak<dyn WindowContext>,
    resources: Option<Resources>,
    phone_payload: Option<super::PhonePayloadBinding>,
}
impl DecorContext {
    pub(super) unsafe fn new(application: &ApplicationContextReference,
        window: &Arc<Window>, context: &Arc<dyn WindowContext>,
        phone_payload: Option<super::PhonePayloadBinding>)
        -> Result<Arc<Self>, CallbackFailure> {
        // super(null, null) initializes no Theme or Resources. setPhoneWindow is the
        // first virtual Resources read, before getDisplayNoVerify and base construction.
        let decor = Arc::new_cyclic(|this| Self { wrapper: ContextThemeWrapper::new_default(),
            support: Mutex::new(None),
            fields: Mutex::new(Fields { window: Weak::new(),
                context: Arc::downgrade(context), resources: None, phone_payload: None }), this: this.clone() });
        decor.set_phone_window(window, context, phone_payload)?;
        let display = WindowContext::display_no_verify(context.as_ref())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let display_context = if display.id() == 0 {
            let context = application.inherited_base.configuration_context(
                &crate::native_configuration::ConfigurationReference::empty())?;
            context.update_display(0)?;
            context
        } else {
            // This is an original non-default display constructor, not a null/default
            // Context substitution. Its createDisplayContext receiver is not yet paired.
            return Err(unpaired("DecorContext.createDisplayContext(non-default Display)"));
        };
        decor.wrapper.attach_context(display_context)?;
        Ok(decor)
    }

    pub(super) unsafe fn set_phone_window(&self, window: &Arc<Window>,
        context: &Arc<dyn WindowContext>, phone_payload: Option<super::PhonePayloadBinding>)
        -> Result<(), CallbackFailure> {
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.window = Arc::downgrade(window);
            fields.context = Arc::downgrade(context);
            std::mem::replace(&mut fields.phone_payload, phone_payload)
        };
        let support = self.support.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop((retired, support));
        let resources = context.view_resources()?;
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).resources = resources;
        Ok(())
    }

    pub(super) unsafe fn resources(&self) -> Result<Option<Resources>, CallbackFailure> {
        let context = self.fields.lock().unwrap_or_else(|error| error.into_inner()).context.upgrade();
        if let Some(context) = context {
            // The original cache assignment only follows a successful virtual getter.
            let resources = context.view_resources()?;
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).resources = resources;
        }
        Ok(self.fields.lock().unwrap_or_else(|error| error.into_inner()).resources.clone())
    }

    pub(super) fn is_configuration_context(&self) -> Result<bool, CallbackFailure> {
        let context = self.fields.lock().unwrap_or_else(|error| error.into_inner()).context.upgrade();
        context.map_or(Ok(false), |context| context.is_configuration_context())
    }

    pub(super) unsafe fn set_theme(&self, resource: u32) -> Result<(), CallbackFailure> {
        self.wrapper.set_theme(resource, &|| self.resources(), &|theme, resource, _first|
            theme.apply_style(resource, true))
    }

    unsafe fn theme(&self) -> Result<Option<Theme>, CallbackFailure> {
        self.wrapper.theme(&|| self.resources(), &|theme, resource, _first|
            theme.apply_style(resource, true))
    }

    fn window_payload(&self) -> Result<Arc<dyn std::any::Any + Send + Sync>,
        native_application_abi::fields::PayloadCaptureStatus> {
        self.phone_binding().as_ref().and_then(|binding| binding.payload_pin())
            .ok_or(native_application_abi::fields::PayloadCaptureStatus::RequiredContextRetired)
    }
    fn phone_binding(&self) -> Option<super::PhonePayloadBinding> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).phone_payload.clone()
    }
    fn retained_window_payload(&self) -> Result<Arc<dyn std::any::Any + Send + Sync>, CallbackFailure> {
        self.window_payload().map_err(|_| unpaired("DecorContext original PhoneWindow physical owner retired"))
    }

    /// Legacy fallback when this Context has no paired native release owner.
    fn retained_legacy_context(&self)
        -> Result<native_application_abi::SharedReference, CallbackFailure> {
        let context = self.fields.lock().unwrap_or_else(|error| error.into_inner()).context.upgrade()
            .ok_or_else(|| unpaired("escaped DecorContext lost its original PhoneWindow Context"))?;
        let origin = ViewContext::retained_context(context.as_ref())?;
        let Some(_) = self.phone_binding() else {
            // Original non-Activity constructor, including Service/Dialog:
            // retain its original complete legacy Context without demanding
            // an Activity MAIN capability or claiming selected support.
            let context = self.this.upgrade().ok_or_else(|| unpaired("released DecorContext"))?;
            return Ok(legacy_reference(LegacyContextReference::Original { _lease: LegacyContextLease {
                context, _origin: origin } }));
        };
        let payload = context.context_payload_pin()?
            .ok_or_else(|| unpaired("DecorContext original component physical pin is unpaired"))?;
        let component = payload.component_pin()
            .ok_or_else(|| unpaired("DecorContext original component release owner is unpaired"))?;
        let window_pin = self.retained_window_payload()?;
        let context = self.this.upgrade()
            .ok_or_else(|| unpaired("released DecorContext"))?;
        // Legacy support remains its original full Reference. Only its raw
        // owner retirement is paired; no selected ContextSupport is invented.
        let value = unsafe { component.pair_outward(MainLegacyContextLease {
            context, _window_pin: window_pin, _origin: origin }) };
        Ok(legacy_reference(LegacyContextReference::MainBound { _lease: value }))
    }
}

struct LegacyContextLease {
    #[allow(dead_code)] // Original same allocation precedes its original complete source.
    context: Arc<DecorContext>,
    _origin: native_application_abi::SharedReference,
}
struct MainLegacyContextLease {
    #[allow(dead_code)] // Retains the same DecorContext until the outward Reference is released.
    context: Arc<DecorContext>,
    _window_pin: Arc<dyn std::any::Any + Send + Sync>,
    _origin: native_application_abi::SharedReference,
}
enum LegacyContextReference {
    Original { _lease: LegacyContextLease },
    MainBound { _lease: ContextSupported<MainLegacyContextLease> },
}
fn legacy_reference(value: LegacyContextReference) -> native_application_abi::SharedReference {
    unsafe { native_application_abi::SharedReference::from_owned(
        native_application_abi::Reference::from_raw_parts(Arc::into_raw(Arc::new(value)).cast(),
            retain_context, release_context),
    ) }
}
// These operations accompany View.getContext's actual returned DecorContext object.
// API: M:android.view.View#getContext()
unsafe extern "C" fn retain_context(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<LegacyContextReference>());
}
// API: M:android.view.View#getContext()
unsafe extern "C" fn release_context(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<LegacyContextReference>()));
}

// The API owns this whole paired value. Resident DecorContext caches only its
// weak complete binding; neither a naked value Arc nor a fence is published.
struct ContextLease {
    context: Arc<DecorContext>,
    origin_context: Arc<dyn WindowContext>,
    _window_pin: Arc<dyn std::any::Any + Send + Sync>,
    // Last: wrapper and its actual origin facet retire before the same typed
    // origin's complete component/code support and foreign release RETURN.
    _origin: ContextSupport,
}
impl crate::native_view_configuration::ConfigurationContext for DecorContext {
    unsafe fn assert_configuration_context(&self, method: &str) -> Result<(), CallbackFailure> {
        crate::native_strictmode_runtime::NativeStrictMode::assert_configuration_context(method,
            || self.is_configuration_context(), || {
                // No synthetic Activity identity substitutes the original DecorContext.
                Err(unpaired("DecorContext Object.toString bad-context diagnostic"))
            })
    }
    unsafe fn configuration_resources(&self) -> Result<Resources, CallbackFailure> {
        self.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn configuration_display_id(&self) -> Result<i32, CallbackFailure> {
        self.wrapper.display_id()
    }
}


impl ViewContext for DecorContext {
    unsafe fn start_activity(&self, intent: &native_application_abi::Reference)
        -> Result<(), crate::native_activity::StartActivityError> {
        unsafe { self.wrapper.start_activity(intent) }
    }

    fn capture_context_owner(&self) -> Result<Option<crate::native_view::ContextOwnerPayloadPin>,
        native_application_abi::fields::PayloadCaptureStatus> {
        // Never reacquire an Actor here. Its partial pin is already in Core's
        // physical capture record before this independent Window promotion.
        self.phone_binding().as_ref()
            .ok_or(native_application_abi::fields::PayloadCaptureStatus::Unpaired)?
            .capture().map(Some)
    }
    fn capture_context_payload(&self) -> Result<crate::native_view::ContextPayloadPin,
        native_application_abi::fields::PayloadCaptureStatus> {
        use native_application_abi::fields::PayloadCaptureStatus;
        let origin_context = self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .context.upgrade().ok_or(PayloadCaptureStatus::RequiredContextRetired)?;
        // Pure physical capture only: no Fields, complete support, CF or APP call.
        let origin = ViewContext::capture_context_payload(origin_context.as_ref())?;
        let context = self.this.upgrade().ok_or(PayloadCaptureStatus::RequiredContextRetired)?;
        Ok(unsafe { crate::native_view::ContextPayloadPin::with_origin(context, &origin) })
    }
    fn context_payload_pin(&self) -> Result<Option<crate::native_view::ContextPayloadPin>, CallbackFailure> {
        let origin_context = self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .context.upgrade().ok_or_else(|| unpaired("escaped DecorContext lost its original PhoneWindow Context"))?;
        let Some(origin) = origin_context.context_payload_pin()? else { return Ok(None); };
        let context = self.this.upgrade().ok_or_else(|| unpaired("released DecorContext"))?;
        // Pin this actual Context allocation only. Its original Window and
        // Activity obligations still belong to the separate outward support.
        Ok(Some(unsafe { crate::native_view::ContextPayloadPin::with_origin(context, &origin) }))
    }
    fn context_support(&self) -> Result<Option<ContextSupport>, CallbackFailure> {
        let origin_context = self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .context.upgrade().ok_or_else(|| unpaired("escaped DecorContext lost its original PhoneWindow Context"))?;
        let Some(origin) = origin_context.context_support()? else { return Ok(None); };
        let window_pin = self.retained_window_payload()?;
        let context = self.this.upgrade().ok_or_else(|| unpaired("released DecorContext"))?;
        let cached = self.support.lock().unwrap_or_else(|error| error.into_inner())
            .as_ref().and_then(ContextSupportBinding::rooted);
        let value = match cached {
            Some(value) if Arc::ptr_eq(&value.context, &context)
                && std::ptr::eq(Arc::as_ptr(&value.origin_context) as *const (), Arc::as_ptr(&origin_context) as *const ())
                && std::ptr::eq(Arc::as_ptr(&value._window_pin) as *const (), Arc::as_ptr(&window_pin) as *const ())
                && value._origin.component_identity() == origin.component_identity() => value,
            cached => {
                drop(cached);
                let value = origin.pair_outward(ContextLease { context: context.clone(),
                    origin_context, _window_pin: window_pin, _origin: origin.clone() });
                let old = self.support.lock().unwrap_or_else(|error| error.into_inner())
                    .replace(value.inward_binding());
                drop(old);
                value
            },
        };
        // Reuse only a complete carrier for the same actual Context/component.
        // Its exact typed origin, rather than a current-Application lookup,
        // supplies both canonical Context support and the original MAIN fence.
        let origin = value._origin.clone();
        let payload = unsafe { crate::native_view::ContextPayloadPin::with_origin(context, &origin.payload_pin()) };
        Ok(Some(unsafe { origin.with_context(payload, value.into_reference()) }))
    }
    fn audio_manager(&self) -> Result<Option<Arc<dyn crate::native_audio_manager_client::AudioManagerForView>>, CallbackFailure> {
        self.wrapper.audio_manager()
    }
    fn sensor_manager(&self,create:&crate::native_sensor_manager_reference::SensorManagerFactory)
        ->Result<Option<crate::native_sensor_manager_reference::SensorManagerReference>,CallbackFailure>{
        let context=self.fields.lock().unwrap_or_else(|error|error.into_inner()).context.upgrade();
        match context{Some(context)=>context.view_context()?.sensor_manager(create),None=>self.wrapper.sensor_manager(create)}
    }
    fn user_id(&self)->Result<i32,CallbackFailure>{self.wrapper.user_id()}
fn window_manager_reference(&self)->Result<Option<native_application_abi::Reference>,CallbackFailure>{
        let window=self.fields.lock().unwrap_or_else(|error|error.into_inner()).window.upgrade()
            .ok_or_else(||unpaired("released original DecorContext PhoneWindow"))?;
window.reference(None)?.window_manager().map(|manager|manager.map(|manager|unsafe{manager.sdk_reference()}))
    }
    fn display(&self)->Result<Option<native_display_client::Display>,CallbackFailure>{self.wrapper.display()}
    fn display_no_verify(&self)->Result<Option<native_display_client::Display>,CallbackFailure>{self.wrapper.display_no_verify()}
    fn search_manager(&self)->Result<Option<::native_search_manager_client::SearchManager>,CallbackFailure>{
        self.wrapper.search_manager()
    }
    fn app_widget_manager(&self)->Result<Option<::native_context_sdk_abi::AppWidgetManagerHandle>,CallbackFailure>{
        self.wrapper.app_widget_manager()
    }
    fn autofill_manager(&self)
        -> Result<Option<crate::native_autofill_manager_reference::AutofillManagerReference>, CallbackFailure> {
        self.wrapper.autofill_manager()
    }
    fn text_classification_settings(&self)
        -> Result<Arc<crate::native_text_classification_constants::TextClassificationConstants>, CallbackFailure> {
        self.wrapper.text_classification_settings()
    }
    unsafe fn layout_inflater_reference(&self)
        -> Result<native_application_abi::Reference, CallbackFailure> {
        let context = self.fields.lock().unwrap_or_else(|error| error.into_inner()).context.upgrade();
        let inflater = if let Some(context) = context {
            context.layout_inflater()?
        } else {
            let same: Arc<dyn ViewContext> = self.this.upgrade()
                .ok_or_else(|| unpaired("released DecorContext"))?;
            self.wrapper.layout_inflater_for_context_cache(same)?
        };
        inflater.reference().map(|value| value.as_reference())
    }
    unsafe fn wallpaper_manager(&self)
        ->Result<Option<native_wallpaper_manager_client::ContextWallpaperManager>,CallbackFailure>{
        let context=self.fields.lock().unwrap_or_else(|error|error.into_inner()).context.upgrade();
        match context{Some(context)=>context.view_context()?.wallpaper_manager(),
            None=>self.wrapper.wallpaper_manager()}
    }
    fn content_resolver(&self) -> Result<native_application_abi::ContentResolver, CallbackFailure> {
        self.wrapper.content_resolver()
    }
    fn back_activity_info(&self) -> Result<Option<Option<(bool, bool)>>, CallbackFailure> {
        // Checker unwraps this wrapper's actual display/configuration base, not mContext.
        self.wrapper.back_activity_info()
    }
    fn application_predictive_back_enabled(&self) -> Result<bool, CallbackFailure> {
        self.wrapper.application_predictive_back_enabled()
    }
    fn op_package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> { self.wrapper.op_package_name() }
    fn next_autofill_id(&self) -> Result<i32, CallbackFailure> { self.wrapper.next_autofill_id() }
    fn update_display(&self, display_id: i32) -> Result<(), CallbackFailure> {
        self.wrapper.update_display(display_id)
    }
    fn main_thread_handler(&self) -> Result<Option<native_handler_runtime::Handler>, CallbackFailure> {
        self.wrapper.main_thread_handler()
    }
    fn package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        Ok(Some(self.wrapper.package_name()?.to_utf16_vec()))
    }
    fn package_manager(&self)
        -> Result<Option<native_package_manager_reference::PackageManagerReference>, CallbackFailure> {
        // DecorContext does not override ContextWrapper.getPackageManager.
        self.wrapper.package_manager_typed_reference()
    }
    fn application_package_manager(&self)
        -> Result<Option<crate::native_context_impl::NativeContextPackageManager>, CallbackFailure> {
        self.wrapper.application_package_manager()
    }
    fn base_package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        // DecorContext inherits this getter from ContextWrapper's actual display base.
        self.wrapper.base_package_name()
    }
    fn input_method_manager(&self)
        -> Result<Option<crate::native_input_method_manager_reference::InputMethodManagerReference>, CallbackFailure> {
        let context = self.fields.lock().unwrap_or_else(|error| error.into_inner()).context.upgrade();
        match context {
            Some(context) => context.view_context()?.input_method_manager(),
            None => self.wrapper.input_method_manager(),
        }
    }
    /// Same original Context's IMM, without another service or state owner.
    fn input_method_manager_sdk(&self) -> Result<Option<native_input_method_manager_client::InputMethodManager>, CallbackFailure>{
        let context = self.fields.lock().unwrap_or_else(|error| error.into_inner()).context.upgrade();
        match context {
            Some(context) => context.view_context()?.input_method_manager_sdk(),
            None => self.wrapper.input_method_manager_sdk(),
        }
    }

    fn accessibility_constructor_context(&self)
        -> Result<Arc<dyn native_accessibility_manager_client::ConstructorContext + Send + Sync>, CallbackFailure> {
        let context = self.fields.lock().unwrap_or_else(|error| error.into_inner()).context.upgrade();
        match context {
            Some(context) => context.accessibility_constructor_context(),
            None => self.wrapper.accessibility_constructor_context(),
        }
    }
    fn is_configuration_context(&self) -> Result<bool, CallbackFailure> {
        DecorContext::is_configuration_context(self)
    }
    fn default_theme_resource(&self, resource: u32) -> Result<u32, CallbackFailure> {
        self.wrapper.default_theme_resource(resource)
    }
    unsafe fn wrap_theme(self: Arc<Self>, resource: u32)
        -> Result<Arc<dyn ViewContext>, CallbackFailure> {
        crate::native_context_theme_wrapper::InflationThemeContext::new(self, resource)
            .map(|context| context as Arc<dyn ViewContext>)
    }
    unsafe fn assert_layout_inflater_context(&self) -> Result<(), CallbackFailure> {
        crate::native_strictmode_runtime::NativeStrictMode::assert_configuration_context("LayoutInflater",
            || self.is_configuration_context(), || {
                Err(unpaired("DecorContext Object.toString bad-context diagnostic"))
            })
    }
    fn retained_context(&self) -> Result<native_application_abi::SharedReference, CallbackFailure> {
        if let Some(support) = self.context_support()? { return Ok(support.shared_reference()); }
        self.retained_legacy_context()
    }
    unsafe fn view_resources(&self) -> Result<Option<Resources>, CallbackFailure> { self.resources() }
    unsafe fn view_theme(&self) -> Result<Option<Theme>, CallbackFailure> { self.theme() }
    fn application_target_sdk(&self) -> Result<i32, CallbackFailure> {
        self.wrapper.application_target_sdk()
    }
    fn application_flags(&self) -> Result<u32, CallbackFailure> { self.wrapper.application_flags() }
    fn is_restricted(&self) -> Result<bool, CallbackFailure> { self.wrapper.is_restricted() }
    fn can_load_unsafe_resources(&self) -> Result<bool, CallbackFailure> {
        self.wrapper.can_load_unsafe_resources()
    }
    fn autofill_compatibility_enabled(&self) -> Result<bool, CallbackFailure> {
        let context = self.fields.lock().unwrap_or_else(|error| error.into_inner()).context.upgrade();
        context.map_or(Ok(false), |context| context.autofill_compatibility_enabled())
    }
    fn content_capture_options(&self)
        -> Result<Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>, CallbackFailure> {
        let context = self.fields.lock().unwrap_or_else(|error| error.into_inner()).context.upgrade();
        context.map_or(Ok(None), |context| context.content_capture_options())
    }
    unsafe fn accessibility_enabled(&self) -> Result<bool, CallbackFailure> {
        // DecorContext forwards non-window services to the same live Activity Context.
        // The singleton's constructor resource reads still invoke this receiver, updating
        // DecorContext.mResources at each original virtual getResources call.
        let context = self.fields.lock().unwrap_or_else(|error| error.into_inner()).context.upgrade();
        let base = match context {
            Some(context) => context.accessibility_constructor_context()?,
            None => self.wrapper.accessibility_constructor_context()?,
        };
        crate::native_view::context_accessibility_enabled(self, base)
    }
}

fn unpaired(part: &'static str) -> CallbackFailure { CallbackFailure::new(Unpaired(part)) }
#[derive(Debug)]
struct Unpaired(&'static str);
impl std::fmt::Display for Unpaired {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "original DecorContext receiver is unpaired: {}", self.0)
    }
}
impl std::error::Error for Unpaired {}
