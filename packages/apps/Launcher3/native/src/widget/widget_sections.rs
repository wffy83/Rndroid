// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original WidgetSections class-static XML metadata. Resources/Theme/XmlBlock
//! remain in their original Framework owner; no runtime resource-name lookup.
use crate::util::int_set::IntSet;
use native_application_client::InwardApplicationContext;
use native_component_name_sdk::ComponentName;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use native_system_resources_client::{ResourceReadError, XmlResourceParser};
use std::{collections::HashMap, sync::{Arc, Mutex, MutexGuard}};

pub const NO_CATEGORY: i32 = -1;
pub struct WidgetSection { pub category: i32, pub title: i32, pub drawable: i32 }
type ProviderKey = Option<(Vec<u16>, Vec<u16>)>;
pub struct WidgetSections {
    sections: HashMap<i32, Arc<WidgetSection>>,
    categories: HashMap<ProviderKey, Arc<Mutex<IntSet>>>,
}
pub(crate) struct WidgetSectionsStatics { monitor: Monitor, value: Mutex<Option<Arc<WidgetSections>>> }
impl WidgetSectionsStatics {
    pub(crate) fn new() -> Self { Self { monitor: Monitor::new(), value: Mutex::new(None) } }
}
impl WidgetSections {
    pub fn get(context: &InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        let fields = crate::image::class_fields()?;
        let fields = fields.widget_sections_fields();
        let _monitor = fields.monitor.enter();
        if let Some(value) = fields.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
            return Ok(value);
        }
        let application = context.rooted()?;
        let context_sdk = Context::from(&application);
        let value = Self::parse(&context_sdk,fields);
        match value {
            Ok(value) => Ok(value),
            Err(original) if native_throwable_sdk::has_catch_membership(&original,
                native_throwable_sdk::CatchMembership::IOException)
                || native_throwable_sdk::has_catch_membership(&original,
                    native_throwable_sdk::CatchMembership::XmlPullParser) => {
                let Some(cause) = native_throwable_sdk::retained_cause(&original) else { return Err(original); };
                Err(native_throwable_sdk::runtime_exception_cause(cause))
            }
            Err(original) => Err(original),
        }
    }
    pub fn categories(&self, component: &ComponentName)
        -> Result<Option<Arc<Mutex<IntSet>>>, CallbackFailure> {
        Ok(self.categories.get(&provider_key(Some(component))?).cloned())
    }
    pub fn section(&self, category: i32) -> Option<Arc<WidgetSection>> {
        self.sections.get(&category).cloned()
    }
    fn parse(context: &Context, fields: &WidgetSectionsStatics) -> Result<Arc<Self>, CallbackFailure> {
        let mut sections = HashMap::new();
        sections.try_reserve(10).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        let mut value = Self { sections, categories: HashMap::new() };
        let mut parser = context.context_resources().map_err(ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.xml(crate::r::WIDGET_SECTIONS)
            .map_err(ResourceReadError::into_callback_failure)?;
        let result = Self::parse_body(context, &mut parser, &mut value).map(|()|{
            let value=Arc::new(value);
            // Both original class fields publish before the TWR close, not
            // behind an extra readiness state after closing the parser.
            let retired=lock(&fields.value).replace(value.clone());drop(retired);value
        });
        // Same explicit TWR close on success and failure; closing is the
        // original XmlBlock void operation, not an implicit parser replacement.
        parser.close();
        result
    }
    fn parse_body(context: &Context, parser: &mut XmlResourceParser, value: &mut Self)
        -> Result<(), CallbackFailure> {
        let depth = parser.depth();
        loop {
            let event = parser.next_event_classified().map_err(ResourceReadError::into_callback_failure)?;
            if (event.event_type == 3 && event.depth <= depth) || event.event_type == 1 { break; }
            if event.event_type != 2 || event.name.as_deref() != Some("section") { continue; }
            let a = context.theme()?.obtain_styled_attributes_xml_classified(parser, &crate::r::WIDGETSECTIONS, 0, 0)?;
            let category = a.get_int(crate::r::WIDGETSECTIONS_CATEGORY, NO_CATEGORY)?;
            let title = a.get_resource_id_classified(crate::r::WIDGETSECTIONS_SECTIONTITLE, 0)?;
            let drawable = a.get_resource_id_classified(crate::r::WIDGETSECTIONS_SECTIONDRAWABLE, 0)?;
            // Original WidgetSection does not call recycle on this array.
            drop(a);
            let section = Arc::new(WidgetSection { category, title, drawable });
            let section_depth = parser.depth();
            loop {
                let event = parser.next_event_classified().map_err(ResourceReadError::into_callback_failure)?;
                if (event.event_type == 3 && event.depth <= section_depth) || event.event_type == 1 { break; }
                if event.event_type != 2 || event.name.as_deref() != Some("widget") { continue; }
                let a = context.theme()?.obtain_styled_attributes_xml_classified(parser, &crate::r::WIDGETSECTIONS, 0, 0)?;
                let name = a.get_string_units_classified(crate::r::WIDGETSECTIONS_PROVIDER)?;
                let provider = ComponentName::unflatten(name.as_deref())?;
                let also_in_app = a.get_boolean_classified(crate::r::WIDGETSECTIONS_ALSOKEEPINAPP, false)?;
                let key = provider_key(provider.as_ref())?;
                let categories = if let Some(categories) = value.categories.get(&key) {
                    categories.clone()
                } else {
                    value.categories.try_reserve(1)
                        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                    let categories = Arc::new(Mutex::new(IntSet::new()));
                    value.categories.insert(key, categories.clone());
                    categories
                };
                if also_in_app { lock(&categories).add(NO_CATEGORY); }
                lock(&categories).add(category);
                // This original array likewise has no explicit recycle call.
                drop(a);
            }
            if !value.sections.contains_key(&category) {
                value.sections.try_reserve(1)
                    .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            }
            value.sections.insert(category, section);
        }
        Ok(())
    }
}
// ComponentName equality compares both immutable strings. A null provider
// remains a key, and each category lookup retains the same original IntSet.
fn provider_key(component: Option<&ComponentName>) -> Result<ProviderKey, CallbackFailure> {
    component.map(|component| Ok((component.package_name()?, component.class_name()?))).transpose()
}
fn lock<T>(value:&Mutex<T>)->MutexGuard<'_,T>{value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
