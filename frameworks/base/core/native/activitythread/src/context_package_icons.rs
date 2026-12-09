// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ApplicationPackageManager's original weak ConstantState cache/getDrawable
//! and ComponentInfo loadIcon fallback. Drawable factories remain in their
//! original owner; this module only owns the original APM cache/policy.
#[cfg(native_framework_libcore)]
use crate::native_activity_info_config;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{NativeContextPackageManager, package_text::cache_monitor};
use native_activity_info_config::Utf16ActivityInfo;
use native_application_abi::Reference;
use native_application_info_client::ApplicationInfo;
use crate::native_graphics_drawable::{OriginalConstantState, WeakOriginalConstantState};
use native_handler_runtime::CallbackFailure;
#[cfg(native_framework_libcore)]
use crate::native_graphics_drawable::DrawableInstanceHandle;
#[cfg(not(native_framework_libcore))]
use native_drawable_factory_client::DrawableInstanceHandle;
use std::{collections::BTreeMap, sync::{Arc, Mutex}};

type Drawable = Reference;
type ResourceName = (Vec<u16>, i32);
static ICON_CACHE: Mutex<BTreeMap<ResourceName, Option<WeakOriginalConstantState>>> = Mutex::new(BTreeMap::new());
pub(super) fn clear_icon_cache() {
    // Caller holds the same original sSync Monitor; final weak releases do not
    // run while borrowing the map's Rust storage.
    let retired = std::mem::take(&mut *super::lock_unpoisoned(&ICON_CACHE));
    drop(retired);
}
fn reference(handle: DrawableInstanceHandle) -> Drawable {
    crate::native_graphics_drawable::sdk::reference(&Arc::new(Mutex::new(handle)))
}
fn cached_icon(key: &ResourceName) -> Result<Option<Drawable>, CallbackFailure> {
    let _sync = cache_monitor().enter();
    let weak = { super::lock_unpoisoned(&ICON_CACHE).get(key).cloned() };
    if let Some(weak) = weak {
        if let Some(state) = weak.and_then(|weak| weak.upgrade()) {
            // Original state.newDrawable() executes under sSync, but outside
            // the map's storage Mutex. No Resources overload/lookup is added.
            return state.new_drawable().map(reference).map(Some);
        }
        let retired = super::lock_unpoisoned(&ICON_CACHE).remove(key);
        drop(retired);
    }
    Ok(None)
}
unsafe fn put_cached_icon(key: ResourceName, icon: &Drawable) -> Result<(), CallbackFailure> {
    let _sync = cache_monitor().enter();
    let state: Option<OriginalConstantState> = crate::native_graphics_drawable::sdk::original_constant_state(icon)?;
    let retired = super::lock_unpoisoned(&ICON_CACHE).insert(key, state.map(|state| state.downgrade()));
    drop(retired);
    Ok(())
}
pub(super) unsafe fn resources_drawable(info: &ApplicationInfo,
    manager: &NativeContextPackageManager, id: i32, density: i32)
    -> Result<Option<Drawable>, CallbackFailure> {
    let info = info.generated_fields().expect("received package ApplicationInfo");
    let fields = info.resources.as_ref().ok_or_else(|| super::super::context_failure::boundary(
        "received ApplicationInfo resource fields are unavailable"))?;
    let resources = manager.resources_for_resolved_application(fields)?;
    let resources = native_system_resources_client::Resources::from_package(resources);
    crate::native_system_resources::reference_drawable_for_density(resources.borrowed_handle(),
        id as u32, density, std::ptr::null()).map_err(|error| error.into_callback_failure())
        .map(|value| value.map(reference))
}
fn log_plain(message: &[u16]) -> Result<(), CallbackFailure> {
    crate::native_log_output::warning_nullable(crate::native_log_output::MAIN,
        Some(&"PackageManager".to_utf16_vec()), Some(message)).map(|_| ())
}
fn log_exception(package: &[u16], id: i32, cause: &CallbackFailure) -> Result<(), CallbackFailure> {
    let readout = native_throwable_sdk::borrowed_readout(cause).ok_or_else(|| cause.clone())?;
    let mut message = format!("Failure retrieving icon 0x{:x} in package ", id as u32)
        .to_utf16_vec();
    message.extend_from_slice(package);
    unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 5,
        &"PackageManager".to_utf16_vec(), &message, readout) }
        .map(|_| ()).map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)
}
impl NativeContextPackageManager {
    /// Original getDrawable's actual non-null ApplicationInfo branch. Its weak
    /// cache comes BEFORE the resource-id test or any resource construction.
    pub(super) unsafe fn drawable_for_generated_application(&self, package: &[u16], id: i32,
        application: &ApplicationInfo) -> Result<Option<Drawable>, CallbackFailure> {
        let key = (package.to_vec(), id);
        if let Some(cached) = cached_icon(&key)? { return Ok(Some(cached)); }
        if id == 0 { return Ok(None); }
        let result = (|| {
            let drawable = resources_drawable(application, self, id, 0)?;
            if let Some(drawable) = drawable.as_ref() { put_cached_icon(key, drawable)?; }
            Ok(drawable)
        })();
        match result {
            Ok(value) => Ok(value),
            Err(cause) if native_throwable_sdk::has_catch_membership(&cause,
                native_throwable_sdk::CatchMembership::NameNotFound) => {
                let mut message = "Failure retrieving resources for ".to_utf16_vec();
                message.extend_from_slice(&application.generated_fields().expect("received ApplicationInfo").package_name);
                log_plain(&message)?;
                Ok(None)
            }
            Err(cause) if native_throwable_sdk::has_catch_membership(&cause,
                native_throwable_sdk::CatchMembership::ResourcesNotFound) => {
                let mut message = "Failure retrieving resources for ".to_utf16_vec();
                message.extend_from_slice(&application.generated_fields().expect("received ApplicationInfo").package_name);
                message.extend(": ".encode_utf16());
                let view = native_throwable_sdk::borrowed_readout(&cause).and_then(|readout| unsafe { readout.root() })
                    .and_then(|root| unsafe { root.description.as_ref() }).ok_or_else(|| cause.clone())?;
                match view.nullable_message().map_err(|_| cause.clone())? {
                    Some(text) => message.extend_from_slice(text),
                    None => message.extend("null".encode_utf16()),
                }
                log_plain(&message)?;
                Ok(None)
            }
            Err(cause) if native_throwable_sdk::is_exception(&cause) => {
                log_exception(package, id, &cause)?;
                Ok(None)
            }
            Err(cause) => Err(cause),
        }
    }
    pub(crate) unsafe fn default_activity_icon(&self) -> Result<Option<Drawable>, CallbackFailure> {
        self.context.context_drawable(super::super::resource_ids::SYM_DEF_APP_ICON)
            .map(|value| value.map(reference))
    }
    /// Original ComponentInfo.loadIcon(PackageManager) for a received ActivityInfo's
    /// packageName, declared icon resId and ApplicationInfo.
    pub(crate) unsafe fn load_activity_icon(&self, package: &[u16], declared_icon: i32,
        application: &ApplicationInfo) -> Result<Option<Drawable>, CallbackFailure> {
        let mut icon = if !package.is_empty() && declared_icon != 0 {
            self.drawable_for_generated_application(package, declared_icon, application)?
        } else { None };
        if icon.is_none() { icon = self.unbadged_application_icon(application)?; }
        if icon.is_none() { icon = self.application_icon(application)?; }
        self.original_user_badged_icon(icon.as_ref(), Some(self.context.user_id() as i32))
    }
    unsafe fn unbadged_application_icon(&self, application: &ApplicationInfo)
        -> Result<Option<Drawable>, CallbackFailure> {
        let fields = application.generated_fields().expect("received ApplicationInfo");
        if let Some(icon) = self.drawable_for_generated_application(&fields.package_name,
            fields.icon_resource_id, application)? { return Ok(Some(icon)); }
        if application.flags() & 0x0004_0000 != 0 {
            return Err(super::super::context_failure::boundary(
                "ApplicationInfo external-storage unavailable-package default icon branch is unpaired"));
        }
        self.default_activity_icon()
    }
    pub(super) unsafe fn application_icon(&self, application: &ApplicationInfo)
        -> Result<Option<Drawable>, CallbackFailure> {
        let icon = self.unbadged_application_icon(application)?;
        self.original_user_badged_icon(icon.as_ref(), Some(self.context.user_id() as i32))
    }
    /// Original ComponentInfo -> APM.loadItemIcon/loadUnbadgedItemIcon. The
    /// receiver's parsed package data has showUserIcon=USER_NULL; explicit user
    /// icon/other non-Package producers are not smuggled into this constructor.
    /// # Safety
    /// Keep this manager's actual Context, received ActivityInfo/ApplicationInfo
    /// and same Drawable/code sources rooted through cache and Resources/Drawable
    /// virtual calls, failure return and owned-result transfer on their original owners.
    pub unsafe fn generated_activity_icon(&self, info: &Utf16ActivityInfo)
        -> Result<Option<Drawable>, CallbackFailure> {
        let application = info.original_application_info();
        let mut icon = match info.original_package_name() {
            Some(package) => self.drawable_for_generated_application(package,
                info.declared_icon_resource_id(), application)?,
            None => None,
        };
        if icon.is_none() { icon = self.unbadged_application_icon(application)?; }
        if icon.is_none() {
            // ComponentInfo.loadDefaultIcon -> applicationInfo.loadIcon(this),
            // including its own badging before the outer loadItemIcon badging.
            icon = self.application_icon(application)?;
        }
        self.original_user_badged_icon(icon.as_ref(), Some(self.context.user_id() as i32))
    }
}
