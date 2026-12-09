// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Context PackageManager input projection from the same Framework objects.
//! The field lock and temporary strong pin end before any resolver or Binder call.
use super::{context_failure, native_intent, native_intent_sdk_owner, CallbackFailure, Reference};

fn text(value:&[u16])->Result<String,CallbackFailure>{String::from_utf16(value).map_err(|error|
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,error)))}
fn optional(value:&Option<Vec<u16>>)->Result<Option<String>,CallbackFailure>{value.as_deref().map(text).transpose()}
pub(in crate::native_context_impl) fn component(reference:&Reference)->Result<crate::native_intent::ComponentName,CallbackFailure>{
    let value=crate::native_intent::component_reference::ComponentReference::from_borrowed_reference(reference)?;
    Ok(crate::native_intent::ComponentName::new(text(&value.package_utf16()?)?,text(&value.class_utf16()?)?))
}

pub(super) unsafe fn intent(reference: &Reference) -> Result<native_intent::Intent, CallbackFailure> {
    let source = native_intent_sdk_owner::original(reference)?;
    let source = source.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    intent_value(&source)
}
/// Activity resolution uses the original Intent for MIME resolution and de-duplication,
/// then lets Computer select its filter Intent.
pub(in crate::native_context_impl) struct ActivityOptionInput {
    pub original: native_intent::Intent,
    pub selector: Option<native_intent::Intent>,
    pub data_uri: Option<std::sync::Arc<crate::native_uri::Uri>>,
}

pub(in crate::native_context_impl) unsafe fn activity_option(reference: &Reference)
    -> Result<ActivityOptionInput, CallbackFailure> {
    let source = native_intent_sdk_owner::original(reference)?;
    let source = source.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    Ok(ActivityOptionInput {
        original: intent_value(&source)?,
        selector: source.selector.as_deref().map(|selection| intent_value(selection)).transpose()?,
        data_uri: source.value.data_uri.clone(),
    })
}
/// The receiver projection keeps the old selector rejection before the query.
/// Its same-object field loan ends before any PackageManager/ContentResolver call.
pub(super) unsafe fn receiver_intent(reference:&Reference)->Result<crate::native_intent::Intent,CallbackFailure>{
    let source=native_intent_sdk_owner::original(reference)?;
    let source=source.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if source.selector.is_some(){return Err(context_failure::boundary(
        "queryBroadcastReceivers selector package projection is not paired"));}
    intent_value(&source)
}

unsafe fn intent_value(source:&native_intent_sdk_owner::Utf16Intent)->Result<crate::native_intent::Intent,CallbackFailure>{
    let value=&source.value;
    let mut result:native_intent::Intent=crate::native_intent::Intent{action:optional(&value.action)?,mime_type:optional(&value.mime_type)?,
        package_name:optional(&value.package_name)?,flags:value.flags,data:value.data.clone(),
        component:value.component.as_ref().map(|value|component(value.as_reference())).transpose()?,
        data_uri:value.data_uri.as_ref().map(|uri|text(&uri.spelling())).transpose()?,..Default::default()};
    for category in value.categories.iter(){result.categories.insert(text(category)?);}
    Ok(result)
}
