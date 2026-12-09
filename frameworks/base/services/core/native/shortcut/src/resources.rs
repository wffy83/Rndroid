// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ShortcutPackage's resource updates through its original same Context/PM.
//! Resource algorithms/state stay in Resources; this file holds only the
//! original ShortcutService/ShortcutInfo field-update control flow.
#[cfg(target_os = "android")]
use native_framework::native_log_output;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_framework::native_system_resources_client::Resources;
use crate::native_shortcut_state::*;
use native_framework::native_throwable_sdk::{has_catch_membership, CatchMembership};

fn catches(cause: &CallbackFailure, member: CatchMembership) -> bool {
    has_catch_membership(cause, member)
}
fn log(tag: &str, priority: i32, message: &str) -> Result<(), ShortcutError> {
    let tag = tag.to_utf16_vec();
    let message = message.to_utf16_vec();
    let value = if priority == 5 {
        native_log_output::warning_nullable(native_log_output::SYSTEM, Some(&tag), Some(&message))
    } else {
        native_log_output::error_nullable(native_log_output::MAIN, Some(&tag), Some(&message))
    };
    value.map(|_| ()).map_err(original)
}

impl ShortcutBoot {
    fn package_resources(&self, name: &str, user: u32) -> Result<Option<Resources>, ShortcutError> {
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let context = self.context.create_context_as_user(user as i32, 0).map_err(original)?;
        let manager = context.package_manager().map_err(|status| original(
            native_framework::native_binder_failure_sdk::status_to_callback_failure(status)))?
            .ok_or_else(|| original(native_throwable_sdk::null_pointer_failure()))?;
        match manager.resources_for_application(name) {
            Ok(resources) => Ok(Some(Resources::from_package(resources))),
            Err(cause) if catches(&cause, CatchMembership::NameNotFound) => {
                // Original Slog.e before finally restores the calling identity.
                native_log_output::error_nullable(native_log_output::SYSTEM,
                    Some(&"ShortcutService".to_utf16_vec()),
                    Some(&format!("Resources of package {name} for user {user} not found")
                        .to_utf16_vec())).map_err(original)?;
                Ok(None)
            },
            Err(cause) => Err(original(cause)),
        }
    }

    pub(super) fn fix_resource_names_and_values(&self, shortcut: &mut ShortcutInfo)
        -> Result<(), ShortcutError> {
        let Some(resources) = self.package_resources(&shortcut.package_name(), shortcut.user_id())? else { return Ok(()); };
        // lookupAndFillInResourceNames assigns each field at its original read,
        // including null for the zero IDs when any other field is a resource.
        if shortcut.short_label_resource_id() != 0 || shortcut.long_label_resource_id() != 0
            || shortcut.disabled_message_resource_id() != 0 || shortcut.icon_resource_id() != 0 {
            let value=resource_name(&resources, shortcut.short_label_resource_id(), false, &shortcut.package_name())?;
            shortcut.fields_mut().short_label_resource_name=value;
            let value=resource_name(&resources, shortcut.long_label_resource_id(), false, &shortcut.package_name())?;
            shortcut.fields_mut().long_label_resource_name=value;
            let value=resource_name(&resources, shortcut.disabled_message_resource_id(), false, &shortcut.package_name())?;
            shortcut.fields_mut().disabled_message_resource_name=value;
            let value=resource_name(&resources, shortcut.icon_resource_id(), true, &shortcut.package_name())?;
            shortcut.fields_mut().icon_resource_name=value;
        }
        shortcut.fields_mut().flags |= FLAG_STRINGS_RESOLVED;
        if shortcut.short_label_resource_id() != 0 {
            let value=resource_string(&resources, shortcut.short_label_resource_id(),
                shortcut.short_label(), &shortcut.package_name())?;
            shortcut.fields_mut().short_label=value;
        }
        if shortcut.long_label_resource_id() != 0 {
            let value=resource_string(&resources, shortcut.long_label_resource_id(),
                shortcut.long_label(), &shortcut.package_name())?;
            shortcut.fields_mut().long_label=value;
        }
        if shortcut.disabled_message_resource_id() != 0 {
            let value=resource_string(&resources, shortcut.disabled_message_resource_id(),
                shortcut.disabled_message(), &shortcut.package_name())?;
            shortcut.fields_mut().disabled_message=value;
        }
        Ok(())
    }

