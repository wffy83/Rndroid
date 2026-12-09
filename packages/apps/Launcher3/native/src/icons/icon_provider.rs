// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IconProvider class state. Its lazy class root is the same
//! Application component that owns the other Launcher class-static fields.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_component_name_sdk::ComponentName;
use std::sync::Arc;
#[path="icon_change.rs"] mod icon_change;
pub use icon_change::{IconChangeListener,IconChangeRegistration};
pub(super) use icon_change::register_launcher;

pub struct IconProvider {
    context: InwardApplicationContext,
    calendar: Option<ComponentName>,
    clock: Option<ComponentName>,
}
#[derive(Clone, Copy)]
pub(crate) struct IconProviderStatics { pub config_icon_mask_res_id: u32, pub atleast_t: bool }
pub(crate) fn initialize_statics() -> Result<IconProviderStatics, CallbackFailure> {
    let config_icon_mask_res_id = native_system_resources_client::Resources::system().named_identifier(
        "config_icon_mask", "string", "android")
        .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
    // Original AndroidX BuildCompat.isAtLeastT, not a fixed API-34 constant or
    // Rust ASCII uppercase. Both VERSION fields remain in their shared owner.
    let atleast_t = if native_build_version::sdk_int()? >= 33 { true }
        else if native_build_version::sdk_int()? >= 32 {
            let codename = native_build_version::codename()?;
            if codename == "REL".to_utf16_vec() { false }
            else {
                let root = native_locale_client::LocaleValue::root();
                let upper = native_string_case_client::uppercase_locale(&codename, Some(&root))?
                    .unwrap_or(codename);
                let expected = "Tiramisu".to_utf16_vec();
                let expected = native_string_case_client::uppercase_locale(&expected, Some(&root))?
                    .unwrap_or(expected);
                upper >= expected
            }
        } else { false };
    Ok(IconProviderStatics { config_icon_mask_res_id, atleast_t })
}
impl IconProvider {
    pub fn new(context: InwardApplicationContext) -> Result<Self, CallbackFailure> {
        // Access initializes the original shared class before its constructor.
        let _mask_resource_id = Self::config_icon_mask_res_id()?;
        let application = context.rooted()?;
        let original = Context::from(&application);
        let calendar = parse_component_or_null(&original, crate::r::CALENDAR_COMPONENT_NAME)?;
        let clock = parse_component_or_null(&original, crate::r::CLOCK_COMPONENT_NAME)?;
        Ok(Self { context, calendar, clock })
    }
    /// IconProvider.CONFIG_ICON_MASK_RES_ID, initialized by Resources.getSystem.
    /// Calling before the first IconProvider instance does not construct one.
    pub fn config_icon_mask_res_id() -> Result<u32, CallbackFailure> {
        crate::image::class_fields()?.icon_mask_resource_id()
    }
    pub fn atleast_t() -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.icon_provider_statics()?.atleast_t)
    }
    pub fn register_icon_change_listener(self:&Arc<Self>,listener:Arc<dyn IconChangeListener>,
        handler:&native_handler_runtime::Handler)->Result<IconChangeRegistration,CallbackFailure>{
        icon_change::register_base(self,listener,handler)
    }
    pub fn get_system_icon_state(&self) -> Result<Vec<u16>, CallbackFailure> {
        let mask = Self::config_icon_mask_res_id()?;
        if mask == 0 { return Ok(Vec::new()); }
        let application = self.context.rooted()?;
        Context::from(&application).context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .text(mask).map_err(native_system_resources_client::ResourceReadError::into_callback_failure)
    }
    pub fn system_state_for_package(&self,state:Vec<u16>,package:&[u16])->Result<Vec<u16>,CallbackFailure>{
        if let Some(calendar)=self.calendar.as_ref(){
            if calendar.package_name()?==package{return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,"IconProvider configured Calendar day icon state is not paired")));}
        }
        Ok(state)
    }
    /// The base provider used by Recents, using the received activity's resource data.
    pub(crate) fn task_icon(&self, manager: &native_context_sdk::PackageManager,
        activity: &native_context_sdk::ActivityInfo, density: i32)
        -> Result<Option<native_drawable_client::Drawable>, CallbackFailure> {
        let application = activity.application_info();
        let package = application.package_name()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        for component in [&self.calendar, &self.clock].into_iter().flatten() {
            if component.package_name()? == package {
                return Err(crate::boundary("Recents Calendar or Clock dynamic icon provider is unpaired"));
            }
        }
        let icon = activity.icon_resource()?;
        if density != 0 && icon != 0 {
            match manager.resources_for_application_info(application.as_reference()) {
                Ok(resources) => match resources.drawable_for_density(icon as u32, density, None) {
                    Ok(Some(drawable)) => return Ok(Some(drawable)),
                    Ok(None) => {},
                    Err(cause) if native_throwable_sdk::has_catch_membership(&cause,
                        native_throwable_sdk::CatchMembership::ResourcesNotFound) => {},
                    Err(cause) => return Err(cause),
                },
                Err(native_context_sdk::Error::NameNotFound(_)) => {},
                Err(cause) => return Err(cause.into_callback_failure()),
            }
        }
        activity.load_icon(manager)
    }
    pub(crate) fn context(&self) -> &InwardApplicationContext { &self.context }
    pub(crate) fn calendar_component(&self) -> Option<&ComponentName> { self.calendar.as_ref() }
    pub(crate) fn clock_component(&self) -> Option<&ComponentName> { self.clock.as_ref() }
}
fn parse_component_or_null(context: &Context, resource_id: u32)
    -> Result<Option<ComponentName>, CallbackFailure> {
    let text = context.context_resources()
        .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?.text(resource_id)
        .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
    if text.is_empty() { Ok(None) } else { ComponentName::unflatten(Some(&text)) }
}
