// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original WellbeingModel INSTANCE and actual empty-provider cold branch.
//! Resources are read from the same Context; empty is never a fabricated query.
use crate::util::{bg_object_with_looper::{self, Initialized}, main_thread_initialized_object::MainThreadInitializedObject};
use native_application_abi::SharedReference;
use native_application_client::{ApplicationContext, InwardApplicationContext};
use native_context_sdk::{Context, NativeContentObserverTransport, ContentObserverChange};
use native_handler_runtime::{CallbackFailure, Handler, Looper};
use native_view_client::{ConstructorContext, OwnerBackedge};
use std::sync::{Arc, Mutex};
type Result<T> = std::result::Result<T, CallbackFailure>;

/// Original single MTIO INSTANCE; no second singleton cache or executor.
pub struct ClassStatics { instance: Arc<MainThreadInitializedObject<WellbeingModel>> }
impl ClassStatics {
    pub fn new() -> Result<Self> {
        Ok(Self { instance: Arc::new(MainThreadInitializedObject::new(WellbeingModel::new)) })
    }
}
pub struct WellbeingModel {
    context: InwardApplicationContext,
    provider_package: once_cell::sync::OnceCell<String>,
    worker_handler: Mutex<Option<Handler>>,
    content_observer: Mutex<Option<Arc<NativeContentObserverTransport>>>,
    _model_lock: native_monitor_client::Monitor,
    // Native value storage only; the positive provider branch remains unported.
    _action_id_map: std::collections::HashMap<Vec<u16>,native_remote_action_sdk::RemoteAction>,
    _package_to_action_id: std::collections::HashMap<Vec<u16>, Vec<u16>>,
    _is_in_test: std::sync::atomic::AtomicBool,
    source: Mutex<Option<OwnerBackedge>>,
}
impl WellbeingModel {
    /// The existing cached instance avoids a second Application lookup.
    pub fn get(context: &ConstructorContext) -> Result<Arc<Self>> {
        let image = crate::image::class_fields()?; let statics = image.wellbeing_model()?;
        let same = if let Some(same) = statics.instance.get_no_create() { same } else {
            let issued = context.application_context()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let binding = image.application_source_binding()?;
            let context = ApplicationContext::from(issued).into_inward(&binding)?;
            statics.instance.get(&context)?
        };
        Ok(same)
    }
    fn new(context: InwardApplicationContext) -> Result<Arc<Self>> {
        // Original field initializer order, before mContext constructor store:
        // null Handler/Observer, Object lock, ArrayMap, HashMap, false test flag.
        let model_lock = native_monitor_client::Monitor::new();
        let action_id_map = std::collections::HashMap::new();
        let package_to_action_id = std::collections::HashMap::new();
        let same = Arc::new(Self { context, provider_package: once_cell::sync::OnceCell::new(),
            worker_handler: Mutex::new(None), content_observer: Mutex::new(None), _model_lock: model_lock,
            _action_id_map: action_id_map, _package_to_action_id: package_to_action_id,
            _is_in_test: std::sync::atomic::AtomicBool::new(false), source: Mutex::new(None) });
        *same.source.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(OwnerBackedge::new(&Arc::downgrade(&same)));
        let application = same.context.rooted()?;
        let result = (|| {
            let resources = Context::from(&application).context_resources()
                .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let package = resources.string(crate::r::STRING_WELLBEING_PROVIDER_PKG)
                .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
            same.provider_package.set(package).unwrap_or_else(|_| unreachable!("original final provider package"));
            // Unconditional even for actual empty getString result. Do not use
            // HandlerThread (which adds publication/priority behavior absent in
            // original BgObjectWithLooper.new Thread(...).start()).
            bg_object_with_looper::initialize_in_background(&same, "WellbeingHandler")?;
            Ok(same)
        })();
        result
    }
    fn source(&self) -> OwnerBackedge {
        self.source.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .expect("source issued before worker escape").clone()
    }
    fn on_wellbeing_uri_changed(&self) -> Result<()> {
        // Original callback is only registered by the nonempty-provider branch.
        // It cannot pretend a real provider change is an empty action result.
        if crate::config::feature_flags::IS_STUDIO_BUILD && Looper::is_current_main_thread() {
            return Err(native_throwable_sdk::illegal_state_message(None));
        }
        Err(crate::boundary("positive Wellbeing provider updateAllPackages/get_actions is outside selected empty-provider cold path"))
    }
}
impl Initialized for WellbeingModel {
    fn original_source(self: &Arc<Self>) -> Result<SharedReference> { self.source().rooted_shared() }
    fn on_initialized(self: &Arc<Self>, looper: &Looper) -> Result<()> {
        // Original mWorkerHandler store precedes ContentObserver construction.
        let handler = Handler::new_on_queue(Some(&looper.queue()))?;
        let old = self.worker_handler.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(handler.clone());
        drop(old);
        let weak = Arc::downgrade(self);
        let factory = Arc::new(move || {
            let same = weak.upgrade().ok_or_else(|| crate::boundary("same Wellbeing observer outer retired"))?;
            let callback: Arc<dyn Fn(ContentObserverChange) -> Result<()> + Send + Sync> = Arc::new(move |change| {
                // Original inherited collection overload invokes the actual
                // two-argument anonymous override once for EACH original URI.
                for _uri in change.uris { same.on_wellbeing_uri_changed()?; }
                Ok(())
            });
            Ok(callback)
        });
        let observer = NativeContentObserverTransport::new_fallible_handler_rooted(handler, factory, &self.source().rooted()?)
            .map_err(|failure| failure.into_callback_failure())?;
        let old = self.content_observer.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(observer);
        drop(old);
        if !self.provider_package.get().expect("getString before start").is_empty() {
            return Err(crate::boundary("actual nonempty wellbeing_provider_pkg requires original receivers/restartObserver/provider prefix not selected by this resource branch"));
        }
        // Actual empty provider: do not register receivers/observer or query any
        // provider. Original worker still enters Looper.loop and is not quit.
        Ok(())
    }
}
