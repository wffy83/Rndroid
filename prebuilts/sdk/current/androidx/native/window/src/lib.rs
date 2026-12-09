// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The APK-bundled AndroidX Window 1.2.0-alpha01 embedding backend/rule tracker.
//! OEM state stays in its independently installed artifact. No Framework owner is static here.
#![deny(missing_docs)]
mod rules;
pub use rules::{ActivityFilter, EmbeddingRule, PlaceholderIntent, RuleKind};
use native_application_client::ApplicationContext;
use native_application_abi::{Reference, SharedReference};
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use native_window_extensions_abi::{Rule, SplitCallback, SplitInfo};
use once_cell::sync::Lazy;
use std::{ffi::c_void, sync::{Arc, Mutex}};

extern "C" {
    fn native_log_sdk_debug(tag: *const u16, tag_length: usize, message: *const u16,
        message_length: usize, output: *mut i32) -> *mut c_void;
    fn native_window_extensions_get_extensions() -> *const c_void;
    fn native_window_extensions_release_extensions(owner: *const c_void);
    fn native_window_extensions_vendor_api_level(owner: *const c_void) -> i32;
    fn native_window_extensions_embedding_component(owner: *const c_void, output: *mut *const c_void) -> *mut c_void;
    fn native_window_extensions_release_component(owner: *const c_void);
    fn native_window_extensions_component_set_split_callback(owner: *const c_void, callback: SplitCallback) -> *mut c_void;
    fn native_window_extensions_component_set_rules(owner: *const c_void, rules: *const Rule, len: usize) -> *mut c_void;
}
struct Extensions(*const c_void);
impl Drop for Extensions { fn drop(&mut self) { unsafe { native_window_extensions_release_extensions(self.0); } } }
struct Component(*const c_void);
// Original OEM handles are retained process objects; use remains under globalLock/main lifecycle.
unsafe impl Send for Component {}
unsafe impl Sync for Component {}
impl Drop for Component { fn drop(&mut self) { unsafe { native_window_extensions_release_component(self.0); } } }

