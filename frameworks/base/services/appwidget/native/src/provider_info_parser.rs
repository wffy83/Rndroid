// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppWidgetServiceImpl's actual partial-info and XML parse/getInfo control flow.
//! Metadata belongs to Package; resources and TypedArray remain Framework objects.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::appwidget_service::{service_impl::{AppWidgetServiceImpl, Result, utf8},
    service_state::{Provider, ProviderId, ProviderInfo, new_info}};
use native_framework::{native_appwidget_manager_client::provider_info::{AppWidgetProviderInfo,
    ProviderActivityInfo}, native_binder_failure_sdk as failures,
    native_binder_process::BinderCallingIdentity, native_intent::Utf16ComponentName,
    native_system_resources_client::XmlResourceParser, native_throwable_sdk as throwable};
use std::sync::Arc;

mod ids { include!(concat!(env!("OUT_DIR"), "/appwidget_provider_resource_ids.rs")); }
use ids::*;
const DEFAULT_METADATA: &str = "android.appwidget.provider";

fn component_message(prefix: &str, id: &ProviderId, suffix: &str) -> Vec<u16> {
    let mut message = prefix.to_utf16_vec();
    message.extend(id.component.java_to_string_utf16());
    message.extend(format!(" for user {}{suffix}", id.uid).encode_utf16());
    message
}

