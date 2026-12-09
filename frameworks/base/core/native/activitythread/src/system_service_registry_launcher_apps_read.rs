// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LauncherApps' reached synchronous read APIs on its constructor-captured
//! mService/mContext/mUserManager. No reconnect, lookup or authority is added.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{activity_info::{self, LauncherActivityInfo}, NativeContextLauncherApps};
use super::super::NativeContextUserManager;
use native_application_abi::Reference;
use native_application_info_client::ApplicationInfo;
use native_handler_runtime::CallbackFailure;
use crate::native_intent::component_reference::ComponentReference;
use native_launcher_apps_aidl::aidl::com::android::server::pm::nativelauncherapps::
    NativeComponent::NativeComponent;
use std::sync::Arc;

use super::super::super::resource_ids as shortcut_r;

fn remote<T>(result: binder::Result<T>) -> Result<T, CallbackFailure> {
    result.map_err(native_binder_failure_sdk::status_to_callback_failure)
        .map_err(native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
}
fn component(value: Option<&Reference>) -> Result<Option<NativeComponent>, CallbackFailure> {
    value.map(|value| {
        let value = ComponentReference::from_borrowed_reference(value)?;
        Ok(NativeComponent { packageName: value.package_utf16()?, className: value.class_utf16()? })
    }).transpose()
}
impl NativeContextLauncherApps {
    pub(in super::super::super) unsafe fn original_shortcut_icon(&self,
        shortcut:&crate::native_shortcut_info::received::ReceivedShortcutInfo,density:i32)
        ->Result<Option<Reference>,CallbackFailure>{
        if shortcut.flags()&(1<<3)!=0{return Err(super::super::super::context_failure::boundary(
            "LauncherApps shortcut icon file-descriptor branch is not paired"));}
        if shortcut.flags()&(1<<15)!=0{return Err(super::super::super::context_failure::boundary(
            "LauncherApps shortcut icon URI-descriptor branch is not paired"));}
        if shortcut.flags()&(1<<2)!=0{
            // Java argument evaluation: package, resource id, user; the helper
            // tests resource id before Package/Resources API calls.
            let package=shortcut.package_name();let id=shortcut.icon_resource_id();let user=shortcut.user_id();
            if id==0{return Ok(None);}
            let result=(||{
                let application=self.original_application_info(Some(&package),0,Some(user))?;
                let manager=self._context.package_manager().map_err(native_binder_failure_sdk::status_to_callback_failure)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                super::super::package_icons::resources_drawable(&application,&manager,id,density)
            })();
            return match result{
                Err(cause) if native_throwable_sdk::has_catch_membership(&cause,native_throwable_sdk::CatchMembership::NameNotFound)
                    ||native_throwable_sdk::has_catch_membership(&cause,native_throwable_sdk::CatchMembership::ResourcesNotFound)=>Ok(None),
                result=>result,
            };
        }
        if shortcut.has_pending_icon(){return Err(super::super::super::context_failure::boundary(
            "LauncherApps pending-approval Icon value branch is not paired"));}
        Ok(None)
    }
    pub(in super::super::super) fn original_has_shortcut_host_permission(&self)
        -> Result<bool, CallbackFailure> {
        let client=self._fields._client.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        remote(client.has_shortcut_host_permission_original())
    }
    pub(in super::super::super) fn original_shortcuts(&self, flags:i32, user:Option<i32>)
        -> Result<Vec<Arc<crate::native_shortcut_info::received::ReceivedShortcutInfo>>,CallbackFailure> {
        let user=self.log_invalid_profile_access(user)?;
        if flags & (1<<12) != 0 {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "LauncherApps getShortcutsBlocked persisted-data branch is not paired")));
        }
        let client=self._fields._client.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let result=remote(client.shortcuts_original(flags,user))?.into_iter()
            .map(crate::native_shortcut_info::received::ReceivedShortcutInfo::from_parcel).collect::<Vec<_>>();
        // maybeUpdateDisabledMessage traverses the received SAME objects in
        // reverse. getDisabledReasonForRestoreIssue unconditionally reads the
        // Context's Resources before testing this item's reason.
        for info in result.iter().rev() {
            let resources=self._context.context_resources()
                .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
            let id=match info.disabled_reason() {
                100=>Some(shortcut_r::SHORTCUT_RESTORED_ON_LOWER_VERSION),
                101=>Some(shortcut_r::SHORTCUT_RESTORE_NOT_SUPPORTED),
                102=>Some(shortcut_r::SHORTCUT_RESTORE_SIGNATURE_MISMATCH),
                103=>Some(shortcut_r::SHORTCUT_RESTORE_UNKNOWN_ISSUE),
                3=>Some(shortcut_r::SHORTCUT_DISABLED_REASON_UNKNOWN),
                _=>None,
            };
            if let Some(id)=id {
                let message=resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .string(id).map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
                info.set_disabled_message(message);
            }
        }
        Ok(result)
    }
    pub(in super::super::super) fn original_all_sessions(&self)
        -> Result<Vec<Arc<crate::native_package_installer_client::SessionInfo>>, CallbackFailure> {
        // Unlike getActivityList this API has no profile warning or client-side
        // user filtering. The original service supplies its actual session list.
        let client = self._fields._client.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(remote(client.all_sessions_original())?.into_iter().map(|fields|
            Arc::new(crate::native_package_installer_client::SessionInfo::from_bulk_without_icon(fields))).collect())
    }
    fn log_invalid_profile_access(&self, user: Option<i32>) -> Result<i32, CallbackFailure> {
        // Original evaluates myUserId before target.getIdentifier; its warning
        // is NOT an access filter and does not suppress the real Binder read.
        let calling_user = super::super::super::process_user_id() as i32;
        let user = user.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if calling_user != user {
            let fields = self._fields._user_manager.as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let manager = NativeContextUserManager { _fallback_context: None, fields: fields.clone() };
            if manager.is_context_managed_profile()?
                && self._context.check_self_permission("android.permission.INTERACT_ACROSS_USERS_FULL")
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)? != 0 {
                crate::native_log_output::warning(crate::native_log_output::MAIN, "LauncherApps",
                    "Accessing other profiles/users from managed profile is no longer allowed.");
            }
        }
        Ok(user)
    }
    pub(in super::super::super) fn original_activity_list(&self, package: Option<&[u16]>,
        user: Option<i32>, shortcut_config: bool) -> Result<Vec<Arc<LauncherActivityInfo>>, CallbackFailure> {
        let user = self.log_invalid_profile_access(user)?;
        let client = self._fields._client.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let internals = if shortcut_config { remote(client.shortcut_config_activities_original(package, user))? }
            else { remote(client.launcher_activities_original(package, user))? };
        let Some(internals) = internals else { return Ok(Vec::new()); };
        // ParceledListSlice reads every Internal before convertToActivityList
        // constructs any wrapper. A null element fails the original read-time
        // class check; it is never filtered or passed to a wrapper constructor.
        let internals = internals.into_iter().map(|internal| {
            let internal = internal.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            activity_info::LauncherActivityInfoInternal::from_received(internal)
        }).collect::<Result<Vec<_>, CallbackFailure>>()?;
        let mut result = Vec::new();
        for internal in internals {
            result.push(LauncherActivityInfo::new(&self._context, internal)?);
        }
        Ok(result)
    }
    pub(in super::super::super) unsafe fn original_resolve_activity(&self,
        intent: Option<&Reference>, user: Option<i32>) -> Result<Option<Arc<LauncherActivityInfo>>, CallbackFailure> {
        let user = self.log_invalid_profile_access(user)?;
        // Original intent.getComponent is inside the Remote-only try, after the
        // profile warning and before dereferencing a possibly null mService.
        let intent = crate::native_intent_sdk_owner::original(
            intent.ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let component = {
            intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).value.component.clone()
        };
        let component = component.as_ref().map(|value| -> Result<_, CallbackFailure> {
            Ok(NativeComponent { packageName: value.package_utf16()?, className: value.class_utf16()? })
        }).transpose()?;
        let client = self._fields._client.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        remote(client.resolve_launcher_activity_original(component.as_ref(), user))?
            .map(|info| {
                let internal = activity_info::LauncherActivityInfoInternal::from_received(info)?;
                LauncherActivityInfo::new(&self._context, internal)
            }).transpose()
    }
    pub(in super::super::super) fn original_package_enabled(&self, package: Option<&[u16]>,
        user: Option<i32>) -> Result<bool, CallbackFailure> {
        let user = self.log_invalid_profile_access(user)?;
        let client = self._fields._client.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        remote(client.is_package_enabled_original(package, user))
    }
    pub(in super::super::super) fn original_activity_enabled(&self, value: Option<&Reference>,
        user: Option<i32>) -> Result<bool, CallbackFailure> {
        let user = self.log_invalid_profile_access(user)?;
        let value = component(value)?;
        let client = self._fields._client.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        remote(client.is_activity_enabled_original(value.as_ref(), user))
    }
    pub(in super::super::super) fn original_application_info(&self, package: Option<&[u16]>,
        flags: i32, user: Option<i32>) -> Result<Arc<ApplicationInfo>, CallbackFailure> {
        let package = package.ok_or_else(|| native_throwable_sdk::null_pointer_message(
            Some(&"packageName".to_utf16_vec())))?;
        let user = user.ok_or_else(|| native_throwable_sdk::null_pointer_message(
            Some(&"user".to_utf16_vec())))?;
        let user = self.log_invalid_profile_access(Some(user))?;
        let client = self._fields._client.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match remote(client.application_info_original(Some(package), flags, user))? {
            Some(value) => Ok(activity_info::application(value)),
            None => {
                let mut message = "Package ".to_utf16_vec();
                message.extend_from_slice(package);
                message.extend(" not found for user ".encode_utf16());
                message.extend(user.to_string().encode_utf16());
                extern "C" { fn native_package_manager_name_not_found_exception_sdk_new_message(
                    message: *const u16, length: usize) -> native_throwable_sdk::ConstructorResult; }
                Err(unsafe { native_throwable_sdk::constructor_failure(
                    native_package_manager_name_not_found_exception_sdk_new_message(message.as_ptr(), message.len())) })
            }
        }
    }
}
