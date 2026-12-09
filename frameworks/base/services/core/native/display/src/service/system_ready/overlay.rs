// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original OverlayDisplayAdapter registration and real settings selector. Nonempty overlay
//! configuration is not inferred from Native imports or silently replaced with an empty value.
use super::*;
use crate::display_service::display_adapter::{DisplayAdapter, Listener as AdapterListener, RegisteredAdapter};
pub(super) struct OverlayDisplayAdapter {
    base: DisplayAdapter,
    _ui_handler: Handler,
    setting: Mutex<String>,
    observer: Mutex<Option<Arc<NativeContentObserverTransport>>>,
}
impl OverlayDisplayAdapter {
    pub(super) fn new(root: Arc<SyncRoot>, context: NativeApplicationContext, handler: &Handler,
        listener: Arc<dyn AdapterListener>, ui_handler: Handler) -> Arc<Self> {
        Arc::new(Self { base: DisplayAdapter::new(root, context, handler, listener), _ui_handler: ui_handler,
            setting: Mutex::new(String::new()), observer: Mutex::new(None) })
    }
    fn observe(self: &Arc<Self>) -> std::result::Result<(), CallbackFailure> {
        let resolver = self.base.context.content_resolver().map_err(|original| CallbackFailure::from_boxed(original.into()))?;
        let service = native_framework::native_content_adapter::framework_content_service()
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        let weak = Arc::downgrade(self);
        let factory = Arc::new(move || {
            let owner = weak.upgrade().expect("DMS retains the original registered adapter");
            Ok(Arc::new(move |_change| owner.update().map_err(callback))
                as Arc<native_framework::native_content_runtime::FallibleContentObserverCallback>)
        });
        let observer = NativeContentObserverTransport::new_fallible_handler_rooted(
            allocate_content_observer_id(), HandlerExecutor::new(self.base.handler()), factory)
            .map_err(|original| original.into_callback_failure())?;
        let uri = ContentUri::parse("content://settings/global/overlay_display_devices")
            .map_err(|original| original.into_callback_failure())?;
        let sdk = self.base.context.application_target_sdk().map_err(|original| CallbackFailure::from_boxed(original.into()))?;
        let _ = resolver.register_retained_content_observer(&service, &uri, true, observer.clone(), resolver.context_user_id(), sdk)
            .map_err(|original| original.into_callback_failure())?;
        *lock(&self.observer) = Some(observer);
        self.update().map_err(callback)
    }
    fn update(&self) -> Result<()> {
        let _root = self.base.sync_root.enter();
        let settings = NativeSettingsIntClient::from_resolver(self.base.context.content_resolver()?);
        let value = settings.global_string("overlay_display_devices")?.unwrap_or_default();
        if *lock(&self.setting) == value { return Ok(()); }
        *lock(&self.setting) = value.clone();
        if !value.is_empty() {
            // The original nonempty setting selects OverlayDisplayHandle/Window. This is
            // an explicit remaining conditional branch, not fake-empty data or a UI stub.
            return Err(failure("Unpaired Android path", "Nonempty overlay display configuration requires its original Window path"));
        }
        Ok(())
    }
}
impl RegisteredAdapter for OverlayDisplayAdapter {
    fn register(self: Arc<Self>) -> Result<()> {
        let owner = self.clone();
        self.base.post_work(move || owner.observe()).map_err(Into::into)
    }
}
