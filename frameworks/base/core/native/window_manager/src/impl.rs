// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! WindowManagerImpl's per-Context/parent-window construction state, not WMS authority.
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::SpIBinder;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_view_root_impl::ActivityConfigCallbackReference;
use std::any::Any;
use std::sync::{Arc, Weak};

/// Same-product Context identity. The concrete allocating Context implements this facet;
/// no Context state, service lookup or configuration is copied into WindowManagerImpl.
pub trait WindowManagerContext: Any + Send + Sync {
    /// Actual outer object root for a resident inward Context facet. An
    /// ordinary Context allocation is already retained by this same Arc.
    fn object_reference(&self) -> Result<Option<Reference>, CallbackFailure> { Ok(None) }
    /// Enter the ORIGINAL ResourcesManager object monitor, get this Context's
    /// same Resources/current Configuration, and execute the supplied field
    /// reader before leaving that monitor. No configuration authority or
    /// replacement resources are owned by this facet.
    fn with_metrics_configuration(&self,
        read: &mut dyn FnMut(&crate::native_configuration::ConfigurationReference) -> MetricsConfiguration)
        -> Result<MetricsConfiguration, CallbackFailure>;
    /// Context.getToken's original activity-token-first/window-token-second
    /// query, after the ResourcesManager monitor has been released.
    fn metrics_token(&self) -> Result<Option<SpIBinder>, CallbackFailure>;
    /// Context.getDisplayId evaluated only when the captured Insets supplier runs.
    fn metrics_display_id(&self) -> Result<i32, CallbackFailure>;
    /// A facet of this exact Context stored in WindowManagerImpl, not its outer
    /// Activity or the View argument's independently themed Context. The real
    /// Root retains the returned same Context/component/image before callbacks.
    fn root_view_context(self: Arc<Self>)
        -> Result<Arc<dyn crate::native_view::ViewContext>, CallbackFailure>;
    /// Original Context.getDisplayNoVerify result at addView's actual call point.
    fn display_no_verify(&self) -> Result<Option<native_display_client::Display>, CallbackFailure>;
    /// Original Context.getUserId, read after getDisplayNoVerify.
    fn user_id(&self) -> i32;
    /// Actual WindowProvider interface, absent on ContextImpl. Unknown Context classes
    /// cannot acquire an implementation by pretending to be ordinary ContextImpl.
    fn window_provider(&self) -> Option<&dyn WindowProviderTypeCheck>;
}

/// Required type assertion for an actual WindowProvider Context. No default supplies
/// success for that distinct, still-unpaired producer; ordinary ContextImpl returns null
/// before this original WindowManagerImpl.assertWindowContextTypeMatches branch.
pub trait WindowProviderTypeCheck {
    /// Executes the original same-Context type/option reads, exception construction and
    /// StrictMode reporting, rather than delegating Window authority or copying Context.
    fn assert_window_type_matches(&self, window_type: i32) -> Result<(), CallbackFailure>;
}

/// The same original parent Window port consumed by shared WMG.addView.
pub use crate::native_window_manager_global::ParentWindow;

struct WindowMetricsController;

/// The selected fields read by WindowMetricsController under the original
/// ResourcesManager object monitor. bounds retains the original final
/// WindowConfiguration.mBounds member, not an early value snapshot or a query
/// for a later Resources Configuration.
pub struct MetricsConfiguration {
    bounds: crate::native_configuration::ConfigurationBoundsReference,
    density: f32,
    screen_round: bool,
    windowing_mode: i32,
}

impl WindowMetricsController {
    fn metrics(context: Arc<dyn WindowManagerContext>, maximum: bool,
        context_reference: Option<native_application_abi::SharedReference>) -> Result<WindowMetrics, CallbackFailure> {
        let inputs = context.with_metrics_configuration(&mut |configuration| {
            // All four original getters execute while the same object
            // monitor is held. The private field guard only covers reads.
            configuration.with_fields_mut(|fields| MetricsConfiguration {
                bounds: if maximum { configuration.window_max_bounds_reference() }
                    else { configuration.window_bounds_reference() },
                density: fields.density_dpi as f32 * (1.0_f32 / 160.0_f32),
                screen_round: fields.screen_layout & 0x300 == 0x200,
                windowing_mode: fields.window.windowing_mode,
            })
        })?;
        let token = context.metrics_token()?;
        // Original new Rect(bounds) occurs after Context.getToken. The result
        // owns its new mutable Rect; the original lazy supplier remains lazy.
        let bounds_copy = inputs.bounds.copy_value();
        Ok(WindowMetrics {
            bounds: Arc::new(std::sync::Mutex::new(bounds_copy)),
            density: inputs.density,
            window_insets: std::sync::Mutex::new(None),
            identity: None,
            lazy_insets: Some(LazyMetricsInsets { context, bounds: inputs.bounds,
                token, screen_round: inputs.screen_round, windowing_mode: inputs.windowing_mode,
                context_reference }),
        })
    }