impl AppWidgetServiceImpl {
    pub(in crate::appwidget_service) fn add_provider_locked(&self, receiver: Arc<ProviderActivityInfo>) -> Result<bool> {
        if receiver.application_flags & 0x0004_0000 != 0 { return Ok(false); }
        let id = ProviderId { uid: receiver.application_resources.uid, component: receiver.component.clone() };
        let existing = {
            let state = self.state.lock();
            state.provider(&id).or_else(|| state.provider(&ProviderId {
                uid: -1, component: id.component.clone() }))
        };
        let Some(info) = self.partial_provider_info(&id, receiver, existing.as_ref())? else { return Ok(false); };
        if let Some(existing) = existing {
            if existing.fields.lock().zombie && !self.safe_mode() {
                {
                    let mut fields = existing.fields.lock();
                    fields.id = id; fields.zombie = false;
                }
                existing.set_info(info, false);
            }
        } else { self.state.lock().providers.push(Provider::new(id, info, false)); }
        Ok(true)
    }
    pub(in crate::appwidget_service) fn partial_provider_info(&self, id: &ProviderId, receiver: Arc<ProviderActivityInfo>,
        existing: Option<&Arc<Provider>>) -> Result<Option<AppWidgetProviderInfo>> {
        if receiver.metadata.is_none() { return Ok(None); }
        let tag = existing.and_then(|provider| provider.fields.lock().info_tag.clone());
        let mut definition = false;
        if let Some(tag) = tag.filter(|tag| !tag.is_empty()) {
            definition = receiver.metadata_resource(&tag)? != 0;
        }
        // Original |= evaluates the default metadata even if the alternate
        // entry was nonzero. Preserve Bundle's type-warning/error side effects.
        definition |= receiver.metadata_resource(&DEFAULT_METADATA.to_utf16_vec())? != 0;
        Ok(definition.then(|| AppWidgetProviderInfo {
            provider: Some(Arc::new(id.component.clone())), provider_info: Some(receiver), ..Default::default() }))
    }
    pub(in crate::appwidget_service) fn provider_info_locked(&self, provider: &Arc<Provider>) -> Result<Option<ProviderInfo>> {
        if !provider.fields.lock().info_parsed {
            if !provider.fields.lock().zombie {
                let tag = provider.fields.lock().info_tag.clone();
                let mut parsed = None;
                if let Some(tag) = tag.filter(|tag| !tag.is_empty()) {
                    let (id, info) = { let fields = provider.fields.lock(); (fields.id.clone(), fields.info.clone()) };
                    let info = info.ok_or_else(throwable::null_pointer_failure)?;
                    let receiver = info.read(|value| value.provider_info.clone()).ok_or_else(throwable::null_pointer_failure)?;
                    parsed = self.parse_provider_info(&id, receiver, &tag)?;
                }
                if parsed.is_none() {
                    // Re-read the actual fields after the first foreign parse.
                    let (id, info) = { let fields = provider.fields.lock(); (fields.id.clone(), fields.info.clone()) };
                    let info = info.ok_or_else(throwable::null_pointer_failure)?;
                    let receiver = info.read(|value| value.provider_info.clone()).ok_or_else(throwable::null_pointer_failure)?;
                    parsed = self.parse_provider_info(&id, receiver, &DEFAULT_METADATA.to_utf16_vec())?;
                }
                if let Some(parsed) = parsed { provider.fields.lock().info = Some(new_info(parsed)); }
            }
            // A genuine parse miss still marks this original provider parsed;
            // an uncaught failure above must leave the flag uncommitted.
            provider.fields.lock().info_parsed = true;
        }
        Ok(provider.fields.lock().info.clone())
    }
    fn parse_provider_info(&self, id: &ProviderId, receiver: Arc<ProviderActivityInfo>,
        metadata_key: &[u16]) -> Result<Option<AppWidgetProviderInfo>> {
        let manager = self.context.package_manager().map_err(failures::status_to_callback_failure)?
            .ok_or_else(throwable::null_pointer_failure)?;
        let result = (|| {
            // PackageItemInfo.loadXmlMetaData returns genuine null for an
            // absent Bundle or zero getInt. A wrong type performs Bundle logs.
            let xml = if receiver.metadata.is_some() { receiver.metadata_resource(metadata_key)? } else { 0 };
            let parser = if xml != 0 {
                manager.xml_for_resolved_application(&utf8(receiver.component.package_utf16())?, xml as u32,
                    &receiver.application_resources).map_err(|error| error.into_callback_failure())?
            } else { None };
            let Some(mut parser) = parser else {
                let mut text = "No ".to_utf16_vec();
                text.extend_from_slice(metadata_key);
                text.extend(" meta-data for AppWidget provider 'ProviderId{user:".encode_utf16());
                text.extend(format!("{}, app:{}, cmp:", id.uid / 100_000, id.uid % 100_000).encode_utf16());
                text.extend(id.component.java_to_string_utf16()); text.extend("}'".encode_utf16());
                self.log_units(5, &text)?; return Ok(None);
            };
            // XmlBlock.Parser.close is the original void/idempotent release.
            // This explicit finally also runs after a logging/label failure.
            let result = (|| {
                let node = loop {
                    let event = parser.next_event_classified().map_err(|error| error.into_callback_failure())?;
                    if event.event_type == 1 || event.event_type == 2 { break event.name; }
                };
                if node.as_deref() != Some("appwidget-provider") {
                    self.log_units(5, &component_message("Meta-data does not start with appwidget-provider tag for AppWidget provider ", id, ""))?;
                    return Ok(None);
                }
                let mut info = AppWidgetProviderInfo { provider: Some(Arc::new(id.component.clone())),
                    provider_info: Some(receiver.clone()), ..Default::default() };
                let resources = {
                    let _identity = BinderCallingIdentity::clear();
                    // This SECOND ApplicationInfo query is original, flags=0;
                    // getResourcesForApplication consumes that exact result.
                    let app = manager.application_info_as_user_classified(
                        &utf8(receiver.component.package_utf16())?, 0, id.uid / 100_000)?;
                    let app = app.resources.ok_or_else(|| native_framework::native_handler_runtime::CallbackFailure::new(
                        std::io::Error::new(std::io::ErrorKind::Unsupported,
                            "Widget ApplicationInfo lacks its actual Package resource carrier")))?;
                    manager.resources_for_resolved_application(&app)?
                };
                self.parse_provider_attributes(&manager, &receiver, id, &resources, &mut parser, &mut info)?;
                Ok(Some(info))
            })();
            parser.close(); result
        })();
        match result {
            Err(original) if [throwable::CatchMembership::IOException, throwable::CatchMembership::NameNotFound,
                throwable::CatchMembership::XmlPullParser].into_iter().any(|kind|
                    throwable::has_catch_membership(&original, kind)) => {
                self.log_exception_units(5, &component_message("XML parsing failed for AppWidget provider ", id, ""), &original)?;
                Ok(None)
            },
            other => other,
        }
    }
    fn parse_provider_attributes(&self, manager: &native_framework::native_context_impl::NativeContextPackageManager,
        receiver: &Arc<ProviderActivityInfo>, id: &ProviderId,
        resources: &native_framework::native_system_resources_client::PackageResources,
        parser: &mut XmlResourceParser, info: &mut AppWidgetProviderInfo) -> Result<()> {
        let mut sa = resources.obtain_attributes_classified(parser, &APPWIDGETPROVIDERINFO)?;
        info.min_width = sa.peek_value_data(APPWIDGETPROVIDERINFO_MINWIDTH)?.unwrap_or(0);
        info.min_height = sa.peek_value_data(APPWIDGETPROVIDERINFO_MINHEIGHT)?.unwrap_or(0);
        info.min_resize_width = sa.peek_value_data(APPWIDGETPROVIDERINFO_MINRESIZEWIDTH)?.unwrap_or(info.min_width);
        info.min_resize_height = sa.peek_value_data(APPWIDGETPROVIDERINFO_MINRESIZEHEIGHT)?.unwrap_or(info.min_height);
        info.max_resize_width = sa.peek_value_data(APPWIDGETPROVIDERINFO_MAXRESIZEWIDTH)?.unwrap_or(0);
        info.max_resize_height = sa.peek_value_data(APPWIDGETPROVIDERINFO_MAXRESIZEHEIGHT)?.unwrap_or(0);
        info.target_cell_width = sa.get_int_classified(APPWIDGETPROVIDERINFO_TARGETCELLWIDTH, 0)?;
        info.target_cell_height = sa.get_int_classified(APPWIDGETPROVIDERINFO_TARGETCELLHEIGHT, 0)?;
        info.update_period_millis = sa.get_int_classified(APPWIDGETPROVIDERINFO_UPDATEPERIODMILLIS, 0)?;
        info.initial_layout = sa.get_resource_id_classified(APPWIDGETPROVIDERINFO_INITIALLAYOUT, 0)?;
        info.initial_keyguard_layout = sa.get_resource_id_classified(APPWIDGETPROVIDERINFO_INITIALKEYGUARDLAYOUT, 0)?;
        if let Some(class) = sa.get_string_classified(APPWIDGETPROVIDERINFO_CONFIGURE)? {
            info.configure = Some(Utf16ComponentName::from_utf16(id.component.package_utf16().to_vec(), class.to_utf16_vec()));
        }
        info.label = Some(manager.resolved_widget_receiver_label(receiver)?
            .ok_or_else(throwable::null_pointer_failure)?);
        info.icon = receiver.icon_resource();
        info.preview_image = sa.get_resource_id_classified(APPWIDGETPROVIDERINFO_PREVIEWIMAGE, 0)?;
        info.preview_layout = sa.get_resource_id_classified(APPWIDGETPROVIDERINFO_PREVIEWLAYOUT, 0)?;
        info.auto_advance_view_id = sa.get_resource_id_classified(APPWIDGETPROVIDERINFO_AUTOADVANCEVIEWID, -1)?;
        info.resize_mode = sa.get_int_classified(APPWIDGETPROVIDERINFO_RESIZEMODE, 0)?;
        info.widget_category = sa.get_int_classified(APPWIDGETPROVIDERINFO_WIDGETCATEGORY, 1)?;
        info.widget_features = sa.get_int_classified(APPWIDGETPROVIDERINFO_WIDGETFEATURES, 0)?;
        info.description_resource = sa.get_resource_id_classified(APPWIDGETPROVIDERINFO_DESCRIPTION, 0)?;
        // No finally-recycle: the original recycles only after all assignments.
        sa.recycle_classified()?; Ok(())
    }
}
