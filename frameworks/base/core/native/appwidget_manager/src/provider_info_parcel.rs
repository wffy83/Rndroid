// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Paired Native AppWidgetProviderInfo Parcel body. Raw Widget fields retain
//! original read/write order; receiver facts use Package's existing Native
//! ActivityInfo carrier, not a Java class-loader or an APP business-code copy.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_appwidget_manager_client::provider_info::{AppWidgetProviderInfo, MetadataValue, ProviderActivityInfo,
    ProviderInfoAllocation};
use binder::{binder_impl::BorrowedParcel, Status};
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use native_handler_runtime::CallbackFailure;
use crate::native_intent::Utf16ComponentName;
use crate::native_package_client::{ReceiverResolveInfo, ServiceMetaData};
use std::sync::Arc;

type Result<T> = std::result::Result<T, CallbackFailure>;
fn utf8(units: &[u16]) -> Result<String> {
    String::from_utf16(units).map_err(|original| CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Unsupported, format!("Package's existing receiver String carrier is not paired for UTF-16: {original}"))))
}
pub(in crate::native_appwidget_manager_client) fn write_component(parcel: &mut BorrowedParcel<'_>, value: Option<&Utf16ComponentName>) -> Result<()> {
    proxy::write_int(parcel, i32::from(value.is_some())).map_err(status_to_callback_failure)?;
    if let Some(value) = value {
        proxy::write_string16(parcel, Some(value.package_utf16())).map_err(status_to_callback_failure)?;
        proxy::write_string16(parcel, Some(value.class_utf16())).map_err(status_to_callback_failure)?;
    }
    Ok(())
}
pub(in crate::native_appwidget_manager_client) fn read_component(parcel: &BorrowedParcel<'_>) -> Result<Option<Utf16ComponentName>> {
    if proxy::read_int(parcel) == 0 { return Ok(None); }
    let package = proxy::read_string16(parcel).ok_or_else(|| native_throwable_sdk::null_pointer_message(
        Some(&"package name is null".to_utf16_vec())))?;
    let class = proxy::read_string16(parcel).ok_or_else(|| native_throwable_sdk::null_pointer_message(
        Some(&"class name is null".to_utf16_vec())))?;
    Ok(Some(Utf16ComponentName::from_utf16(package, class)))
}
fn receiver_row(info: &ProviderActivityInfo) -> Result<ReceiverResolveInfo> {
    let metadata = info.metadata.as_ref().map(|entries| entries.iter().map(|(name, value)| {
        let (kind, bits, text) = match value {
            MetadataValue::String(value) => (0, 0, utf8(value)?),
            MetadataValue::Boolean(value) => (1, i64::from(*value), String::new()),
            MetadataValue::Integer(value) => (2, i64::from(*value), String::new()),
            MetadataValue::Float(value) => (3, i64::from(*value), String::new()),
            MetadataValue::Resource(value) => (4, i64::from(*value as u32), String::new()),
        };
        Ok(ServiceMetaData { name: utf8(name)?, kind, text, bits })
    }).collect::<Result<Vec<_>>>()).transpose()?.unwrap_or_default();
    Ok(ReceiverResolveInfo {
        packageName: utf8(info.component.package_utf16())?, className: utf8(info.component.class_utf16())?,
        flags: info.flags, directBootAware: info.direct_boot_aware, metadataPresent: info.metadata.is_some(), metadata,
        applicationFlags: info.application_flags, applicationResources: info.application_resources.clone(),
        labelResourceId: info.label_resource, nonLocalizedLabel: info.nonlocalized_label.as_ref().map(|value| utf8(value)).transpose()?,
        applicationLabelResourceId: info.application_label_resource,
        applicationNonLocalizedLabel: info.application_nonlocalized_label.as_ref().map(|value| utf8(value)).transpose()?,
        iconResourceId: info.icon, applicationIconResourceId: info.application_icon,
    })
}
impl crate::native_parceled_list_slice::ParcelableElement for ProviderInfoAllocation {
    fn class_name() -> &'static str { "android.appwidget.AppWidgetProviderInfo" }
    fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, _flags: i32) -> Result<()> {
        // No whole-info snapshot at service return or Parcel ingress. Every
        // field is read when this same object reaches its original write.
        let provider = self.read(|info| info.provider.clone());
        write_component(parcel, provider.as_deref())?;
        macro_rules! integer { ($field:ident) => {
            proxy::write_int(parcel, self.read(|info| info.$field)).map_err(status_to_callback_failure)?;
        }; }
        integer!(min_width); integer!(min_height); integer!(min_resize_width); integer!(min_resize_height);
        integer!(max_resize_width); integer!(max_resize_height); integer!(target_cell_width); integer!(target_cell_height);
        integer!(update_period_millis); integer!(initial_layout); integer!(initial_keyguard_layout);
        let configure = self.read(|info| info.configure.clone());
        write_component(parcel, configure.as_ref())?;
        let label = self.read(|info| info.label.clone());
        proxy::write_string16(parcel, label.as_deref().map(Vec::as_slice)).map_err(status_to_callback_failure)?;
        integer!(icon); integer!(preview_image); integer!(preview_layout); integer!(auto_advance_view_id);
        integer!(resize_mode); integer!(widget_category);
        let receiver = self.read(|info| info.provider_info.clone());
        proxy::write_int(parcel, i32::from(receiver.is_some())).map_err(status_to_callback_failure)?;
        if let Some(receiver) = receiver {
            parcel.write(&receiver_row(&receiver)?).map_err(|status| status_to_callback_failure(Status::from(status)))?;
        }
        integer!(widget_features); integer!(description_resource);
        proxy::write_int(parcel, i32::from(self.read(|info| info.extended_from_app_widget_provider)))
            .map_err(status_to_callback_failure)
    }
    fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Option<Self>> {
        let defaults = AppWidgetProviderInfo::default();
        // CREATOR is the allocating boundary; subsequent field/API loans
        // retain this same ComponentName and its immutable fields.
        let provider = read_component(parcel)?.map(Arc::new);
        let mut info = AppWidgetProviderInfo { provider, ..defaults };
        macro_rules! integer { ($field:ident) => { info.$field = proxy::read_int(parcel); }; }
        integer!(min_width); integer!(min_height); integer!(min_resize_width); integer!(min_resize_height);
        integer!(max_resize_width); integer!(max_resize_height); integer!(target_cell_width); integer!(target_cell_height);
        integer!(update_period_millis); integer!(initial_layout); integer!(initial_keyguard_layout);
        info.configure = read_component(parcel)?;
        info.label = proxy::read_string16(parcel).map(Arc::new);
        integer!(icon); integer!(preview_image); integer!(preview_layout); integer!(auto_advance_view_id);
        integer!(resize_mode); integer!(widget_category);
        if proxy::read_int(parcel) != 0 {
            let row = parcel.read::<ReceiverResolveInfo>().map_err(|status| status_to_callback_failure(Status::from(status)))?;
            info.provider_info = Some(Arc::new(ProviderActivityInfo::from_package(row)?));
        }
        integer!(widget_features); integer!(description_resource);
        info.extended_from_app_widget_provider = proxy::read_int(parcel) != 0;
        Ok(Some(ProviderInfoAllocation::from_fields(info)))
    }
}