    fn possible_metrics(display_id: i32) -> Result<Vec<Reference>, CallbackFailure> {
        let service = window_service()?;
        let infos = service.possible_display_info(display_id).map_err(rethrow_remote)?;
        // Original HashSet construction follows the remote query and precedes iteration.
        let mut metrics = native_core_oj::native_hash_set::resident_identity::ResidentIdentitySet::new();
        let infos = infos.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        for info in &infos {
            let info = info.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let bounds = crate::native_rect::Rect { left: 0, top: 0,
                right: info.logical_width, bottom: info.logical_height };
            let rotated = info.rotation == 1 || info.rotation == 3;
            let natural = crate::native_rect::Rect { left: 0, top: 0,
                right: if rotated { info.logical_height } else { info.logical_width },
                bottom: if rotated { info.logical_width } else { info.logical_height } };
            let insets = server_insets(info.display_id, None, natural, info.flags & 16 != 0, 1)?;
            let mut builder = crate::native_window_insets::builder::Builder::from_window_insets(&insets);
            builder.set_rounded_corners(info.rounded_corners.clone());
            builder.set_display_cutout(info.cutout.as_ref().map(|cutout| cutout.0.clone()));
            let insets = Arc::new(builder.build());
            let value = WindowMetrics::eager(bounds, insets,
                info.logical_density_dpi as f32 * (1.0_f32 / 160.0_f32));
            let reference = value.api_reference();
            let (token, hash) = value.identity.expect("eager constructor identity");
            // This profile admits only this final class's permanent Frame operations.
            unsafe { metrics.add(&reference, token.as_raw(), hash) }?;
        }
        metrics.retained_values()
    }
}

fn rethrow_remote(failure: CallbackFailure) -> CallbackFailure {
    if native_binder_death::is_remote_callback_failure(&failure) {
        native_binder_failure_sdk::rethrow_callback_failure_from_system_server(failure)
    } else { failure }
}
fn window_service() -> Result<Arc<crate::native_window_manager_global::Service>, CallbackFailure> {
    crate::native_window_manager_global::get_window_manager_service_platform()
        .map_err(|failure| match failure {
            crate::native_window_manager_global_client::Error::Binder(status) =>
                native_binder_failure_sdk::status_to_callback_failure(status),
            crate::native_window_manager_global_client::Error::Animation(failure) => failure,
        })?.ok_or_else(native_throwable_sdk::null_pointer_failure)
}
fn server_insets(display: i32, token: Option<&SpIBinder>, bounds: crate::native_rect::Rect,
    screen_round: bool, windowing_mode: i32)
    -> Result<Arc<crate::native_window_insets::WindowInsets>, CallbackFailure> {
    let mut state = crate::native_insets_state::InsetsState::new();
    let always_consume = window_service()?.get_window_insets(display, token, &mut state)
        .map_err(rethrow_remote)?;
    let scale = crate::native_default_compatibility_info_client::override_inverted_scale();
    if scale != 1.0 { state.scale(scale)?; }
    Ok(Arc::new(state.calculate_window_insets(bounds, None,
        crate::native_insets_state::WindowInsetsCalculation {
            is_screen_round: screen_round, always_consume_system_bars: always_consume,
            legacy_soft_input_mode: 0x30, legacy_window_flags: 0, legacy_system_ui_flags: 0,
            window_type: -1, windowing_mode }, None)?))
}

struct LazyMetricsInsets {
    // Construction does not execute getDisplayId, WMG or WMS. Bounds-only
    // CanvasEngine consumers therefore continue to leave this supplier lazy.
    context: Arc<dyn WindowManagerContext>,
    bounds: crate::native_configuration::ConfigurationBoundsReference,
    token: Option<SpIBinder>,
    screen_round: bool,
    windowing_mode: i32,
    // Last: the supplier's concrete Context class root survives retirement of
    // all resident facets. Its mere storage never evaluates lazy insets.
    #[allow(dead_code)]
    context_reference: Option<native_application_abi::SharedReference>,
}

