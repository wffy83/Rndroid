// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AppFilter's resource-selected set of immutable component values.
//! Parsing stays in Framework's original ComponentName owner and API SDK.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_component_name_sdk::ComponentName;
use std::collections::HashSet;


type ComponentKey = (Vec<u16>, Vec<u16>);

pub struct AppFilter { filtered: HashSet<Option<ComponentKey>> }
impl AppFilter {
    pub fn new(context: &InwardApplicationContext) -> Result<Self, CallbackFailure> {
        let application = context.rooted()?;
        let resources = Context::from(&application).context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let values = resources.string_array_classified(crate::r::FILTERED_COMPONENTS)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let mut filtered = HashSet::new();

        for value in values {
            let units = value.as_ref().map(|value| value.to_utf16_vec());
            let component = native_component_name_sdk::ComponentName::unflatten(units.as_deref())?;
            // Collectors.toSet retains a null result, whereas a null array
            // element already threw in unflattenFromString at its original point.
            let key = component_key(component.as_ref())?;
            if !filtered.contains(&key) {
                filtered.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                filtered.insert(key);
            }
        }
        Ok(Self { filtered })
    }
    pub fn should_show_app(&self, component: Option<&native_component_name_sdk::ComponentName>)
        -> Result<bool, CallbackFailure> {
        Ok(!self.filtered.contains(&component_key(component)?))
    }
}
fn component_key(component: Option<&ComponentName>) -> Result<Option<ComponentKey>, CallbackFailure> {
    component.map(|value| Ok((value.package_name()?, value.class_name()?))).transpose()
}
