// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher-specific constructor/composition of the ORIGINAL SystemUI shared
//! plugin classes. The shared library does not own any APP executor or queue.
use native_utf16::ascii_utf16;
use super::plugin_enabler_impl::PluginEnablerImpl;
use native_application_abi::SharedReference;
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::{CallbackFailure, CallbackToken, Handler, RunnableAction, runnable_abi::SharedRunnable};
use native_systemui_shared::{Action, Executor, plugins::{ActionManagerFactory, PluginListener, PluginManager},
    plugins::plugin_prefs::PluginPrefs};
use std::sync::Arc;

pub struct PluginManagerWrapper {
    manager: Arc<PluginManager>,
    _enabler: Arc<PluginEnablerImpl>,
}
impl PluginManagerWrapper {
    pub fn new(context: InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        let application = context.rooted()?;
        let sdk = Context::from(&application);
        let enabler = Arc::new(PluginEnablerImpl::new(&context)?);
        // Same original argument evaluation: PM, Context's actual AT H-backed
        // main executor, MODEL_EXECUTOR class init, then NotificationManager.
        let pm = sdk.package_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
        let main = Arc::new(MainExecutor(sdk.main_executor_handler()?));
        let model = crate::image::class_fields()?.executors(&context)?.model.clone();
        let background = Arc::new(ModelExecutor(model));
        let notification = sdk.notification_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
        let factory = ActionManagerFactory::new(context.clone(), pm, main, background,
            notification, enabler.clone(), Vec::new());
        let pre_handlers = crate::image::class_fields()?.plugin_pre_handler_manager()?;
        let prefs = PluginPrefs::new(&context)?;
        // Original BuildConfig.IS_DEBUG_DEVICE is the production constant
        // false. Empty privilegedPlugins is the original constructor literal.
        let manager = PluginManager::new(context.clone(), factory, false, &pre_handlers, prefs)?;
        Ok(Arc::new(Self { manager, _enabler: enabler }))
    }
    pub fn get(context: &InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        crate::image::class_fields()?.plugin_manager_wrapper(context)
    }
    pub fn add_custom_widget_listener(&self, listener: Arc<dyn PluginListener>) -> Result<(), CallbackFailure> {
        const ACTION: [u16; 48] = ascii_utf16(b"com.android.systemui.action.PLUGIN_CUSTOM_WIDGET");
        self.manager.add_listener(&ACTION, listener, true)
    }
    /// Original AllAppsRow.ACTION, not an invented generic/plugin action.
    pub fn add_all_apps_row_listener(&self,listener:Arc<dyn PluginListener>)->Result<(),CallbackFailure>{
        const ACTION: [u16; 51] = ascii_utf16(b"com.android.systemui.action.PLUGIN_ALL_APPS_ACTIONS");
        self.manager.add_listener(&ACTION,listener,true)
    }
    pub fn add_launcher_overlay_listener(&self,listener:Arc<dyn PluginListener>)->Result<(),CallbackFailure>{
        const ACTION: [u16; 51] = ascii_utf16(b"com.android.systemui.action.PLUGIN_LAUNCHER_OVERLAY");
        self.manager.add_listener(&ACTION,listener,false)
    }
    pub fn remove_listener(&self, listener: &Arc<dyn PluginListener>) -> Result<(), CallbackFailure> {
        self.manager.remove_listener(listener)
    }
}
impl native_systemui_shared::plugins::PluginEnabler for PluginEnablerImpl {}
struct ModelExecutor(crate::util::looper_executor::LooperExecutor);
impl Executor for ModelExecutor {
    fn execute(&self, action: Action, source: &SharedReference) -> Result<(), CallbackFailure> {
        self.0.execute(crate::util::looper_executor::Runnable::new(move || action()), source)
    }
}
struct MainExecutor(Handler);
struct Task(Action);
impl RunnableAction for Task {
    fn run(&self) -> Result<(), CallbackFailure> { (self.0)() }
}
impl Executor for MainExecutor {
    fn execute(&self, action: Action, source: &SharedReference) -> Result<(), CallbackFailure> {
        let token = CallbackToken::new();
        let task = Arc::new(Task(action));
        let runnable = SharedRunnable::new(task, token, &[]);
        if !self.0.post_shared(&runnable, source)? {
            // This is the actual construction owner of the captured Handler;
            // HandlerExecutor is always a POST, not LooperExecutor's inline run.
            return Err(self.0.executor_rejected("android.app.ActivityThread$H"));
        }
        Ok(())
    }
}
