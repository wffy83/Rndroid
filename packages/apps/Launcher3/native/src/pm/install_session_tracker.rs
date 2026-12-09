// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InstallSessionTracker: weak helper/callback, strong API delegate
//! and MODEL Executor. No fake install-session authority lives in Launcher.
use super::install_session_helper::InstallSessionHelper;
use native_application_client::InwardApplicationContext;
use native_context_sdk::{InstallerSessionCallback, InstallerSessionCallbackMethods,
    InstallerSessionEvent, InstallerSessionExecutor, InstallerSessionExecutorMethods,
    InstallerSessionRunnable, LauncherApps, PackageInstaller, SessionInfo};
use native_handler_runtime::CallbackFailure;
use std::{collections::BTreeMap, sync::{Arc, Mutex, Weak}};

/// Original InstallSessionTracker.Callback implemented by LauncherModel.
pub trait Callback: Send + Sync {
    fn on_session_failure(&self, package: &[u16], user: i32) -> Result<(), CallbackFailure>;
    fn on_update_session_display(&self, package: &[u16], user: i32, info: &SessionInfo) -> Result<(), CallbackFailure>;
    fn on_package_state_changed(&self, state: i32, package: &[u16], user: i32, progress: i32)
        -> Result<(), CallbackFailure>;
    fn on_install_session_created(&self, info: &SessionInfo) -> Result<(), CallbackFailure>;
}
struct Fields {
    active_sessions: Mutex<Option<BTreeMap<i32, (Vec<u16>, i32)>>>,
    helper: Weak<InstallSessionHelper>,
    callback: Weak<dyn Callback>,
    _installer: PackageInstaller,
    launcher_apps: LauncherApps,
}
/// One original tracker/callback identity. The API fragment owns the same
/// Fields, not this wrapper, so it does not introduce a self-retain cycle.
pub struct InstallSessionTracker {
    fields: Arc<Fields>,
    callback: InstallerSessionCallback,
}
struct ModelExecutor(crate::util::looper_executor::LooperExecutor);
impl InstallerSessionExecutorMethods for ModelExecutor {
    fn execute(&self, runnable: InstallerSessionRunnable) -> Result<(), CallbackFailure> {
        runnable.execute_on(self.0.handler())
    }
}
impl InstallSessionTracker {
    pub fn register(helper: &Arc<InstallSessionHelper>, callback: Arc<dyn Callback>,
        context: &InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        let fields = Arc::new(Fields { active_sessions: Mutex::new(None),
            helper: Arc::downgrade(helper), callback: Arc::downgrade(&callback),
            _installer: helper.installer().clone(), launcher_apps: helper.launcher_apps().clone() });
        let source_context = context.clone();
        let callback = InstallerSessionCallback::new(fields.clone(), Arc::new(move ||
            Ok(source_context.rooted()?.application_reference())));
        let executor_context = context.clone();
        let executors = crate::image::class_fields()?.executors(context)?;
        let executor = InstallerSessionExecutor::new(Arc::new(ModelExecutor(executors.model.clone())),
            Arc::new(move || Ok(executor_context.rooted()?.application_reference())));
        // API34's actual branch, no call into PackageInstaller.register here.
        let _application = context.rooted()?;
        fields.launcher_apps.register_package_installer_session_callback(Some(&executor),
            Some(&callback), context.source_binding())?;
        Ok(Arc::new(Self { fields, callback }))
    }
    pub fn unregister(&self) -> Result<(), CallbackFailure> {
        self.fields.launcher_apps.unregister_package_installer_session_callback(Some(&self.callback))
    }
}
impl Fields {
    fn ensure_active_sessions(&self, helper: &InstallSessionHelper) -> Result<(), CallbackFailure> {
        if lock(&self.active_sessions).is_none() {
            // Assignment precedes the original helper.getActiveSessions call;
            // a throwing query keeps the already assigned partial map.
            *lock(&self.active_sessions) = Some(BTreeMap::new());
            for session in helper.active_sessions()?.values() {
                let package = session.app_package_name()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                lock(&self.active_sessions).as_mut().unwrap()
                    .insert(session.session_id(), (package, session.user()));
            }
        }
        Ok(())
    }
    fn push_display(&self, id: i32, helper: &InstallSessionHelper, callback: &dyn Callback)
        -> Result<Option<SessionInfo>, CallbackFailure> {
        let session = helper.verified_session_info(id)?;
        if let Some(session) = session.as_ref() {
            if let Some(package) = session.app_package_name()? {
                self.ensure_active_sessions(helper)?;
                lock(&self.active_sessions).as_mut().unwrap()
                    .insert(session.session_id(), (package.clone(), session.user()));
                callback.on_update_session_display(&package, session.user(), session)?;
                return Ok(Some(session.clone()));
            }
        }
        Ok(None)
    }
}
impl InstallerSessionCallbackMethods for Fields {
    fn on_session_event(&self, event: InstallerSessionEvent) -> Result<(), CallbackFailure> {
        // onActiveChanged is the original EMPTY override, with no weak.get.
        if event.kind == 3 { return Ok(()); }
        let helper = self.helper.upgrade();
        let callback = self.callback.upgrade();
        let (Some(helper), Some(callback)) = (helper, callback) else { return Ok(()); };
        match event.kind {
            1 => {
                let session = self.push_display(event.session_id, &helper, callback.as_ref())?;
                if let Some(session) = session.as_ref() { callback.on_install_session_created(session)?; }
                helper.try_queue_promise_app_icon(session.as_ref())
            },
            2 => {
                if let Some(session) = self.push_display(event.session_id, &helper, callback.as_ref())? {
                    helper.try_queue_promise_app_icon(Some(&session))?;
                }
                Ok(())
            },
            4 => {
                if let Some(session) = helper.verified_session_info(event.session_id)? {
                    if let Some(package) = session.app_package_name()? {
                        callback.on_package_state_changed(1, &package, session.user(), (session.progress() * 100.0_f32) as i32)?;
                    }
                }
                Ok(())
            },
            5 => {
                self.ensure_active_sessions(&helper)?;
                let key = {
                    let mut sessions = lock(&self.active_sessions);
                    sessions.as_mut().unwrap().remove(&event.session_id)
                };
                if let Some((package, user)) = key {
                    callback.on_package_state_changed(if event.value { 0 } else { 3 }, &package, user, 0)?;
                    if !event.value && helper.promise_icon_added_for_id(event.session_id)? {
                        callback.on_session_failure(&package, user)?;
                        helper.remove_promise_icon_id(event.session_id)?;
                    }
                }
                Ok(())
            },
            _ => unreachable!("paired original five-method SessionCallback event"),
        }
    }
}
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
