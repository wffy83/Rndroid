// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Calls made by the Settings upgrade controller through the original Package, User,
//! SystemConfig, Overlay and Context resource APIs.
use super::{Dependencies, ErrorBuffer, SettingsProviderPackageAuthority, Utf8View};
use binder::{binder_impl::Parcel, SpIBinder, Status, StatusCode};
use native_binder_death::proxy;
use native_settings_provider::{SettingsBootstrapError, UpgradeEnvironment};
use std::ffi::c_void;

pub(super) type IsDeviceUpgrading =
    unsafe extern "C" fn(*mut c_void, *mut u8, *mut ErrorBuffer) -> i32;
pub(super) type PackageReceiver = unsafe extern "C" fn(*mut c_void, u32, Utf8View);
pub(super) type LegacySsaidPackages =
    unsafe extern "C" fn(*mut c_void, i32, *mut c_void, PackageReceiver, *mut ErrorBuffer) -> i32;
pub(super) type ComponentReceiver = unsafe extern "C" fn(*mut c_void, Utf8View, Utf8View);
pub(super) type QueryAccessibilityServices =
    unsafe extern "C" fn(*mut c_void, i32, *mut c_void, ComponentReceiver, *mut ErrorBuffer) -> i32;

type Result<T> = std::result::Result<T, SettingsBootstrapError>;
const TWO_BUTTON_OVERLAY: &str = "com.android.internal.systemui.navbar.twobutton";
const GESTURAL_OVERLAY: &str = "com.android.internal.systemui.navbar.gestural";
const SYSTEM_MENU_PACKAGE: &str = "com.android.systemui.accessibility.accessibilitymenu";
const SYSTEM_MENU_CLASS: &str =
    "com.android.systemui.accessibility.accessibilitymenu.AccessibilityMenuService";

fn input(error: impl std::fmt::Display) -> SettingsBootstrapError {
    SettingsBootstrapError::DefaultInput {
        detail: error.to_string(),
    }
}

impl Dependencies {
    pub(super) fn attached_context(
        &self,
    ) -> std::result::Result<native_context_sdk::Context, String> {
        let context = self
            .0
            .superclass
            .get()
            .and_then(std::sync::Weak::upgrade)
            .and_then(|provider| provider.context())
            .ok_or_else(|| "SettingsProvider Context has not attached".to_owned())?;
        Ok(native_context_sdk::Context::from_borrowed(&context))
    }

    fn inset(&self, id: u32) -> Result<i32> {
        let context = self.attached_context().map_err(input)?;
        let resources = context
            .context_resources()
            .map_err(input)?
            .ok_or_else(|| input("SettingsProvider Context.getResources returned null"))?;
        resources.dimension(id).map_err(input)
    }
}

fn service(name: &str) -> binder::Result<SpIBinder> {
    binder::get_service(name).ok_or_else(|| Status::from(StatusCode::NAME_NOT_FOUND))
}

fn overlay_call(code: u32, package: &str, user: i32) -> binder::Result<Parcel> {
    let service = service("overlay")?;
    let descriptor: Vec<u16> = "android.content.om.IOverlayManager"
        .encode_utf16()
        .collect();
    let result =
        proxy::transact_with_descriptor(&service, &descriptor, code, 0, true, |mut request| {
            request.write(&package)?;
            request.write(&user)
        })?
        .parcel
        .expect("synchronous IOverlayManager reply");
    proxy::read_exception(result.borrowed_ref())?;
    Ok(result)
}

fn overlay_enabled(package: &str, user: i32) -> binder::Result<Option<bool>> {
    let reply = overlay_call(3, package, user)?; // IOverlayManager.getOverlayInfo
    if reply.read::<i32>()? == 0 {
        return Ok(None);
    }
    // OverlayInfo's six String fields precede state.
    for _ in 0..6 {
        reply.read::<Option<String>>()?;
    }
    Ok(Some(matches!(reply.read::<i32>()?, 3 | 6)))
}

fn activate_overlay(package: &str, user: i32) -> binder::Result<()> {
    overlay_call(7, package, user)?.read::<i32>()?;
    Ok(())
}

unsafe fn utf8(value: Utf8View) -> std::result::Result<String, String> {
    if value.data.is_null() && value.size != 0 {
        return Err("null Package callback text".to_owned());
    }
    let bytes = if value.size == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(value.data, value.size)
    };
    std::str::from_utf8(bytes)
        .map(str::to_owned)
        .map_err(|error| error.to_string())
}

impl UpgradeEnvironment for Dependencies {
    fn is_device_upgrading(&self) -> Result<bool> {
        self.call_bool(|ops, out, error| unsafe {
            ops.is_device_upgrading.expect("validated callback")(ops.context, out, error)
        })
        .map_err(input)
    }

