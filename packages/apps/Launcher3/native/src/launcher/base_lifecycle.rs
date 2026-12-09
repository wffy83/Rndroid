// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BaseActivity -> BaseDraggingActivity -> StatefulActivity lifecycle
//! prefix, on the same concrete Launcher. Thread-pool registration remains on
//! its actual worker; only the original colors callback is MAIN-local.
use super::{Launcher,activity_listener::ActivityListener};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

impl Launcher {
    /// Runs precisely the inherited onCreate prefix. The actual Launcher
    /// continues with AppState/model/Views only after this succeeds.
    pub(crate) unsafe fn create_base_activity(&self,state: Option<&native_application_abi::ActivitySavedState>)
        ->Result<(),CallbackFailure>{
        self.base.on_create(state)?;
        unsafe { self.register_back_dispatcher() }?;
        let safe=crate::util::trace_helper::allow_ipcs("isSafeMode",||{
            self.base.package_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_safe_mode()
        })?;
        self.is_safe_mode_enabled.set(safe);
        self.initialize_application_context()?;
        let listener=ActivityListener::new(&self.same_instance()?)?;
        self.activity_listener.replace(Some(listener.clone()));
        let controller=self.class_statics.display_controller(self.application_context())?;
        controller.add_change_listener(Some(listener))?;

        if crate::utilities::Utilities::get()?.atleast_p {
            let activity = self.activity_source()?;
            let root = activity.rooted_shared()?;
            let listener = unsafe { self.wallpaper_color_listener.rooted(root.as_reference()) };
            let executors = self.class_statics.executors(self.application_context())?;
            let handler = executors.main.handler().clone();
            let task = native_thread_pool_executor_client::Task::from_shared_runnable(&root, move || {
                // getSystemService runs in the original worker lambda.
                let manager = activity.wallpaper_manager()?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                manager.add_color_listener_on_handler(&listener, Some(&handler))
            });
            executors.thread_pool.execute(&task).map_err(|error|{
                if error.is_rejected(){return CallbackFailure::new(RegistrationRejected);}
                match error.into_callback_failure(){Some(error)=>error,
                    None=>CallbackFailure::new(RegistrationRejected)}
            })?;
        }
        let theme=crate::util::themes::activity_theme_res(&self.base.constructor_context()?)?;
        if theme!=self.theme_res.get(){self.theme_res.set(theme);self.base.set_theme(theme)?;}
        let configuration=self.resources()?.configuration()?.copy_of()?;
        self.old_configuration.replace(Some(configuration));
        let proxy=self.class_statics.window_manager_proxy(self.application_context())?;
        self.old_rotation.set(proxy.rotation_from_resources(&||self.resources())?);
        Ok(())
    }
    pub(crate) fn update_activity_theme(&self)->Result<(),CallbackFailure>{
        let theme=crate::util::themes::activity_theme_res(&self.base.constructor_context()?)?;
        if self.theme_res.get()!=theme {
            self.base.recreate()?;
        }
        Ok(())
    }
    /// Original super.onDestroy first, then wallpaper unregister, then the
    /// same DisplayController listener removal; no finally/reordered cleanup.
    pub(crate) unsafe fn destroy_base_activity(&self)->Result<(),CallbackFailure>{
        self.base.on_destroy()?;
        if crate::utilities::Utilities::get()?.atleast_p {
            let manager=self.base.wallpaper_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let root=self.activity_source()?.rooted()?;
            manager.remove_color_listener(&unsafe { self.wallpaper_color_listener.rooted(&root) })?;
        }
        let controller=self.class_statics.display_controller(self.application_context())?;
        let listener=self.activity_listener.borrow().clone()
            .map(|listener|listener as Arc<dyn crate::util::display_controller::DisplayInfoChangeListener>);
        controller.remove_change_listener(&listener)?;
        Ok(())
    }
    pub(crate) fn is_safe_mode_enabled(&self)->bool{self.is_safe_mode_enabled.get()}
}
#[derive(Debug)]
struct RegistrationRejected;
impl std::fmt::Display for RegistrationRejected{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        out.write_str("NativeBoundary: ThreadPoolExecutor AbortPolicy Throwable is unavailable")
    }
}
impl std::error::Error for RegistrationRejected{}
