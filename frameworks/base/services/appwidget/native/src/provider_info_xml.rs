// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 AppWidgetXmlUtil, retaining its own fingerprint gate and all reached
//! provider fields. XML grammar/number state and serializer selection stay in Xml.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_appwidget_manager_client::provider_info::AppWidgetProviderInfo;
use native_framework::native_intent::Utf16ComponentName;
use native_framework::native_xml::Element;
use native_framework::native_xml::serializer::ResolvedSerializer;
use std::sync::Arc;
use crate::appwidget_service::service_state::ProviderInfo;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Original readAppWidgetProviderInfoLocked. Missing/mismatching fingerprint is
/// the genuine null result; info.provider/providerInfo are assigned by the caller.
pub fn read(element: &Element, fingerprint: &[u16]) -> Option<AppWidgetProviderInfo> {
    if element.utf16("os_fingerprint").as_deref() != Some(fingerprint) { return None; }
    // Construct the original defaults BEFORE reading any provider attribute.
    // Struct field expressions retain the original left-to-right read order.
    let defaults = AppWidgetProviderInfo::default();
    let mut info = AppWidgetProviderInfo {
        min_width: element.integer("min_width", 0),
        min_height: element.integer("min_height", 0),
        min_resize_width: element.integer("min_resize_width", 0),
        min_resize_height: element.integer("min_resize_height", 0),
        max_resize_width: element.integer("max_resize_width", 0),
        max_resize_height: element.integer("max_resize_height", 0),
        target_cell_width: element.integer("target_cell_width", 0),
        target_cell_height: element.integer("target_cell_height", 0),
        update_period_millis: element.integer("update_period_millis", 0),
        initial_layout: element.integer("initial_layout", 0),
        initial_keyguard_layout: element.integer("initial_keyguard_layout", 0),
        ..defaults
    };
    if let Some(configure) = element.utf16("configure").filter(|value| !value.is_empty()) {
        info.configure = Utf16ComponentName::unflatten_utf16(&configure);
    }
    info.label = element.utf16("label").map(Arc::new);
    info.icon = element.integer("icon", 0);
    info.preview_image = element.integer("preview_image", 0);
    info.preview_layout = element.integer("preview_layout", 0);
    info.auto_advance_view_id = element.integer("auto_advance_view_id", 0);
    info.resize_mode = element.integer("resize_mode", 0);
    info.widget_category = element.integer("widget_category", 0);
    info.widget_features = element.integer("widget_features", 0);
    info.description_resource = element.integer("description_res", 0);
    info.extended_from_app_widget_provider = element.boolean("provider_inheritance", false);
    Some(info)
}

/// Original writes are sequential, not encoded to a detached document first.
/// A serializer error retains the output already emitted and its same cause.
pub(in crate::appwidget_service) fn write(out: &mut ResolvedSerializer<'_>, info: &ProviderInfo,
    fingerprint: &[u16]) -> Result<()> {
    out.attribute_int("min_width", info.read(|info| info.min_width))?;
    out.attribute_int("min_height", info.read(|info| info.min_height))?;
    out.attribute_int("min_resize_width", info.read(|info| info.min_resize_width))?;
    out.attribute_int("min_resize_height", info.read(|info| info.min_resize_height))?;
    out.attribute_int("max_resize_width", info.read(|info| info.max_resize_width))?;
    out.attribute_int("max_resize_height", info.read(|info| info.max_resize_height))?;
    out.attribute_int("target_cell_width", info.read(|info| info.target_cell_width))?;
    out.attribute_int("target_cell_height", info.read(|info| info.target_cell_height))?;
    out.attribute_int("update_period_millis", info.read(|info| info.update_period_millis))?;
    out.attribute_int("initial_layout", info.read(|info| info.initial_layout))?;
    out.attribute_int("initial_keyguard_layout", info.read(|info| info.initial_keyguard_layout))?;
    if let Some(configure) = info.read(|info| info.configure.clone()) {
        out.attribute_utf16("configure", &configure.flatten_to_short_utf16())?;
    }
    if let Some(label) = info.read(|info| info.label.clone()) { out.attribute_utf16("label", &label)?; }
    else {
        // Original DEBUG_PROVIDER_INFO_CACHE is true. Slog.e uses the provider
        // field's actual Java String value, including its genuine null spelling.
        let mut message = "Label is empty in ".to_utf16_vec();
        match info.read(|info| info.provider.clone()) {
            Some(provider) => message.extend_from_slice(&provider.java_to_string_utf16()),
            None => message.extend("null".encode_utf16()),
        }
        native_framework::native_log_output::error_nullable(
            native_framework::native_log_output::SYSTEM,
            Some(&"AppWidgetXmlUtil".to_utf16_vec()), Some(&message))?;
    }
    out.attribute_int("icon", info.read(|info| info.icon))?;
    out.attribute_int("preview_image", info.read(|info| info.preview_image))?;
    out.attribute_int("preview_layout", info.read(|info| info.preview_layout))?;
    out.attribute_int("auto_advance_view_id", info.read(|info| info.auto_advance_view_id))?;
    out.attribute_int("resize_mode", info.read(|info| info.resize_mode))?;
    out.attribute_int("widget_category", info.read(|info| info.widget_category))?;
    out.attribute_int("widget_features", info.read(|info| info.widget_features))?;
    out.attribute_int("description_res", info.read(|info| info.description_resource))?;
    out.attribute_boolean("provider_inheritance", info.read(|info| info.extended_from_app_widget_provider))?;
    out.attribute_utf16("os_fingerprint", fingerprint)?;
    Ok(())
}
