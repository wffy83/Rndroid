// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PackageManagerHelper static reads used by Launcher model values.
//! ApplicationInfo and loading state are still the actual Frame API objects.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_context_sdk::{ApplicationInfo, LauncherActivityInfo, LauncherApps};
use native_handler_runtime::CallbackFailure;
#[path="package_manager_helper/system_app.rs"] mod system_app;
pub use system_app::is_system_app;

/// Original constructor resolves PackageManager then LauncherApps from Context.
/// These owned API objects provide subsequent calls without a second Context hold.
pub struct PackageManagerHelper {
    package_manager: native_context_sdk::PackageManager,
    launcher_apps: LauncherApps,
}
impl PackageManagerHelper {
    pub fn new(context: &native_application_client::InwardApplicationContext)
        -> Result<Self, CallbackFailure> {
        let application = context.rooted()?;
        let sdk = native_context_sdk::Context::from(&application);
        let package_manager = sdk.package_manager().map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let launcher_apps = sdk.launcher_apps()?;
        Ok(Self { package_manager, launcher_apps })
    }
    pub fn is_safe_mode(&self) -> Result<bool, CallbackFailure> {
        self.package_manager.is_safe_mode()
    }
    pub fn is_app_on_sdcard(&self, package: &[u16], user: i32) -> Result<bool, CallbackFailure> {
        Ok(application_info(&self.launcher_apps, package, user, 0x2000)?
            .map_or(false, |info| info.flags() & 0x0004_0000 != 0))
    }
    pub fn is_app_suspended(&self, package: &[u16], user: i32) -> Result<bool, CallbackFailure> {
        Ok(application_info(&self.launcher_apps, package, user, 0)?.as_ref().map_or(false,is_app_suspended))
    }
    pub fn app_launch_intent(&self, package: Option<&[u16]>, user: i32)
        -> Result<Option<native_intent_sdk::Intent>, CallbackFailure> {
        let activities = self.launcher_apps.activity_list(package, Some(user))?;
        activities.first().map(|activity| crate::model::data::app_info::AppInfo::make_launch_intent(
            Some(&activity.component_name()))).transpose()
    }
}

pub fn is_app_suspended(info: &ApplicationInfo) -> bool { info.flags() & (1 << 30) != 0 }

pub fn loading_progress(info: &LauncherActivityInfo) -> Result<i32, CallbackFailure> {
    if crate::utilities::Utilities::get()?.atleast_s {
        Ok((100. * info.loading_progress()) as i32)
    } else { Ok(100) }
}

pub fn is_shortcut_query_failure(original:&CallbackFailure)->bool {
    native_throwable_sdk::has_catch_membership(original,native_throwable_sdk::CatchMembership::Security)
        ||native_throwable_sdk::has_catch_membership(original,native_throwable_sdk::CatchMembership::IllegalState)
}
pub fn log_shortcut_failure(tag:&str,message:&str,original:&CallbackFailure)->Result<(),CallbackFailure>{
    let Some(readout)=native_throwable_sdk::failure_throwable(original) else{return Err(original.clone());};
    native_log_output::write_failure_throwable(native_log_output::MAIN,6,
        &tag.to_utf16_vec(),&message.to_utf16_vec(), &readout).map(|_|())
}
pub fn has_shortcuts_permission(context:&native_application_client::InwardApplicationContext)
    ->Result<bool,CallbackFailure>{
    let application=context.rooted()?;
    let result=native_context_sdk::Context::from(&application).launcher_apps()
        .and_then(|apps|apps.has_shortcut_host_permission());
    match result{
        Ok(value)=>Ok(value),
        Err(original) if is_shortcut_query_failure(&original)=>{
            log_shortcut_failure("PackageManagerHelper","Failed to make shortcut manager call",&original)?;
            Ok(false)
        },
        Err(original)=>Err(original),
    }
}

/// Original PackageManagerHelper.getApplicationInfo. Only the actual checked
/// NameNotFound is converted to null; service/security failures retain identity.
pub fn application_info(apps: &LauncherApps, package: &[u16], user: i32, flags: i32)
    -> Result<Option<ApplicationInfo>, CallbackFailure> {
    match apps.application_info(Some(package), flags, Some(user)) {
        Ok(info) => Ok(if info.flags() & 0x0080_0000 == 0 || !info.enabled() { None } else { Some(info) }),
        Err(original) if native_throwable_sdk::has_catch_membership(&original,
            native_throwable_sdk::CatchMembership::NameNotFound) => Ok(None),
        Err(original) => Err(original),
    }
}