/// Original WindowMetrics with its constructor-created bounds and lazy supplier.
pub struct WindowMetrics {
    bounds: Arc<std::sync::Mutex<crate::native_rect::Rect>>,
    density: f32,
    window_insets: std::sync::Mutex<Option<Arc<crate::native_window_insets::WindowInsets>>>,
    lazy_insets: Option<LazyMetricsInsets>,
    // Only eager Set members need constructor-issued Object identity/default hash.
    // The token is not the identityHashCode and never derived from an SDK envelope.
    identity: Option<(native_handler_runtime::ObjectToken, i32)>,
}
impl WindowMetrics {
    fn eager(bounds: crate::native_rect::Rect, insets: Arc<crate::native_window_insets::WindowInsets>, density: f32) -> Arc<Self> {
        Arc::new_cyclic(|allocation| Self { bounds: Arc::new(std::sync::Mutex::new(bounds)),
            density, window_insets: std::sync::Mutex::new(Some(insets)), lazy_insets: None,
            identity: Some((native_handler_runtime::ObjectToken::new(),
                (allocation.as_ptr() as usize as u32 & 0x7fff_ffff) as i32)) })
    }
    /// A same-allocation permanent Frame reference, not another metrics object.
    pub fn api_reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_raw_parts(Arc::into_raw(self.clone()).cast(), retain_metrics, release_metrics) }
    }
    /// Original toString reads the nullable cached field without evaluating its supplier.
    pub fn diagnostic_text(&self) -> Result<Vec<u16>, CallbackFailure> {
        let bounds = self.bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner).to_string_native();
        let insets = self.window_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let mut text = format!("WindowMetrics:{{bounds={bounds}, windowInsets=").to_utf16_vec();
        text.extend(match insets { Some(insets) => insets.diagnostic_text()?, None => "null".to_utf16_vec() });
        text.extend(format!(", density={}}}", native_float_client::to_string(self.density)).encode_utf16());
        Ok(text)
    }
    /// SAME constructor-created mutable Rect, not a new rectangle per getter.
    pub fn bounds(&self) -> Arc<std::sync::Mutex<crate::native_rect::Rect>> { self.bounds.clone() }
    /// Original constructor density value; no new display/property query.
    pub fn density(&self) -> f32 { self.density }
    /// Original lazy getWindowInsets. No lock spans the supplier/WMS call;
    /// failed evaluation leaves null and simultaneous first evaluations are not
    /// merged into a different initialization protocol.
    pub fn window_insets(&self) -> Result<Arc<crate::native_window_insets::WindowInsets>, CallbackFailure> {
        if let Some(value) = self.window_insets.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone() { return Ok(value); }
        let inputs = self.lazy_insets.as_ref().expect("eager metrics has nonnull insets");
        let display = inputs.context.metrics_display_id()?;
        let value = server_insets(display, inputs.token.as_ref(), inputs.bounds.copy_value(),
            inputs.screen_round, inputs.windowing_mode)?;
        *self.window_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(value.clone());
        Ok(value)
    }
}
// API: C:android.view.WindowMetrics#<init>(android.graphics.Rect,android.view.WindowInsets,float)
unsafe extern "C" fn retain_metrics(data: *const std::ffi::c_void) { Arc::increment_strong_count(data.cast::<WindowMetrics>()); }
// API: C:android.view.WindowMetrics#<init>(android.graphics.Rect,android.view.WindowInsets,float)
unsafe extern "C" fn release_metrics(data: *const std::ffi::c_void) { drop(Arc::from_raw(data.cast::<WindowMetrics>())); }

/// Original WindowManagerImpl. The global operations remain the existing shared
/// WindowManagerGlobal owner; creating this local object does not query its Binder service.
#[repr(transparent)]
pub struct WindowManagerImpl {
    storage: std::mem::ManuallyDrop<WindowManagerImplData>,
}

// Keep the original fields in one owner-local destructor. Arc consumers only
// retire this transparent holder; no extra allocation or lifetime edge is added.
#[doc(hidden)]
pub struct WindowManagerImplData {
    global: Arc<crate::native_window_manager_global_registry::WindowManagerGlobal>,
    context: Weak<dyn WindowManagerContext>,
    parent_window: Option<Weak<dyn ParentWindow>>,
    window_context_token: Option<SpIBinder>,
    #[allow(dead_code)] // Original addView/default-token caller remains unpaired.
    default_token: std::sync::Mutex<Option<SpIBinder>>,
    #[allow(dead_code)] // Original FPS registration/dispatch is outside this selected constructor.
    fps_listener_proxies: std::sync::Mutex<Vec<Arc<dyn Any + Send + Sync>>>,
}