    pub(super) fn update_package_resources(&self, package: &ShortcutPackageObject, user: u32,
        is_new: bool) -> Result<(), ShortcutError> {
        if is_new { return Ok(()); }
        let name = package.fields().package_name.clone();
        let resources = self.package_resources(&name, user)?;
        let ids = package.fields().shortcuts.keys().cloned().collect::<Vec<_>>();
        let _monitor = package.monitor().enter();
        for id in ids.into_iter().rev() {
            let shortcut = package.fields().shortcuts.get(&id).cloned().expect("same package monitor");
            if shortcut.has_flags(FLAG_DYNAMIC) {
                match &shortcut.activity() {
                    None => self.report_wtf_message("null activity detected.")?,
                    Some(activity) if !self.activity_enabled_exported(activity, user, true)? => {
                        log("ShortcutService", 5, &format!("{name} is no longer main activity. Disabling shorcut {id}."))?;
                        if package.rooted()?.service().disable_shortcut_for_rescan(package, &id, false,
                            DISABLED_REASON_APP_CHANGED, false)? { continue; }
                    },
                    _ => {},
                }
            }
            let Some(resources) = resources.as_ref() else { continue; };
            let shortcut = package.fields().shortcuts.get(&id).cloned().expect("retained shortcut");
            if shortcut.short_label_resource_id() == 0 && shortcut.long_label_resource_id() == 0
                && shortcut.disabled_message_resource_id() == 0 && shortcut.icon_resource_id() == 0 { continue; }
            if !shortcut.is_immutable() && (shortcut.short_label_resource_name().is_some()
                || shortcut.long_label_resource_name().is_some() || shortcut.disabled_message_resource_name().is_some()
                || shortcut.icon_resource_name().is_some()) {
                let value = resource_id(resources, shortcut.short_label_resource_name().as_deref(), "string", &name)?;
                package.fields().shortcuts.get_mut(&id).unwrap().fields_mut().short_label_resource_id = value;
                let value = resource_id(resources, shortcut.long_label_resource_name().as_deref(), "string", &name)?;
                package.fields().shortcuts.get_mut(&id).unwrap().fields_mut().long_label_resource_id = value;
                let value = resource_id(resources, shortcut.disabled_message_resource_name().as_deref(), "string", &name)?;
                package.fields().shortcuts.get_mut(&id).unwrap().fields_mut().disabled_message_resource_id = value;
                let value = resource_id(resources, shortcut.icon_resource_name().as_deref(), "", &name)?;
                package.fields().shortcuts.get_mut(&id).unwrap().fields_mut().icon_resource_id = value;
            }
            let timestamp=self.wall_time_millis();
            package.fields().shortcuts.get_mut(&id).unwrap().fields_mut().last_changed_timestamp=timestamp;
        }
        Ok(())
    }
}

fn resource_name(resources: &Resources, id: u32, with_type: bool, package: &str)
    -> Result<Option<String>, ShortcutError> {
    if id == 0 { return Ok(None); }
    match resources.resource_name(id).map_err(|cause| cause.into_callback_failure()) {
        Ok(full) => {
            if full.split_once(':').map_or(false, |(package, _)| package == "android") {
                return Ok(Some((id as i32).to_string()));
            }
            Ok(if with_type { full.split_once(':') } else { full.split_once('/') }
                .map(|(_, value)| value.to_owned()))
        },
        Err(cause) if catches(&cause, CatchMembership::ResourcesNotFound) => {
            log("ShortcutInfo", 6, &format!("Resource name for ID={} not found in package {package}. Resource IDs may change when the application is upgraded, and the system may not be able to find the correct resource.", id as i32))?;
            Ok(None)
        },
        Err(cause) => Err(original(cause)),
    }
}
fn resource_string(resources: &Resources, id: u32, default: Option<String>, package: &str)
    -> Result<Option<String>, ShortcutError> {
    match resources.string(id).map_err(|cause| cause.into_callback_failure()) {
        Ok(value) => Ok(Some(value)),
        Err(cause) if catches(&cause, CatchMembership::ResourcesNotFound) => {
            log("ShortcutInfo", 6, &format!("Resource for ID={} not found in package {package}", id as i32))?;
            Ok(default)
        },
        Err(cause) => Err(original(cause)),
    }
}
fn resource_id(resources: &Resources, name: Option<&str>, kind: &str, package: &str)
    -> Result<u32, ShortcutError> {
    let Some(name) = name else { return Ok(0); };
    match native_framework::native_integer::parse_int(Some(&name.to_utf16_vec())) {
        Ok(value) => return Ok(value as u32),
        Err(cause) if catches(&cause, CatchMembership::NumberFormat) => {},
        Err(cause) => return Err(original(cause)),
    }
    match resources.named_identifier(name, kind, package).map_err(|cause| cause.into_callback_failure()) {
        Ok(value) => Ok(value),
        Err(cause) if catches(&cause, CatchMembership::ResourcesNotFound) => {
            log("ShortcutInfo", 6, &format!("Resource ID for name={name} not found in package {package}"))?;
            Ok(0)
        },
        Err(cause) => Err(original(cause)),
    }
}