/// Original SplitController.SplitSupportStatus, including the manifest-property error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SplitSupportStatus {
    /// The original component and Boolean manifest property both support splitting.
    Available,
    /// Original extension unavailable, or a present Boolean property explicitly false.
    Unavailable,
    /// The original property lookup/type is not declared as a Boolean.
    PropertyNotDeclared,
}
/// Original callback value, retaining actual Activity objects in both original stacks.
#[derive(Clone)]
pub struct SplitState {
    /// Same actual primary stack references.
    pub primary: Vec<SharedReference>,
    /// Same actual secondary stack references.
    pub secondary: Vec<SharedReference>,
    /// Original ratio of these two stacks.
    pub ratio: f32,
}
struct CallbackState {
    // This actual ApplicationContext holds the derived image/code root through releases.
    _application_context: ApplicationContext,
    last_info: Mutex<Option<Vec<SplitState>>>,
}
/// One original APK AndroidX ExtensionEmbeddingBackend; its own global singleton
/// is separate from the OEM singleton and from the Framework Application owner.
pub struct EmbeddingBackend {
    application_context: ApplicationContext,
    component: Option<Component>,
    callback: Arc<CallbackState>,
    rules: Mutex<Vec<EmbeddingRule>>,
    // Kotlin's default synchronized lazy owns a separate monitor per backend.
    // It is not ExtensionEmbeddingBackend.globalLock or the rule tracker lock.
    status_monitor: Monitor,
    status: Mutex<Option<SplitSupportStatus>>,
}
static GLOBAL: Mutex<Option<Arc<EmbeddingBackend>>> = Mutex::new(None);
static GLOBAL_LOCK: Lazy<Monitor> = Lazy::new(Monitor::new);
fn failure_handle(value: *mut c_void) -> Result<(), CallbackFailure> {
    if value.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(value) }) }
}
fn throwable(error: &CallbackFailure) -> bool {
    native_throwable_sdk::borrowed_readout(error).map_or(false, |view| !view.context.is_null())
}
fn debug_message(message: &[u16]) -> Result<(), CallbackFailure> {
    let tag = "EmbeddingBackend".encode_utf16().collect::<Vec<_>>();
    let mut output = -1;
    // Existing public Log.d(String,String) preserves Java UTF-16 and one record.
    // Its negative liblog status is ignored, as by the Kotlin statement.
    failure_handle(unsafe { native_log_sdk_debug(tag.as_ptr(), tag.len(),
        message.as_ptr(), message.len(), &mut output) })
}
fn init_extension() -> Result<Option<Component>, CallbackFailure> {
    let extensions = Extensions(unsafe { native_window_extensions_get_extensions() });
    let result = (|| {
        // This exact product supplies version 3. No reflection/class-loading VM mechanism
        // is revived, nor is absence inferred from a missing Native implementation.
        if unsafe { native_window_extensions_vendor_api_level(extensions.0) } < 1 { return Ok(None); }
        let mut first = std::ptr::null();
        failure_handle(unsafe { native_window_extensions_embedding_component(extensions.0, &mut first) })?;
        if first.is_null() { return Ok(None); }
        let first = Component(first); // isEmbeddingAvailable's original first getter result.
        drop(first);
        // embeddingComponent() calls isEmbeddingAvailable() again before its final
        // getter. Keep that invocation even though this OEM publishes one singleton.
        let mut second = std::ptr::null();
        failure_handle(unsafe { native_window_extensions_embedding_component(extensions.0, &mut second) })?;
        if second.is_null() { return Err(native_throwable_sdk::null_pointer_failure()); }
        drop(Component(second));
        let mut owner = std::ptr::null();
        failure_handle(unsafe { native_window_extensions_embedding_component(extensions.0, &mut owner) })?;
        if owner.is_null() { return Err(native_throwable_sdk::null_pointer_failure()); }
        Ok(Some(Component(owner)))
    })();
    let component = match result {
        // EmbeddingCompat.DEBUG is true in this exact sources.jar, independently
        // of BuildConfig.verificationMode. Catch formatting/logging are outside try.
        // A Native protocol failure with unavailable class readout is not fake absence.
        Err(error) if throwable(&error) => {
            let mut message = "Failed to load embedding extension: ".encode_utf16().collect::<Vec<_>>();
            message.extend(native_throwable_sdk::callback_failure_to_string(&error)?);
            debug_message(&message)?;
            None
        },
        result => result?,
    };
    if component.is_none() {
        debug_message(&"No supported embedding extension found".encode_utf16().collect::<Vec<_>>())?;
    }
    Ok(component)
}
/// RuleController and SplitController share this same original backend, publishing only
/// after setEmbeddingCallback has completed, as in the Kotlin constructor/globalLock.
/// The original caller's virtual Context.getApplicationContext is evaluated only on the
/// first uncached construction, under globalLock; the getter itself is never retained.
pub fn get_instance(application_context: impl FnOnce()
    -> Result<Option<ApplicationContext>, CallbackFailure>)
    -> Result<Arc<EmbeddingBackend>, CallbackFailure> {
    if let Some(owner) = GLOBAL.lock().unwrap_or_else(|e| e.into_inner()).clone() { return Ok(owner); }
    let _lock = GLOBAL_LOCK.enter();
    if let Some(owner) = GLOBAL.lock().unwrap_or_else(|e| e.into_inner()).clone() { return Ok(owner); }
    let application_context = application_context()?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let component = init_extension()?;
    let callback = Arc::new(CallbackState { _application_context: application_context.clone(), last_info: Mutex::new(None) });
    if let Some(component) = &component {
        // This call is OUTSIDE initAndVerify's Throwable catch. A failure is not cached.
        failure_handle(unsafe { native_window_extensions_component_set_split_callback(component.0,
            split_callback(callback.clone())) })?;
    }
    let owner = Arc::new(EmbeddingBackend { application_context, component, callback,
        rules: Mutex::new(Vec::new()), status_monitor: Monitor::new(), status: Mutex::new(None) });
    *GLOBAL.lock().unwrap_or_else(|e| e.into_inner()) = Some(owner.clone());
    Ok(owner)
}
impl EmbeddingBackend {
    /// Same captured Application/image reference, without another Context lookup.
    /// Outward observers retain this source through their callback/destructor return.
    pub fn application_reference(&self) -> Reference {
        self.application_context.application_reference()
    }
    /// Borrows the same captured ApplicationContext. This does not repeat its virtual
    /// lookup or expose any Framework owner layout to the bundled SDK/APP.
    pub fn application_context(&self) -> &ApplicationContext { &self.application_context }
    /// Original synchronized lazy: successful fast-path value, then this backend's
    /// independent lazy monitor and recheck. Failure leaves it uninitialized.
    /// Availability still precedes this ApplicationContext's PackageManager call.
    pub fn split_support_status(&self) -> Result<SplitSupportStatus, CallbackFailure> {
        if let Some(value) = *self.status.lock().unwrap_or_else(|e| e.into_inner()) { return Ok(value); }
        let _lock = self.status_monitor.enter();
        if let Some(value) = *self.status.lock().unwrap_or_else(|e| e.into_inner()) { return Ok(value); }
        let value = if self.component.is_none() { SplitSupportStatus::Unavailable } else {
            let context = Context::from_borrowed(self.application_context.as_abi());
            let property = "android.window.PROPERTY_ACTIVITY_EMBEDDING_SPLITS_ENABLED".encode_utf16().collect::<Vec<_>>();
            // Kotlin evaluates packageManager before the packageName argument;
            // both evaluations belong inside its NameNotFound/Exception catch.
            let result = (|| {
                let manager = context.package_manager().map_err(|error| error.into_callback_failure())?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let package = context.package_name().encode_utf16().collect::<Vec<_>>();
                manager.get_application_property(Some(&property), Some(&package))
                    .map_err(|error| error.into_callback_failure())
            })();
            match result {
                Ok(property) if !property.is_boolean() => SplitSupportStatus::PropertyNotDeclared,
                Ok(property) if property.get_boolean() => SplitSupportStatus::Available,
                Ok(_) => SplitSupportStatus::Unavailable,
                Err(error) => {
                    // NameNotFound and Exception catches use producer facts, never strings.
                    let caught = native_throwable_sdk::has_catch_membership(&error,
                        native_throwable_sdk::CatchMembership::NameNotFound)
                        || native_throwable_sdk::borrowed_readout(&error)
                            .map_or(false, |view| view.operations.runtime_exception);
                    if !caught { return Err(error); }
                    SplitSupportStatus::PropertyNotDeclared
                },
            }
        };
        *self.status.lock().unwrap_or_else(|e| e.into_inner()) = Some(value);
        Ok(value)
    }
    /// Original clearRules changes the SDK tracker before applying to OEM; failure
    /// does not roll back that tracker or replace this backend's component.
    pub fn clear_rules(&self) -> Result<(), CallbackFailure> {
        let _lock = GLOBAL_LOCK.enter();
        let old = std::mem::take(&mut *self.rules.lock().unwrap_or_else(|e| e.into_inner()));
        drop(old);
        self.apply_rules()
    }
    /// Original addRule/addOrUpdateRule: identical value is a no-op; a non-null tag
    /// replaces its previous rule, while null tags are independent value-set entries.
    pub fn add_rule(&self, rule: EmbeddingRule) -> Result<(), CallbackFailure> {
        let _lock = GLOBAL_LOCK.enter();
        let old = {
            let mut rules = self.rules.lock().unwrap_or_else(|e| e.into_inner());
            if rules.contains(&rule) { return Ok(()); }
            let old = rule.tag.as_ref().and_then(|tag| rules.iter().position(|old| old.tag.as_ref() == Some(tag)))
                .map(|index| rules.remove(index));
            rules.push(rule);
            old
        };
        drop(old);
        self.apply_rules()
    }
    fn apply_rules(&self) -> Result<(), CallbackFailure> {
        let component = match &self.component { Some(value) => value, None => return Ok(()) };
        let rules = self.rules.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if rules.iter().any(|rule| rule.kind == RuleKind::Placeholder)
            && self.split_support_status()? != SplitSupportStatus::Available { return Ok(()); }
        let rules = rules.iter().map(|rule| rules::translate(rule, &self.application_context)).collect::<Vec<_>>();
        failure_handle(unsafe { native_window_extensions_component_set_rules(component.0, rules.as_ptr(), rules.len()) })
    }
    /// Last received callback state remains null until the original OEM actually reports.
    pub fn last_split_info(&self) -> Option<Vec<SplitState>> {
        self.callback.last_info.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}
fn split_callback(state: Arc<CallbackState>) -> SplitCallback {
    let source = state._application_context.shared_application_reference();
    SplitCallback {
        object: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
            Arc::into_raw(state).cast(), retain_callback, release_callback,
        )) },
        accept: accept_callback,
        source,
    }
}
// ABI-WINDOW: androidx.window.extensions.embedding.ActivityEmbeddingComponent#setSplitInfoCallback(Consumer):retain
unsafe extern "C" fn retain_callback(data: *const c_void) { Arc::increment_strong_count(data.cast::<CallbackState>()); }
// ABI-WINDOW: androidx.window.extensions.embedding.ActivityEmbeddingComponent#setSplitInfoCallback(Consumer):release
unsafe extern "C" fn release_callback(data: *const c_void) { drop(Arc::from_raw(data.cast::<CallbackState>())); }
// ABI-WINDOW: androidx.window.extensions.embedding.ActivityEmbeddingComponent#setSplitInfoCallback(Consumer):accept
unsafe extern "C" fn accept_callback(data: *const c_void, info: *const SplitInfo, length: usize) -> *mut c_void {
    let values = if length == 0 { &[] } else { std::slice::from_raw_parts(info, length) };
    let copy = |ptr: *const Reference, len: usize| if len == 0 { Vec::new() }
        else {
            // OEM delivers existing Framework Activity leases. Only the lifetime
            // and stack identity travel. Calling an Activity still requires owner admission.
            std::slice::from_raw_parts(ptr, len).iter()
                .map(|activity| SharedReference::from_owned(activity.clone())).collect()
        };
    let info = values.iter().map(|value| SplitState { primary: copy(value.primary, value.primary_len),
        secondary: copy(value.secondary, value.secondary_len), ratio: value.ratio }).collect::<Vec<_>>();
    let old = (*data.cast::<CallbackState>()).last_info.lock().unwrap_or_else(|e| e.into_inner()).replace(info);
    drop(old);
    // Original CopyOnWriteArrayList has no registered SplitListenerWrapper in the
    // selected Settings constructor/rules surface; no invented consumer is invoked.
    std::ptr::null_mut()
}