impl std::ops::Deref for WindowManagerImpl {
    type Target = WindowManagerImplData;
    #[inline(always)]
    fn deref(&self) -> &WindowManagerImplData { &self.storage }
}
impl std::ops::DerefMut for WindowManagerImpl {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut WindowManagerImplData { &mut self.storage }
}
impl Drop for WindowManagerImpl {
    #[inline(never)]
    fn drop(&mut self) {
        // Initialized once at construction and retired exactly once here.
        unsafe { std::mem::ManuallyDrop::drop(&mut self.storage) }
    }
}
impl WindowManagerImpl {
    /// Same-manager inward projection for ActivityClientRecord's pending removal.
    /// The caller retains the outward SDK object across the original active operation;
    /// this Arc contains only the existing inward Context/parent-window edges.
    /// # Safety
    /// `reference` is a valid live WindowManager SDK result. The owner-issued
    /// class is checked before its storage is read.
    pub unsafe fn from_sdk_reference(reference: &Reference)
        -> Result<Arc<Self>, CallbackFailure> {
        Ok(WindowManagerReference::from_sdk_reference(reference)?.owner())
    }

    /// Original constructor's retained Context and optional window-context token.
    pub fn new(context: &Arc<dyn WindowManagerContext>, token: Option<SpIBinder>) -> Arc<Self> {
        let global = crate::native_window_manager_global_registry::WindowManagerGlobal::get_instance();
        Arc::new(Self { storage: std::mem::ManuallyDrop::new(WindowManagerImplData { global, context: Arc::downgrade(context), parent_window: None,
            window_context_token: token, default_token: std::sync::Mutex::new(None),
            fps_listener_proxies: std::sync::Mutex::new(Vec::new()) }), })
    }

    /// createLocalWindowManager keeps this exact Context/token, assigning only parentWindow.
    /// The Window's outward lease roots that parent; its internal back-edge is weak.
    pub fn create_local_window_manager(&self, parent_window: Weak<dyn ParentWindow>)
        -> Arc<Self> {
        let global = crate::native_window_manager_global_registry::WindowManagerGlobal::get_instance();
        Arc::new(Self { storage: std::mem::ManuallyDrop::new(WindowManagerImplData { global, context: self.context.clone(), parent_window: Some(parent_window),
            window_context_token: self.window_context_token.clone(),
            default_token: std::sync::Mutex::new(None),
            fps_listener_proxies: std::sync::Mutex::new(Vec::new()) }), })
    }

    /// Borrows original Context identity for the same WindowManagerGlobal consumer.
    pub fn context(&self) -> Option<Arc<dyn WindowManagerContext>> { self.context.upgrade() }
    /// Internal parent edge. An outward parent is borrowed from WindowManagerReference,
    /// which also retains its Context and the main window's whole Activity record.
    pub fn parent_window_binding(&self) -> Option<Weak<dyn ParentWindow>> {
        self.parent_window.clone()
    }
    /// The original nullable token supplied by its allocating Context.
    pub fn window_context_token(&self) -> Option<&SpIBinder> {
        self.window_context_token.as_ref()
    }

    /// Original outward manager reference retains Context and parent Window together.
    /// A cached local manager never owns these GC back-edges strongly by itself.
    pub fn reference(self: &Arc<Self>, activity_config_callback: Option<ActivityConfigCallbackReference>)
        -> Result<WindowManagerReference, CallbackFailure> {
        let context = self.context.upgrade()
            .ok_or_else(|| CallbackFailure::new(ReleasedManagerRoot("Context")))?;
        self.rooted_reference(context, activity_config_callback)
    }

    /// The original ContextImpl cache can outlive an individual handle to that
    /// Context. Its lookup supplies the same Context's currently retained handle.
    pub(crate) fn reference_from_context_service(self: &Arc<Self>, context: Arc<dyn WindowManagerContext>)
        -> Result<WindowManagerReference, CallbackFailure> {
        self.rooted_reference(context, None)
    }

