// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Matching InitializationProvider/AppInitializer, scoped to one loaded APK class cohort.
//! Reflection is replaced by the APK's actual initializer constructor mapping. The cache
//! retains actual create results; its same Application Context is an inward member edge.
use native_application_client::{ApplicationContext, InwardApplicationContext};
use native_application_abi::SourceBinding;
use native_context_sdk::{Context, Error};
use native_handler_runtime::CallbackFailure;
use parking_lot::ReentrantMutex;
use std::{any::Any, cell::RefCell, collections::{HashMap, HashSet}, sync::{Arc, Mutex}};

const PROCESS_INITIALIZER: &str = "androidx.lifecycle.ProcessLifecycleInitializer";
const PROVIDER_CLASS: &str = "androidx.startup.InitializationProvider";
const STARTUP_EXCEPTION: &str = "androidx.startup.StartupException";
const TRACE_TAG_APP: u64 = 1 << 12;
pub type InitializerResult = Arc<dyn Any + Send + Sync>;

/// AppInitializer.sInstance/sLock, owned by THIS Application's loaded class cohort.
pub struct ClassFields { instance: ReentrantMutex<RefCell<Option<Arc<AppInitializer>>>> }
impl ClassFields {
    pub fn new() -> Self { Self { instance: ReentrantMutex::new(RefCell::new(None)) } }
    fn get_instance(&self, context: &Context, source: &SourceBinding)
        -> Result<Arc<AppInitializer>, CallbackFailure> {
        let monitor = self.instance.lock();
        if let Some(instance) = monitor.borrow().as_ref() { return Ok(instance.clone()); }
        // Original AppInitializer(Context) repeats getApplicationContext. No fields borrow
        // spans the original lookup or inward same-allocation identity validation.
        let context = ApplicationContext::from_context(context.as_abi())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.into_inward(source)?;
        let instance = Arc::new(AppInitializer { context,
            initialized: Mutex::new(HashMap::new()), discovered: Mutex::new(HashSet::new()) });
        let retired = monitor.borrow_mut().replace(instance.clone());
        drop(monitor);
        drop(retired);
        Ok(instance)
    }
}
impl Default for ClassFields { fn default() -> Self { Self::new() } }
struct AppInitializer {
    context: InwardApplicationContext,
    initialized: Mutex<HashMap<String, InitializerResult>>,
    discovered: Mutex<HashSet<String>>,
}
impl AppInitializer {
    fn discover_and_initialize(&self, marker_resource: u32,
        mut process_initializer: impl FnMut(&Context, &SourceBinding, bool)
            -> Result<InitializerResult, CallbackFailure>) -> Result<(), CallbackFailure> {
        let application = self.context.rooted()?;
        let reference = application.application_reference();
        let context = Context::from_borrowed(application.as_abi());
        native_trace_client::trace_begin(TRACE_TAG_APP, Some("Startup"));
        let result = (|| {
            // ComponentName uses the SAME mContext. The manager lookup precedes getString
            // even when the current metadata contains no matching initializer entry.
            let package = context.package_name();
            let manager = context.package_manager().map_err(|error| error.into_callback_failure())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let info = match manager.get_provider_info(&package, PROVIDER_CLASS, 0x80) {
                Ok(info) => info,
                Err(Error::NameNotFound(original)) => return Err(startup_cause(&original)),
                Err(original) => return Err(original.into_callback_failure()),
            };
            let marker = context.context_resources().map_err(|error| error.into_callback_failure())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .string(marker_resource).map_err(|error| error.into_callback_failure())?;
            // Discovery completes BEFORE initialization. Bundle.getString(key,null) preserves
            // non-String metadata; an APK with no matching entries constructs no initializer.
            for entry in info.metadata() {
                if entry.kind != 0 || entry.text != marker { continue; }
                if entry.name != PROCESS_INITIALIZER {
                    return Err(boundary("merged Startup initializer has no Native constructor mapping"));
                }
                self.discovered.lock().unwrap_or_else(|error| error.into_inner()).insert(entry.name);
            }
            let discovered = self.discovered.lock().unwrap_or_else(|error| error.into_inner()).clone();
            for component in discovered {
                let tracing = native_trace_client::is_tag_enabled(TRACE_TAG_APP);
                if tracing { native_trace_client::trace_begin(TRACE_TAG_APP, Some("ProcessLifecycleInitializer")); }
                let initialized: Result<(), CallbackFailure> = (|| {
                    if self.initialized.lock().unwrap_or_else(|error| error.into_inner())
                        .contains_key(&component) { return Ok(()); }
                    // The actual final zero-field initializer has no dependencies. Its real
                    // create result commits to mInitialized only AFTER create succeeds.
                    let eagerly_discovered = self.discovered.lock().unwrap_or_else(|error| error.into_inner())
                        .contains(&component);
                    let created = process_initializer(&context, self.context.source_binding(), eagerly_discovered)
                        .map_err(|original| startup_cause(&original))?;
                    let retired = self.initialized.lock().unwrap_or_else(|error| error.into_inner())
                        .insert(component.clone(), created);
                    drop(retired);
                    Ok(())
                })();
                native_trace_client::trace_end(TRACE_TAG_APP); // original unconditional finally.
                initialized?;
            }
            Ok(())
        })();
        native_trace_client::trace_end(TRACE_TAG_APP);
        result
    }
}

/// Original final onCreate; this class has no SystemUI ContextInitializer injection.
pub fn provider_on_create(fields: &ClassFields, context: Option<&Context>, source: &SourceBinding,
    marker_resource: u32, process_initializer: impl FnMut(&Context, &SourceBinding, bool)
        -> Result<InitializerResult, CallbackFailure>) -> Result<bool, CallbackFailure> {
    let context = context.ok_or_else(|| native_throwable_sdk::runtime_exception_declared_message(
        STARTUP_EXCEPTION, Some(&"Context cannot be null".encode_utf16().collect::<Vec<_>>())))?;
    let Some(application_context) = context.application_context() else {
        native_log_output::warning_nullable(0, Some(&"StartupLogger".encode_utf16().collect::<Vec<_>>()),
            Some(&"Deferring initialization because `applicationContext` is null."
                .encode_utf16().collect::<Vec<_>>()))?;
        return Ok(true);
    };
    let instance = fields.get_instance(context, source)?;
    let _same_application = application_context;
    instance.discover_and_initialize(marker_resource, process_initializer)?;
    Ok(true)
}
fn startup_cause(original: &CallbackFailure) -> CallbackFailure {
    native_throwable_sdk::runtime_exception_declared_cause(STARTUP_EXCEPTION, original)
}

/// Original InitializationProvider's final query/getType/insert/delete/update
/// rejection. The APP image only projects those API callbacks into this owner.
pub fn provider_disallowed_request() -> CallbackFailure {
    native_throwable_sdk::illegal_state_message(Some(
        &"Not allowed.".encode_utf16().collect::<Vec<_>>()))
}

fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        format!("NativeBoundary: {message}")))
}
