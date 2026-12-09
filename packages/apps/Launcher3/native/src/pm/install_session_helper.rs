// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InstallSessionHelper singleton and selected bulk/verification reads.
//! The PackageInstaller/LauncherApps fields are the actual Context API objects.
use crate::model::bg_data_model::PackageUserKey;
use native_application_client::InwardApplicationContext;
use native_context_sdk::{Context, LauncherApps, PackageInstaller, SessionInfo};
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::{collections::HashMap, sync::{Arc, Mutex}};


/// The active-session map retains the SDK objects received from PackageInstaller.
pub type SessionMap = HashMap<PackageUserKey, SessionInfo>;

pub struct InstallSessionHelper {
    installer: PackageInstaller,
    context: InwardApplicationContext,
    launcher_apps: LauncherApps,
    verification_monitor: Monitor,
    verified_packages: Mutex<HashMap<Vec<u16>, bool>>,
}
impl InstallSessionHelper {
    pub fn register_install_tracker(self: &Arc<Self>, model: &Arc<crate::launcher_model::LauncherModel>)
        -> Result<Arc<super::install_session_tracker::InstallSessionTracker>, CallbackFailure> {
        super::install_session_tracker::InstallSessionTracker::register(self, model.clone(), &self.context)
    }
    pub fn verified_session_info(&self, _id: i32) -> Result<Option<SessionInfo>, CallbackFailure> {
        // Restored input contains no session entries. The real registered
        // callback remains live, but a future nonempty-session getSessionInfo
        // value/Bitmap path is NOT silently mapped to a fabricated null here.
        Err(CallbackFailure::new(UnpairedSessionCallbackRead))
    }
    pub fn try_queue_promise_app_icon(&self, _session: Option<&SessionInfo>) -> Result<(), CallbackFailure> {
        Err(CallbackFailure::new(UnpairedSessionCallbackRead))
    }
    pub fn promise_icon_added_for_id(&self, _id: i32) -> Result<bool, CallbackFailure> {
        Err(CallbackFailure::new(UnpairedSessionCallbackRead))
    }
    pub fn remove_promise_icon_id(&self, _id: i32) -> Result<(), CallbackFailure> {
        Err(CallbackFailure::new(UnpairedSessionCallbackRead))
    }
    pub fn new(context: InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        let application = context.rooted()?;
        let sdk = Context::from(&application);
        // Same constructor order: PackageManager -> cached PackageInstaller,
        // application Context, then the Context's cached LauncherApps.
        let manager = sdk.package_manager().map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let installer = manager.package_installer()?;
        let launcher_apps = sdk.launcher_apps()?;
        Ok(Arc::new(Self { installer, context, launcher_apps,
            verification_monitor: Monitor::new(), verified_packages: Mutex::new(HashMap::new()) }))
    }
    pub fn get(context: &InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        crate::image::class_fields()?.install_session_helper(context)
    }
    pub fn installer(&self) -> &PackageInstaller { &self.installer }
    pub fn launcher_apps(&self) -> &LauncherApps { &self.launcher_apps }
    /// The original map is synchronized only for contains/compute/put. Its
    /// second get is after that Java monitor; no APP callback/IPC holds a Rust
    /// storage borrow. Keys are lossless original String contents.
    pub fn is_trusted_package(&self, package: &[u16], user: i32) -> Result<bool, CallbackFailure> {
        {
            let _monitor = self.verification_monitor.enter();
            let contains = self.verified_packages.lock().unwrap_or_else(
                std::sync::PoisonError::into_inner).contains_key(package);
            if !contains {
                let application = self.context.rooted()?;
                let sdk = Context::from(&application);
                let same_package = sdk.package_name().encode_utf16().eq(package.iter().copied());
                // DEBUG is the original release false; the second alternative
                // does its real same-user LauncherApps query only when needed.
                let trusted = same_package || crate::util::package_manager_helper::application_info(
                    &self.launcher_apps, package, user, 1)?.is_some();
                self.verified_packages.lock().unwrap_or_else(
                    std::sync::PoisonError::into_inner).insert(package.to_vec(), trusted);
            }
        }
        Ok(*self.verified_packages.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).get(package).expect("original inserted package key"))
    }
    fn verify(&self, session: Option<&SessionInfo>) -> Result<bool, CallbackFailure> {
        let Some(session) = session else { return Ok(false); };
        if session.installer_package_name()?.is_none() { return Ok(false); }
        if session.app_package_name()?.as_ref().map_or(true, Vec::is_empty) { return Ok(false); }
        // The original calls getInstallerPackageName again at this point.
        let package = session.installer_package_name()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.is_trusted_package(&package, session.user())
    }
    pub fn all_verified_sessions(&self) -> Result<Vec<SessionInfo>, CallbackFailure> {
        // API34 selects LauncherApps. A restored empty sessions file does not
        // skip this real Binder read or replace it with a fabricated empty list.
        let mut sessions = self.launcher_apps.all_package_installer_sessions()?;
        let mut index = 0;
        while index < sessions.len() {
            if self.verify(Some(&sessions[index]))? { index += 1; }
            else { drop(sessions.remove(index)); }
        }
        Ok(sessions)
    }
    /// Original getActiveSessions repeats the verified bulk read and keys the
    /// actual SessionInfo objects by package/user. Later duplicate keys replace
    /// the earlier value; no file/preflight count substitutes for this IPC.
    pub fn active_sessions(&self)
        -> Result<SessionMap, CallbackFailure> {
        let mut active = SessionMap::new();
        for info in self.all_verified_sessions()? {
            let package = info.app_package_name()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let key = PackageUserKey { package_name: package, user: info.user() };
            active.insert(key, info);
        }
        Ok(active)
    }
    pub fn active_session_info(&self, user: i32, package: &[u16])
        -> Result<Option<SessionInfo>, CallbackFailure> {
        for session in self.all_verified_sessions()? {
            let mut matches = session.app_package_name()?.as_deref() == Some(package);
            if user != session.user() { matches = false; }
            if matches { return Ok(Some(session)); }
        }
        Ok(None)
    }
}
#[derive(Debug)]
struct UnpairedSessionCallbackRead;
impl std::fmt::Display for UnpairedSessionCallbackRead {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("NativeBoundary: new install-session callback/value is outside the current empty restored-session input")
    }
}
impl std::error::Error for UnpairedSessionCallbackRead {}