    fn rooted_reference(self: &Arc<Self>, context: Arc<dyn WindowManagerContext>,
        activity_config_callback: Option<ActivityConfigCallbackReference>)
        -> Result<WindowManagerReference, CallbackFailure> {
        let context_reference = context.object_reference()?.map(|reference| unsafe {
            native_application_abi::SharedReference::from_owned(reference)
        });
        let (parent, parent_context) = match &self.parent_window {
            Some(parent) => {
                let parent = parent.upgrade()
                    .ok_or_else(|| CallbackFailure::new(ReleasedManagerRoot("parent Window")))?;
                let reference = parent.context_reference()?
                    .ok_or_else(|| CallbackFailure::new(ReleasedManagerRoot("parent Window Context")))?;
                (Some(parent), Some(unsafe {
                    native_application_abi::SharedReference::from_owned(reference)
                }))
            }
            None => (None, None),
        };
        Ok(WindowManagerReference {
            manager: self.clone(), context, parent, parent_context, activity_config_callback,
            context_reference,
        })
    }
}

#[derive(Debug)]
struct ReleasedManagerRoot(&'static str);
impl std::fmt::Display for ReleasedManagerRoot {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "WindowManager lost its original {} lease", self.0)
    }
}
impl std::error::Error for ReleasedManagerRoot {}

/// Rooted same-object manager, not a second WindowManager or a duplicated Context.
#[derive(Clone)]
pub struct WindowManagerReference {
    manager: Arc<WindowManagerImpl>,
    context: Arc<dyn WindowManagerContext>,
    parent: Option<Arc<dyn ParentWindow>>,
    #[allow(dead_code)] // Root-only member: release after the same parent Window lease.
    parent_context: Option<native_application_abi::SharedReference>,
    // Kept only by the outward reference, never by ContextImpl's cached manager instance.
    activity_config_callback: Option<ActivityConfigCallbackReference>,
    // Last: any resident trait/parent/foreign fields retire before the original
    // Context class object's final release returns.
    #[allow(dead_code)]
    context_reference: Option<native_application_abi::SharedReference>,
}
impl WindowManagerReference {
    /// Project the original SDK lease as this SAME outward manager, preserving
    /// its actual Context, parent and ActivityConfigCallback roots.
    /// # Safety
    /// `reference` keeps the owner-issued SDK lease live through the clone.
    pub unsafe fn from_sdk_reference(reference: &Reference) -> Result<Self, CallbackFailure> {
        if !reference.has_class(SDK_REFERENCE_REFERENCE_CLASS.identity()) {
            return Err(CallbackFailure::new(InvalidManagerReference));
        }
        let sdk = unsafe { &*reference.as_ptr().cast::<Self>() };
        Ok(sdk.clone())
    }
    /// Original WindowManagerImpl.getCurrentWindowMetrics on this rooted Context.
    pub fn current_window_metrics(&self) -> Result<WindowMetrics, CallbackFailure> {
        WindowMetricsController::metrics(self.context.clone(), false, self.context_reference.clone())
    }
    /// Original getMaximumWindowMetrics on this same Context/controller.
    pub fn maximum_window_metrics(&self) -> Result<WindowMetrics, CallbackFailure> {
        WindowMetricsController::metrics(self.context.clone(), true, self.context_reference.clone())
    }
    /// Same controller's eager possible-display metrics, in the original HashSet bucket order.
    pub fn possible_maximum_window_metrics(&self, display_id: i32) -> Result<Vec<Reference>, CallbackFailure> {
        WindowMetricsController::possible_metrics(display_id)
    }
    fn apply_tokens(&self,
        attributes: &crate::native_window_manager_layout_params::WindowAttributesReference)
        -> Result<(), CallbackFailure> {
        let params = attributes.attributes();
        if let Some(provider) = self.context.window_provider() {
            provider.assert_window_type_matches(
                params.window_type.load(std::sync::atomic::Ordering::Relaxed))?;
        }
        let default = self.manager.default_token.lock()
            .unwrap_or_else(|error| error.into_inner()).clone();
        if default.is_some() && self.parent.is_none() {
            let mut token = params.token.lock().unwrap_or_else(|error| error.into_inner());
            if token.is_none() { *token = default; }
        }
        let old = std::mem::replace(&mut *params.window_context_token.lock()
            .unwrap_or_else(|error| error.into_inner()), self.manager.window_context_token.clone());
        drop(old);
        Ok(())
    }

    /// Original addView uses this same Context/parent and the shared WMG owner.
    /// # Safety
    /// Call on the View's prepared Looper. Retain the original View, parent Window and component.
    pub unsafe fn add_view(&self, view: Option<&crate::native_view::ViewReference>,
        attributes: &crate::native_window_manager_layout_params::WindowAttributesReference)
        -> Result<(), CallbackFailure> {
        self.add_view_with_component(view, attributes, None)
    }

