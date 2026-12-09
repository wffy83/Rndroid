// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Settings' original Activity factory, class selection and lifecycle overrides.
use super::boundary;
use crate::fallback_home::{ActiveFallbackHome, FallbackHome};
use crate::homepage_activity::{HomepageInflationResident, SettingsHomepageActivity};
use crate::sub_settings::SubSettings;
use native_activity_client::{
    image::{self, ActivityComponent, FactoryRequest, FactoryResult, Lifecycle, Overrides},
    inflation_abi::{Inflation, InflationCallbacks},
    Activity,
};
use native_application_abi::ActivityCallbackArgument;
use native_configuration_client::Configuration;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlParserSdkView;
use native_view_client::{ConstructorContext, ViewResult};
use std::{ffi::c_void, sync::Arc};

const FALLBACK_HOME: &str = "com.android.settings.FallbackHome";
const HOMEPAGE: &str = "com.android.settings.homepage.SettingsHomepageActivity";
const SUB_SETTINGS: &str = "com.android.settings.SubSettings";

impl ActivityComponent for FallbackHome {
    const CLASS: &'static [u16] = &image::ascii_class::<{ FALLBACK_HOME.len() }>(FALLBACK_HOME);
    const INTERFACE_VERSION: u32 = 6;

    fn base(&self) -> &Activity { FallbackHome::base(self) }

    fn lifecycle(&self, event: Lifecycle<'_>, owner: &ActivityCallbackArgument) -> Result<(), CallbackFailure> {
        let active = ActiveFallbackHome::from_lifecycle(self, owner);
        match event {
            Lifecycle::Create(state) => {
                self.base().on_create(state)?;
                active.on_create()
            }
            Lifecycle::Resume => active.on_resume(),
            Lifecycle::Pause => self.on_pause(),
            Lifecycle::Destroy => active.on_destroy(),
            other => other.inherited(self.base()),
        }
    }

    fn on_configuration_changed(&self, _arg: &Configuration) -> Result<(), CallbackFailure> {
        Err(boundary("inherited Activity.onConfigurationChanged body unpaired"))
    }

    fn object_text(&self) -> Result<Vec<u16>, CallbackFailure> {
        Err(boundary("original Activity Object.toString identity reader unpaired"))
    }
}

impl ActivityComponent for SettingsHomepageActivity {
    const CLASS: &'static [u16] = &image::ascii_class::<{ HOMEPAGE.len() }>(HOMEPAGE);
    const OVERRIDES: Overrides<Self> = Overrides {
        declared_view: Some(Self::create_declared_view),
        inflation: Some(|activity| Inflation::inherited(activity.inflation_resident())),
        on_new_intent: Some(Self::on_new_intent),
        retain_non_configuration_instance: Some(|_| Ok(None)),
        ..Overrides::NONE
    };

    fn base(&self) -> &Activity { &self.base }

    fn lifecycle(&self, event: Lifecycle<'_>, _owner: &ActivityCallbackArgument) -> Result<(), CallbackFailure> {
        match event {
            Lifecycle::Create(state) => {
                self.base().on_create(state)?;
                self.on_create(state.is_some())
            }
            Lifecycle::Start => self.on_start(),
            Lifecycle::Resume => self.on_resume(),
            Lifecycle::Pause => self.on_pause(),
            Lifecycle::Stop => self.on_stop(),
            Lifecycle::Destroy => self.on_destroy(),
            other => other.inherited(self.base()),
        }
    }

    fn object_text(&self) -> Result<Vec<u16>, CallbackFailure> {
        Ok(format!("{HOMEPAGE}@{:x}", self as *const Self as usize).encode_utf16().collect())
    }
}

impl ActivityComponent for SubSettings {
    const CLASS: &'static [u16] = &image::ascii_class::<{ SUB_SETTINGS.len() }>(SUB_SETTINGS);
    const OVERRIDES: Overrides<Self> = Overrides {
        declared_view: Some(Self::create_declared_view),
        inflation: Some(|activity| Inflation::inherited(activity.inflation_resident())),
        on_new_intent: Some(Self::on_new_intent),
        retain_non_configuration_instance: Some(|_| Ok(None)),
        ..Overrides::NONE
    };

    fn base(&self) -> &Activity { SubSettings::base(self) }

    fn on_navigate_up(&self) -> Result<bool, CallbackFailure> { self.navigate_up() }

    fn lifecycle(&self, event: Lifecycle<'_>, _owner: &ActivityCallbackArgument) -> Result<(), CallbackFailure> {
        match event {
            Lifecycle::Create(state) => {
                self.base().on_create(state)?;
                self.on_create()
            }
            Lifecycle::Start => self.on_start(),
            Lifecycle::Resume => self.on_resume(),
            Lifecycle::Pause => self.on_pause(),
            Lifecycle::Stop => self.on_stop(),
            Lifecycle::Destroy => self.on_destroy(),
            other => other.inherited(self.base()),
        }
    }

    fn object_text(&self) -> Result<Vec<u16>, CallbackFailure> {
        Ok(format!("{SUB_SETTINGS}@{:x}", self as *const Self as usize).encode_utf16().collect())
    }
}

impl InflationCallbacks for HomepageInflationResident {
    fn create_declared(this: &Arc<Self>, name: &[u16], context: &ConstructorContext,
        attrs: &XmlParserSdkView) -> Result<Option<Option<ViewResult>>, CallbackFailure> {
        this.create_declared_view(name, context, attrs).map(|view| view.map(Some))
    }
}

/// Constructs the class selected by the original Settings factory.
///
/// # Safety
/// The live image host lends the request and writable result on ActivityThread's owner.
// API: M:android.app.AppComponentFactory#instantiateActivity(ClassLoader,String,android.content.Intent)
#[no_mangle]
pub unsafe extern "C" fn native_settings_instantiate_activity_v2(
    request: *const FactoryRequest, output: *mut FactoryResult,
) -> *mut c_void {
    unsafe { image::instantiate(request, output, |name, selected| {
        match name {
            name if name == FALLBACK_HOME.as_bytes() => selected.publish(FallbackHome::new()?),
            name if name == HOMEPAGE.as_bytes() || name == b"com.android.settings.Settings" =>
                selected.publish(SettingsHomepageActivity::new()?),
            name if name == SUB_SETTINGS.as_bytes() => selected.publish(SubSettings::new()?),
            _ => return Err(boundary("unpaired Activity factory input")),
        }
        Ok(())
    }) }
}
