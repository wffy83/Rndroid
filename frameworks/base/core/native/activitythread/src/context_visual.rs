// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContextImpl's visual/token fields and the early System UI Context construction branch.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use super::{lock_unpoisoned, ContextResources, NativeApplicationContext};
use native_display_client::Display;
use native_framework_resources::PackageResourcesAssetFacts;
use crate::native_window_token_client::{WeakContextReference, WindowTokenClient, WindowTokenContext,
    WindowTokenContextKind};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
use std::sync::atomic::AtomicI32;

/// Weak ActivityThread H.CLEAN_UP_CONTEXT scheduling callback retained by one ContextImpl.
pub type Cleanup = Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>;

/// Same original IBinder argument with its allocating Native class lease.
/// WindowTokenClient's non-Binder controller/cache fields stay alive with mToken;
/// a plain Binder does not acquire a fabricated WindowTokenClient facet.
pub enum TokenContextBinder {
    /// Original plain IBinder carrier.
    Binder(binder::SpIBinder),
    /// Same original WindowTokenClient object, including its native class fields.
    WindowClient(Arc<WindowTokenClient>),
}

#[derive(Default)]
pub(super) struct VisualState {
    pub(super) identity_hash: AtomicI32,
    pub(super) display: Option<Display>,
    pub(super) device: super::context_device::DeviceContextState,
    token: Option<Arc<WindowTokenClient>>,
    // The generic ContextImpl.mToken for Activity and plain Binder token
    // contexts. Native WindowTokenClient cleanup keeps its own typed lease;
    // createTokenContext never assumes that an arbitrary IBinder has that type.
    pub(super) activity_token: Option<binder::SpIBinder>,
    pub(super) split_name: Option<String>,
    // Same native image / type-erased owning code lease / Context callbacks / Context final release.
    // The only producer is the LoadedApk image owner; Context never interprets this payload.
    pub(super) image_lease: Option<Arc<dyn std::any::Any + Send + Sync>>,
    owns_token: bool,
    pub(super) kind: i32,
    pub(super) force_display_override: bool,
    pub(super) is_configuration_based_context: bool,
    cleanup: Option<Cleanup>,
}
impl VisualState {
    pub(super) fn resource_token(&self) -> Option<binder::SpIBinder> {
        self.activity_token.clone().or_else(|| self.token.as_ref().map(|value| value.binder()))
    }

    pub(super) fn attribution_derived(&self) -> Self {
        // createContext passes mToken unchanged; only the newly created Context's original
        // mOwnsToken default is false. Keep the same token and every inherited visual fact.
        Self { display: self.display.clone(), device: self.device.inherited(),
            token: self.token.clone(), owns_token: false,
            activity_token: self.activity_token.clone(), split_name: self.split_name.clone(),
            image_lease: self.image_lease.clone(),
            kind: self.kind, force_display_override: self.force_display_override,
            is_configuration_based_context: self.is_configuration_based_context,
            cleanup: None, identity_hash: AtomicI32::new(0) }
    }

    pub(super) fn inherited(&self) -> Self {
        // ContextImpl(container, ..., token=null) copies visual properties, not mToken/ownership.
        Self { display: self.display.clone(), device: self.device.inherited(), kind: self.kind,
            force_display_override: self.force_display_override,
            is_configuration_based_context: false, token: None, owns_token: false,
            activity_token: None, split_name: None, image_lease: None, cleanup: None,
            identity_hash: AtomicI32::new(0) }
    }

    pub(super) fn resource_application_derived(&self) -> Self {
        // createApplicationContext supplies its parent's mToken to the new ContextImpl.
        // The child never owns that token; it has a fresh Resources/Context identity.
        Self { display: self.display.clone(), device: self.device.inherited(),
            token: self.token.clone(), owns_token: false,
            activity_token: self.activity_token.clone(), split_name: None,
            image_lease: None,
            kind: self.kind, force_display_override: self.force_display_override,
            is_configuration_based_context: self.is_configuration_based_context,
            cleanup: None, identity_hash: AtomicI32::new(0) }
    }
}
impl Drop for VisualState {
    fn drop(&mut self) {
        if self.owns_token {
            if let Some(token) = &self.token { token.detach_unattached(); }
        }
    }
}