    fn legacy_ssaid_packages(&self, user: i32) -> Result<Vec<(u32, String)>> {
        type Packages = std::result::Result<Vec<(u32, String)>, String>;
        unsafe extern "C" fn receive(output: *mut c_void, uid: u32, package: Utf8View) {
            let result = &mut *output.cast::<Packages>();
            if let Ok(rows) = result {
                match utf8(package) {
                    Ok(package) => rows.push((uid, package)),
                    Err(error) => *result = Err(error),
                }
            }
        }
        let mut result: Packages = Ok(Vec::new());
        self.call(|ops, error| unsafe {
            ops.legacy_ssaid_packages.expect("validated callback")(
                ops.context,
                user,
                (&mut result as *mut Packages).cast(),
                receive,
                error,
            )
        })
        .map_err(input)?;
        result.map_err(input)
    }

    fn unknown_sources_restricted(&self, user: i32) -> Result<bool> {
        let manager = self
            .attached_context()
            .map_err(input)?
            .user_manager()
            .map_err(input)?
            .ok_or_else(|| input("SettingsProvider UserManager is null"))?;
        manager
            .has_user_restriction_for_user("no_install_unknown_sources", user)
            .map_err(input)
    }

    fn default_vr_listeners(&self) -> Result<Vec<String>> {
        let service = service("system_config").map_err(input)?;
        let descriptor: Vec<u16> = "android.os.ISystemConfig".encode_utf16().collect();
        let reply = proxy::transact_with_descriptor(&service, &descriptor, 6, 0, true, |_| Ok(()))
            .map_err(input)?
            .parcel
            .expect("synchronous SystemConfig reply");
        proxy::read_exception(reply.borrowed_ref()).map_err(input)?;
        let mut components = Vec::new();
        for _ in 0..reply.read::<i32>().map_err(input)? {
            if reply.read::<i32>().map_err(input)? == 0 {
                return Err(input("null default VR component"));
            }
            let package = reply.read::<String>().map_err(input)?;
            let component = reply.read::<String>().map_err(input)?;
            components.push(format!("{package}/{component}"));
        }
        Ok(components)
    }

    fn is_system_package(&self, user: i32, package: &str) -> Result<bool> {
        <Self as SettingsProviderPackageAuthority>::is_system_package_for_user(self, package, user)
            .map_err(input)
    }

    fn set_two_button_navigation(&self) -> Result<()> {
        activate_overlay(TWO_BUTTON_OVERLAY, -2).map_err(input)
    }

    fn migrate_gestural_overlay(&self, user: i32, inset_resource: u32) -> Result<Option<f32>> {
        match overlay_enabled(GESTURAL_OVERLAY, user) {
            Ok(Some(false)) => {}
            Ok(_) => return Ok(None),
            Err(error) => {
                native_log_output::error(native_log_output::SYSTEM, "SettingsProvider",
                    &format!("Failed to query the default gesture navigation overlay for user {user}: {error}"));
                return Ok(None);
            }
        }
        let previous = self.inset(inset_resource)?;
        if let Err(error) = activate_overlay(GESTURAL_OVERLAY, user) {
            native_log_output::error(native_log_output::SYSTEM, "SettingsProvider",
                &format!("Failed to switch to the default gesture navigation overlay for user {user}: {error}"));
            return Ok(None);
        }
        let default = self.inset(inset_resource)?;
        Ok(Some(if default == 0 {
            1.0
        } else {
            previous as f32 / default as f32
        }))
    }

    fn accessibility_menu_migration(&self, user: i32) -> Result<Option<(String, String)>> {
        type Services = std::result::Result<std::collections::BTreeSet<(String, String)>, String>;
        unsafe extern "C" fn receive(output: *mut c_void, package: Utf8View, class: Utf8View) {
            let result = &mut *output.cast::<Services>();
            if let Ok(rows) = result {
                match utf8(package).and_then(|package| utf8(class).map(|class| (package, class))) {
                    Ok((package, class)) if class.ends_with(".AccessibilityMenuService") => {
                        rows.insert((package, class));
                    }
                    Ok(_) => {}
                    Err(error) => *result = Err(error),
                }
            }
        }
        let mut result: Services = Ok(Default::default());
        self.call(|ops, error| unsafe {
            ops.query_accessibility_services
                .expect("validated callback")(
                ops.context,
                user,
                (&mut result as *mut Services).cast(),
                receive,
                error,
            )
        })
        .map_err(input)?;
        let mut menus = result.map_err(input)?;
        if menus.len() == 2
            && menus.remove(&(SYSTEM_MENU_PACKAGE.to_owned(), SYSTEM_MENU_CLASS.to_owned()))
        {
            let (package, class) = menus
                .into_iter()
                .next()
                .expect("one external accessibility menu");
            return Ok(Some((
                format!("{package}/{class}"),
                format!("{SYSTEM_MENU_PACKAGE}/{SYSTEM_MENU_CLASS}"),
            )));
        }
        Ok(None)
    }

    fn has_system_feature(&self, feature: &str) -> Result<bool> {
        let manager = self
            .attached_context()
            .map_err(input)?
            .package_manager()
            .map_err(input)?
            .ok_or_else(|| input("SettingsProvider PackageManager is null"))?;
        manager.has_system_feature(Some(feature), 0).map_err(input)
    }
}
