// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LauncherIconProvider constructor and themed-map state selector.
//! Resources/configuration are read from the same original Application Context.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::icon_provider::IconProvider;
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
use native_context_sdk::Context;
use std::sync::{Arc,Mutex};

pub use super::icon_provider::{IconChangeListener,IconChangeRegistration};

pub struct ThemeData { pub resources: native_system_resources_client::Resources, pub resource_id: u32 }
enum ThemeMap { Disabled, Unloaded, Loaded(Vec<(Vec<u16>, Arc<ThemeData>)>) }
struct State { supports_icon_theme: bool, themed_icon_map: ThemeMap }
pub struct LauncherIconProvider { base: IconProvider, state: Mutex<State> }
impl LauncherIconProvider {
    pub fn new(context: InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        let base = IconProvider::new(context.clone())?;
        let supported = crate::image::class_fields()?.launcher_prefs(&context)?
            .get(&crate::launcher_prefs::THEMED_ICONS)?;
        let value = Arc::new(Self { base, state: Mutex::new(State {
            supports_icon_theme: false, themed_icon_map: ThemeMap::Unloaded }) });
        value.set_icon_theme_supported(supported)?;
        Ok(value)
    }
    pub fn set_icon_theme_supported(&self, supported: bool) -> Result<(), CallbackFailure> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).supports_icon_theme = supported;
        // The original boolean assignment precedes its short-circuit flag read.
        // A flag failure keeps that prefix and the old themed map.
        let unloaded = supported && crate::config::feature_flags::FeatureFlags::use_local_icon_overrides(
            self.base.context())?;
        let retired = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut state.themed_icon_map,
                if unloaded { ThemeMap::Unloaded } else { ThemeMap::Disabled })
        };
        drop(retired);
        Ok(())
    }
    pub fn get_system_icon_state(&self) -> Result<Vec<u16>, CallbackFailure> {
        let mut state = self.base.get_system_icon_state()?;
        let supported = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).supports_icon_theme;
        state.extend(if supported { ",with-theme" } else { ",no-theme" }.encode_utf16());
        Ok(state)
    }
    pub fn base(&self) -> &IconProvider { &self.base }
    /// Original getIcon(LauncherActivityInfo,int), retaining its SAME result
    /// and the original override-selection order before the LAI fallback.
    pub fn icon(&self, activity: &native_context_sdk::LauncherActivityInfo, density: i32)
        -> Result<Option<native_drawable_client::Drawable>, CallbackFailure> {
        let application = activity.application_info();
        let package = application.package_name()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let theme = self.get_theme_data_for_package(&package)?;
        if let Some(calendar) = self.base.calendar_component() {
            if calendar.package_name()? == package {
                return Err(CallbackFailure::new(UnpairedCalendarIcon));
            }
        }
        if let Some(clock) = self.base.clock_component() {
            if clock.package_name()? == package {
                return Err(CallbackFailure::new(UnpairedClockIcon));
            }
        }
        let icon = activity.icon(density)?;
        if IconProvider::atleast_t()? {
            if let Some(icon) = icon.as_ref() {
                {
                    if icon.is_adaptive()? && theme.is_some() && icon.adaptive_monochrome()?.is_none() {
                        return Err(CallbackFailure::new(UnpairedPaddedThemeDrawable));
                    }
                }
            }
        }
        Ok(icon)
    }
    pub fn register_icon_change_listener(self:&Arc<Self>,listener:Arc<dyn IconChangeListener>,
        handler:&native_handler_runtime::Handler)->Result<IconChangeRegistration,CallbackFailure>{
        super::icon_provider::register_launcher(self,listener,handler)
    }
    pub fn get_theme_data_for_package(&self, package: &[u16])
        -> Result<Option<Arc<ThemeData>>, CallbackFailure> {
        {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match &state.themed_icon_map {
                ThemeMap::Disabled => return Ok(None),
                ThemeMap::Loaded(map) => return Ok(map.iter().find(|(key, _)| key == package)
                    .map(|(_, value)| value.clone())),
                ThemeMap::Unloaded => {},
            }
        }
        let application = self.base.context().rooted()?;
        let resources = Context::from(&application).context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut map = Vec::<(Vec<u16>, Arc<ThemeData>)>::new();
        let body = (|| {
            let mut parser = resources.xml(crate::r::GRAYSCALE_ICON_MAP)
                .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
            let body = (|| {
                // Fresh original getXml parser has getDepth()==0. The source
                // consumes the first START_TAG before entering its child loop.
                loop {
                    let event = parser.next_event_classified()
                        .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
                    if event.event_type == 2 || event.event_type == 1 { break; }
                }
                loop {
                    let event = parser.next_event_classified()
                        .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
                    if event.event_type == 1 || event.event_type == 3 && event.depth <= 0 { break; }
                    if event.event_type != 2 || event.name.as_deref() != Some("icon") { continue; }
                    let package = parser.attribute_value_original(None, "package")?;
                    let icon = parser.attribute_resource_value_original(None, "drawable", 0)?;
                    if icon != 0 {
                        if let Some(package) = package.filter(|package| !package.is_empty()) {
                            let value = Arc::new(ThemeData { resources: resources.clone(), resource_id: icon as u32 });
                            if let Some(index) = map.iter().position(|(key, _)| *key == package) {
                                let retired = std::mem::replace(&mut map[index].1, value);
                                drop(retired);
                            } else { map.push((package, value)); }
                        }
                    }
                }
                Ok::<_, CallbackFailure>(())
            })();
            // Exactly the original TWR close, before the outer Exception catch.
            parser.close();
            body
        })();
        if let Err(cause) = body {
            if !native_throwable_sdk::is_exception(&cause) { return Err(cause); }
            let Some(readout) = native_throwable_sdk::failure_throwable(&cause) else { return Err(cause); };
            native_log_output::write_failure_throwable(native_log_output::MAIN, 6,
                &"LIconProvider".to_utf16_vec(),
                &"Unable to parse icon map".to_utf16_vec(), &readout)?;
        }
        let result = map.iter().find(|(key, _)| key == package).map(|(_, value)| value.clone());
        let retired = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut state.themed_icon_map, ThemeMap::Loaded(map))
        };
        drop(retired);
        Ok(result)
    }
}

#[derive(Debug)]
struct UnpairedCalendarIcon;
impl std::fmt::Display for UnpairedCalendarIcon {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("NativeBoundary: selected IconProvider dynamic calendar drawable is unpaired")
    }
}
impl std::error::Error for UnpairedCalendarIcon {}
#[derive(Debug)]
struct UnpairedClockIcon;
impl std::fmt::Display for UnpairedClockIcon {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("NativeBoundary: selected IconProvider clock drawable is unpaired")
    }
}
impl std::error::Error for UnpairedClockIcon {}
#[derive(Debug)]
struct UnpairedPaddedThemeDrawable;
impl std::fmt::Display for UnpairedPaddedThemeDrawable {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("NativeBoundary: selected IconProvider.ThemeData padded drawable is unpaired")
    }
}
impl std::error::Error for UnpairedPaddedThemeDrawable {}