impl WindowTokenContext for NativeApplicationContext {
    fn window_token_context_kind(&self) -> WindowTokenContextKind {
        // This is the actual ContextImpl allocation, even when its mContextType
        // is WINDOW_CONTEXT. It is not the separately allocated WindowContext or
        // WindowProviderService outer object used by their own constructors.
        WindowTokenContextKind::Other
    }
    fn is_input_method_service(&self) -> bool { false }
    fn display_id(&self) -> Result<i32, CallbackFailure> {
        self.get_display_id().map_err(super::context_failure::boundary)
    }
    fn update_display(&self, display_id: i32) -> Result<(), CallbackFailure> {
        NativeApplicationContext::update_display(self, display_id)
    }
    fn dispatch_configuration_changed(&self, _: &crate::native_configuration::ConfigurationReference)
        -> Result<(), CallbackFailure> {
        Err(super::context_failure::boundary(
            "actual ContextImpl has no WindowProviderService configuration callback"))
    }
    fn resource_configuration_text(&self) -> Result<Vec<u16>, CallbackFailure> {
        // The original getResources dereference remains nullable. The same
        // retained Resources reads its current Impl under that owner's lock.
        let resources = self.display_resources().map_err(super::context_failure::boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::native_display_adjustments::resources_configuration(&resources)
            .map_err(super::context_failure::boundary)?.diagnostic_text()
    }
    fn destroy(&self) -> Result<(), CallbackFailure> {
        // This existing producer targets the actual cached SystemUiContext on
        // its original ActivityThread H. WindowProviderService supplies its own
        // outer-context destroy facet instead of pretending to be this ContextImpl.
        let callback = lock_unpoisoned(&self.visual).cleanup.clone().ok_or_else(||
            super::context_failure::boundary("SystemUiContext cleanup scheduler was not installed"))?;
        callback()
    }
}

impl NativeApplicationContext {
    /// ContextImpl.createWindowContext(int, Bundle) construction over its same
    /// LoadedApk/H. The distinct WindowContext owner supplies its constructor;
    /// no Rust crate cycle or copied Context is introduced to perform that new.
    pub fn create_window_context<T, R>(&self, window_type: i32,
        options: Option<crate::native_bundle_object::BundleReference>,
        construct: impl FnOnce(Self, Arc<WindowTokenClient>, i32,
            Option<crate::native_bundle_object::BundleReference>) -> Result<(Arc<T>, R), CallbackFailure>)
        -> Result<R, CallbackFailure>
    where T: super::WindowOuterContext + 'static {
        let display = self.get_display()?;
        if display.is_none() {
            return Err(native_throwable_sdk::unsupported_operation_message(Some(
                &concat!("Please call this API with context associated with a display instance, ",
                    "such as Activity or context created via Context#createDisplayContext(Display), ",
                    "or try to invoke Context#createWindowContext(Display, int, Bundle)")
                    .to_utf16_vec())));
        }
        // Original getDisplay is evaluated again after the preceding null check.
        let display = self.get_display()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.create_window_context_internal(display, window_type, options, construct)
    }