    /// Same addView with the attached window's issued callback lifetime.
    /// # Safety
    /// The supplied component is this View's original window callback on its Looper.
    pub(crate) unsafe fn add_view_with_component(&self, view: Option<&crate::native_view::ViewReference>,
        attributes: &crate::native_window_manager_layout_params::WindowAttributesReference,
        component: Option<native_application_abi::SourceLease>) -> Result<(), CallbackFailure> {
        self.apply_tokens(attributes)?;
        let display = self.context.display_no_verify()?;
        let user_id = self.context.user_id();
        crate::native_window_manager_global_views::add_view(&self.manager.global,
            view, attributes, display.as_ref(), self.parent.as_deref(), user_id, component)
    }

    /// Original token mutation precedes the shared owner's updateViewLayout lookup.
    /// # Safety
    /// Call on the View's Looper with the same View and complete component source.
    pub unsafe fn update_view_layout(&self, view: &crate::native_view::ViewReference,
        attributes: Option<&crate::native_window_manager_layout_params::WindowAttributesReference>)
        -> Result<(), CallbackFailure> {
        let attributes = attributes.ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
            &"Params must be WindowManager.LayoutParams".to_utf16_vec())))?;
        self.apply_tokens(attributes)?;
        self.manager.global.update_view_layout(view, attributes)
    }

    /// Same shared owner removes the actual View; this manager owns no Root table.
    /// # Safety
    /// Call on the View's Looper with the same View and complete component source.
    pub unsafe fn remove_view_immediate(&self, view: &crate::native_view::ViewReference)
        -> Result<(), CallbackFailure> {
        self.manager.global.remove_view(view, true)
    }

    /// Original non-immediate WindowManager.removeView on the same window owner.
    pub(crate) unsafe fn remove_view(&self, view: &crate::native_view::ViewReference)
        -> Result<(), CallbackFailure> {
        self.manager.global.remove_view(view, false)
    }

    /// One escaping reference to this same WindowManager, rooting its Context,
    /// parent Window and ActivityConfigCallback record. Its operations keep the
    /// original ViewRoot and callback thread checks.
    /// # Safety
    /// The caller keeps this same manager and its original owners live through issuance.
    pub unsafe fn sdk_reference(&self) -> Reference {
        let lease = Arc::new(self.clone());
        unsafe { Reference::from_class_parts( Arc::into_raw(lease).cast(),
            retain_sdk_reference, release_sdk_reference, SDK_REFERENCE_REFERENCE_CLASS.identity()) }
    }

    /// Borrows the same actual manager while this whole outward lease remains live.
    pub fn manager(&self) -> &WindowManagerImpl { &self.manager }
    /// Same-platform constructor consumer retains this exact cached/local manager.
    /// It does not construct another manager or expose a foreign Rust layout to an APP.
    pub fn owner(&self) -> Arc<WindowManagerImpl> { self.manager.clone() }
    /// Borrows the original allocating Context, not a reconstructed facade.
    pub fn context(&self) -> &dyn WindowManagerContext { self.context.as_ref() }
    /// Borrows the nullable same parent Window retained by this outward lease.
    pub fn parent(&self) -> Option<&dyn ParentWindow> { self.parent.as_deref() }
    /// Retains this manager's original whole-record callback for an escaping reference.
    pub fn activity_config_callback(&self) -> Option<ActivityConfigCallbackReference> {
        self.activity_config_callback.clone()
    }
}

// The SDK permits WindowManager references to be transported and retired on another
// Looper. The ActivityConfigCallback owns its specific Activity's retirement policy.
const _: fn() = || {
    fn require_portable<T: Send + Sync>() {}
    require_portable::<WindowManagerReference>();
};
// API: M:android.app.Activity#getWindowManager()
unsafe extern "C" fn retain_sdk_reference(data: *const std::ffi::c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<WindowManagerReference>()) };
}
// API: M:android.app.Activity#getWindowManager()
unsafe extern "C" fn release_sdk_reference(data: *const std::ffi::c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<WindowManagerReference>()) });
}

#[derive(Debug)]
struct InvalidManagerReference;
impl std::fmt::Display for InvalidManagerReference {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("WindowManager API received a foreign or invalid SDK object")
    }
}
impl std::error::Error for InvalidManagerReference {}

static SDK_REFERENCE_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