    /// Original explicit-Display overload: validate its argument before creating
    /// the WindowTokenClient or querying the ActivityThread's H.
    pub fn create_window_context_on_display<T, R>(&self, display: Option<Display>, window_type: i32,
        options: Option<crate::native_bundle_object::BundleReference>,
        construct: impl FnOnce(Self, Arc<WindowTokenClient>, i32,
            Option<crate::native_bundle_object::BundleReference>) -> Result<(Arc<T>, R), CallbackFailure>)
        -> Result<R, CallbackFailure>
    where T: super::WindowOuterContext + 'static {
        let display = display.ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
            &"Display must not be null".to_utf16_vec())))?;
        self.create_window_context_internal(display, window_type, options, construct)
    }

    fn create_window_context_internal<T, R>(&self, display: Display, window_type: i32,
        options: Option<crate::native_bundle_object::BundleReference>,
        construct: impl FnOnce(Self, Arc<WindowTokenClient>, i32,
            Option<crate::native_bundle_object::BundleReference>) -> Result<(Arc<T>, R), CallbackFailure>)
        -> Result<R, CallbackFailure>
    where T: super::WindowOuterContext + 'static {
        let handler = self.main_thread_handler().map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let owner = lock_unpoisoned(&self.inner.main_thread_owner).clone().ok_or_else(||
            super::context_failure::boundary("Context's original ActivityThread owner was not issued"))?;
        // Step 1 is before getDisplayId/createWindowContextBase.
        let token = WindowTokenClient::new(&handler, owner);
        // Same helper implements original step 2, with a new token and no forced
        // override; its inherited display is used for base-token Resources first.
        let base = self.create_token_context(TokenContextBinder::WindowClient(token.clone()), Some(display))?;
        let base_view = base.clone();
        let (context, original) = construct(base, token.clone(), window_type, options)?;
        let outer: Arc<dyn super::WindowOuterContext> = context.clone();
        base_view.set_outer_window(Arc::downgrade(&outer));
        token.attach_context(WeakContextReference::new(&context))?;
        context.attach_to_display_area()?;
        Ok(original)
    }

    /// ContextImpl.destroy called by its actual WindowContext outer class. The
    /// original class-name values are construction facts, not an opaque cast.
    /// # Safety
    /// The complete outer WindowContext remains rooted while H119 obtains its
    /// same-object queued lease, including rejected enqueue and owned failure.
    pub unsafe fn destroy_window_context(&self) -> Result<(), CallbackFailure> {
        self.schedule_final_cleanup(&"android.app.ContextImpl".to_utf16_vec(),
            "WindowContext")
    }

    /// Original ContextImpl.createDisplayContext. This real Service caller uses
    /// its null mToken; the RM owner explicitly retains the unpaired token branch.
    pub fn create_display_context(&self, display: Option<Display>)
        -> Result<Self, CallbackFailure> {
        let display = display.ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
            &"display must not be null".to_utf16_vec())))?;
        let context = self.create_context_for_loaded_apk_with_user(self.user_id,
            self.user_handle_id, self.attribution_tag(), None, self.context_flags);
        {
            let original = lock_unpoisoned(&self.visual);
            let mut visual = lock_unpoisoned(&context.visual);
            visual.token = original.token.clone();
            visual.activity_token = original.activity_token.clone();
            visual.split_name = original.split_name.clone();
            visual.image_lease = original.image_lease.clone();
        }
        let display_id = display.id();
        // new Configuration().setTo(display adjustments config,
        // CONFIG_WINDOW_CONFIGURATION, WINDOW_CONFIG_BOUNDS): only bounds,
        // including undefined/empty. Do not copy other display fields.
        let mut override_configuration = crate::native_configuration::Configuration::default();
        override_configuration.window.bounds =
            crate::native_display_manager_global::display_adjustments(&display).configuration().window.bounds;
        let compatibility = crate::native_display_manager_global::display_adjustments(&display)
            .compatibility_info();
        let resources = self.resources_field().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let token = {
            let visual = lock_unpoisoned(&self.visual);
            visual.token.as_ref().map(|token| token.binder()).or_else(|| visual.activity_token.clone())
        };
        let resources = unsafe { crate::native_resources_manager::create_display_context_resources(
            resources.borrowed_handle(), token.as_ref(), Some(display_id), &override_configuration,
            compatibility, || self.configuration_resource_assets()) }?;
        *lock_unpoisoned(&context.system_resources) = resources.map(ContextResources::Package);
        context.inherit_declared_drawable_constructor(self)?;
        context.set_display(Some(display))?;
        {
            let original_kind = lock_unpoisoned(&self.visual).kind;
            let mut visual = lock_unpoisoned(&context.visual);
            visual.kind = if original_kind == 4 { 4 } else { 1 };
            visual.force_display_override = true;
            visual.is_configuration_based_context = false;
        }
        Ok(context)
    }

    /// ContextImpl.updateDeviceId: validate before the explicit-context check,
    /// then commit before notifying this same Context's original listener list.
    /// Default device 0 skips validation, but not the explicit-context rejection.
    pub fn update_device_id(&self, updated_device_id: i32) -> Result<(), CallbackFailure> {
        if updated_device_id != 0 {
            let manager = self.virtual_device_manager()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if !manager.is_valid_virtual_device_id(updated_device_id)? {
                return Err(native_throwable_sdk::illegal_argument_message(Some(
                    &format!("Not a valid ID of the default device or any virtual device: {updated_device_id}")
                        .to_utf16_vec())));
            }
        }
        let notification = {
            let mut visual = lock_unpoisoned(&self.visual);
            if visual.device.explicit {
                return Err(native_throwable_sdk::unsupported_operation_message(Some(
                    &"Cannot update device ID on a Context created with createDeviceContext()"
                        .to_utf16_vec())));
            }
            if visual.device.id == updated_device_id { return Ok(()); }
            visual.device.id = updated_device_id;
            visual.device.notifications()
        };
        notification(updated_device_id)
    }

    /// WindowProviderService's same-context DisplayManager lookup, before its virtual
    /// getInitialDisplayId argument. A missing real Display remains the original null.
    pub fn display_for_window_provider(&self,
        initial_display_id: impl FnOnce() -> Result<i32, CallbackFailure>)
        -> Result<Option<Display>, CallbackFailure> {
        let manager = self.display_manager_original()?;
        manager.get_display(initial_display_id()?).map_err(display_access_failure)
    }

    /// Same Context-local DisplayManager fetcher with its actual retained
    /// query/ColorSpace failure, for Framework Service and Window consumers.
    pub fn display_manager_original(&self)
        -> Result<super::NativeContextDisplayManager, CallbackFailure> {
        self.display_manager().map_err(crate::native_display_manager_global::creation_failure)
    }

    /// ContextImpl.createTokenContext -> createWindowContextBase. The requested
    /// display is validated first, while resource construction reads the newly
    /// allocated base's inherited display, LoadedApk compatibility and same loaders.
    pub fn create_token_context(&self, token: TokenContextBinder, display: Option<Display>)
        -> Result<Self, CallbackFailure> {
        let display = display.ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
            &"Display must not be null".to_utf16_vec())))?;
        let display_id = display.id();
        let (binder, client) = match token {
            TokenContextBinder::Binder(value) => (value, None),
            TokenContextBinder::WindowClient(value) => (value.binder(), Some(value)),
        };
        let context = self.create_context_for_loaded_apk_with_user(self.user_id,
            self.user_handle_id, self.attribution_tag(), None, self.context_flags);
        {
            let inherited = lock_unpoisoned(&self.visual);
            let mut visual = lock_unpoisoned(&context.visual);
            visual.split_name = inherited.split_name.clone();
            visual.image_lease = inherited.image_lease.clone();
            if let Some(client) = client { visual.token = Some(client); }
            else { visual.activity_token = Some(binder.clone()); }
            visual.force_display_override = false;
            visual.kind = 3;
        }
        // This factory reads LoadedApk.getSplitResDirs, not getSplitPaths(null):
        // retain the original complete split resource list without a new PM query.
        let info = lock_unpoisoned(&context.inner.resource_application_info).clone()
            .ok_or_else(|| super::context_failure::boundary(
                "createWindowContextResources requires the same LoadedApk ApplicationInfo"))?;
        let assets = info.assets(context.user_id, true)?;
        let inherited_display_id = context.get_display_id().map_err(super::context_failure::boundary)?;
        let compatibility = if inherited_display_id == 0 {
            lock_unpoisoned(&context.inner.activity_resource_policy).as_ref()
                .map(|(_, compatibility)| *compatibility)
                .or_else(|| lock_unpoisoned(&context.inner.resource_package).as_ref().map(|inputs|
                    inputs.compatibility.unwrap_or_else(
                        crate::native_default_compatibility_info_client::default_compatibility_info)))
                .ok_or_else(||
                    super::context_failure::boundary("LoadedApk CompatibilityInfo is not bound"))?
        } else { crate::native_default_compatibility_info_client::default_compatibility_info() };
        let source = context.resources_field().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // SAFETY: source is the same retained Resources, not an Impl or image payload.
        let loaders = unsafe { crate::native_system_resources::reference_loaders(source.borrowed_handle()) }?;
        let resources = crate::native_resources_manager::create_base_token_resources(&assets,
            &binder, inherited_display_id, None, compatibility, loaders)?;
        *lock_unpoisoned(&context.system_resources) = resources.map(ContextResources::Package);
        context.inherit_declared_drawable_constructor(self)?;
        let adjusted_display = crate::native_resources_manager::get_adjusted_display(display_id,
            context.display_resources().map_err(super::context_failure::boundary)?)?;
        // Original setDisplay commits first, then its actual VirtualDeviceManager
        // query/device-id notification. A failure does not restore the prefix.
        context.set_display(adjusted_display)?;
        Ok(context)
    }

    /// ContextImpl.performFinalCleanup over the same LoadedApk context maps, before
    /// the original System UI token/cache suffix. Positive leak callbacks are not
    /// substituted by dropping a registration or declaring the map empty.
    /// # Safety
    /// Called by this Context's original ActivityThread H with its actual outer
    /// component/image rooted through map removals, callbacks, error and final release.
    pub unsafe fn perform_final_cleanup(&self, who: &[u16], what: &str)
        -> Result<(), CallbackFailure> {
        self.receiver_registrar()?.remove_context_registrations(self, who, what)?;
        let system_ui = {
            let visual = lock_unpoisoned(&self.visual);
            visual.kind == 4 && visual.token.is_some()
        };
        if system_ui { self.receiver_registrar()?.on_system_ui_context_cleanup(self)?; }
        Ok(())
    }

    /// ContextImpl.isUiContext uses mContextType, not display existence or package identity.
    pub fn is_ui_context(&self) -> bool {
        matches!(lock_unpoisoned(&self.visual).kind, 2 | 3 | 4)
    }

    /// Original isConfigurationContext preserves its isUiContext short circuit.
    pub fn is_configuration_context(&self) -> bool {
        self.is_ui_context() || lock_unpoisoned(&self.visual).is_configuration_based_context
    }

    /// Externally returned handles to the cached SystemUiContext retain the exact wrapper
    /// targeted by WindowTokenClient's weak reference. The cached wrapper has no anchor.
    pub fn retained_system_ui_handle(context: &Arc<Self>) -> Self {
        let mut handle = context.as_ref().clone();
        handle.system_ui_anchor = Some(Arc::clone(context));
        handle
    }
    /// Context identity remains distinct from LoadedApk and Resources/ResourcesImpl identity.
    pub fn same_context(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.system_resources, &other.system_resources)
    }

    /// ContextImpl.getWindowContextToken returns its existing mToken only for window and
    /// system/UI Contexts. Borrow the same WindowTokenClient Binder; never create a token here.
    pub fn window_context_token(&self) -> Option<binder::SpIBinder> {
        let visual = lock_unpoisoned(&self.visual);
        match visual.kind {
            3 | 4 => visual.resource_token(),
            _ => None,
        }
    }

    fn weak_window_context(self: &Arc<Self>) -> WeakContextReference {
        WeakContextReference::new(self)
    }

    /// ActivityThread installs its original H.CLEAN_UP_CONTEXT producer after caching this
    /// Context. The closure must retain only weak ActivityThread and Context identities.
    pub fn install_system_ui_cleanup_scheduler(&self, scheduler: Cleanup) {
        lock_unpoisoned(&self.visual).cleanup = Some(scheduler);
    }

    /// ContextImpl.performFinalCleanup enters the original LoadedApk maps before removing
    /// ActivityThread's System UI cache entry. Nonempty registration side effects remain gated.
    pub fn remove_context_registrations_for_cleanup(&self) -> Result<(), String> {
        self.inner.receivers.remove_empty_context_for_cleanup(self)?;
        self.inner.service_bindings.remove_empty_context_for_cleanup(self)
    }

    /// ContextImpl.createSystemUiContext's construction before the display/window services and
    /// installSystemApplicationInfo. A real non-null service/display is an unfinished branch,
    /// not silently treated as absent. Cached UI Contexts can subsequently be reused normally.
    pub fn create_system_ui_context_before_services(&self, handler: &native_handler_runtime::Handler,
        main_thread: std::sync::Weak<dyn std::any::Any + Send + Sync>,
        display_id: i32) -> Result<Arc<Self>, native_handler_runtime::CallbackFailure> {
        (|| -> Result<_, super::context_failure::OperationFailure> {
        if lock_unpoisoned(&self.visual).kind != 4 || lock_unpoisoned(&self.inner.resource_package).is_some()
            || lock_unpoisoned(&self.inner.state).is_some() {
            return Err("early System UI Context requires the original pre-install system LoadedApk".into());
        }
        let token = WindowTokenClient::new(handler, main_thread);
        let context = self.create_context_for_loaded_apk(self.user_id);
        {
            let mut visual = lock_unpoisoned(&context.visual);
            visual.token = Some(token.clone());
            visual.force_display_override = false;
            visual.kind = 3; // CONTEXT_TYPE_WINDOW_CONTEXT before attachContext/attachToDisplayContent.
        }
        // LoadedApk(ActivityThread) has package=android and null resource/split/library/overlay
        // paths. These are its original constructor inputs, not PackageManager-fabricated facts.
        let facts = PackageResourcesAssetFacts::new("android".to_owned(), context.user_id, 0,
            None, Vec::new(), Vec::new(), Vec::new()).map_err(|e| e.to_string())?;
        // The base Context's getDisplayId query precedes resource construction; it is NOT the
        // requested UI display parameter. Keep nullable Resources and default compatibility.
        let base_display = context.get_display_id()?;
        let resources = crate::native_resources_manager::create_base_token_package_resources(
            &facts, &mut token.binder(), base_display, None)?;
        *lock_unpoisoned(&context.system_resources) = resources.clone().map(ContextResources::Package);
        let parent = resources.map(|value| crate::native_system_resources::DisplayResources::retain(
            &native_system_resources_client::Resources::from_package(value)));
        let display = crate::native_resources_manager::get_adjusted_display_diagnostic(display_id, parent)?;
        let present = display.is_some();
        lock_unpoisoned(&context.visual).display = display;
        if present {
            // ContextImpl.setDisplay calls VirtualDeviceManager for EVERY non-null Display,
            // including display 0. Do not bypass that query with an assumed default device id.
            return Err("ContextImpl non-null setDisplay/VirtualDeviceManager branch is unfinished".into());
        }
        let context = Arc::new(context);
        token.attach_context(context.weak_window_context())?;
        // Java ignores the boolean result: false is normal before WMS, not attached/readiness.
        let _attached = token.attach_before_window_service(display_id)?;
        {
            let mut visual = lock_unpoisoned(&context.visual);
            visual.kind = 4; // CONTEXT_TYPE_SYSTEM_OR_SYSTEM_UI
            visual.owns_token = true;
        }
        Ok(context)
        })().map_err(super::context_failure::OperationFailure::into_callback_failure)
    }
}

pub(crate) fn display_access_failure(
    error: crate::native_display_manager_client::GetDisplayError<String>,
) -> CallbackFailure {
    use crate::native_display_manager_client::GetDisplayError;

    match error {
        GetDisplayError::Query(error) => crate::native_display_manager_global::display_query_failure(error),
        GetDisplayError::Context(error) | GetDisplayError::Resources(error) =>
            super::context_failure::boundary(error),
    }
}
