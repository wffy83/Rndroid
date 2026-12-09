// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AllCapsTransformationMethod, on the same View/Text/Locale objects.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{TransformationMethod, TransformationMethod2, TransformationFocus};
use native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;
use crate::native_spannable::{SpanObject, TextLease, TextRef};
use crate::native_view::{ViewContext, ViewObject};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

/// Original class fields; Locale is captured from THIS Context's configuration,
/// not FORMAT/default/system Resources or a reconstructed language tag.
pub struct AllCapsTransformationMethod { enabled: AtomicBool, locale: Option<LocaleValue> }
impl AllCapsTransformationMethod {
    /// Original constructor has no extra default-locale/service lookup.
    /// # Safety
    /// Same actual Context/component/source lives through its virtual Resources
    /// read and the original retained Configuration/LocaleList operations.
    pub unsafe fn new(context: Option<&dyn ViewContext>) -> Result<Arc<Self>, CallbackFailure> {
        let context = context.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let configuration = resources.configuration()?;
        let locales = configuration.locales()?;
        Ok(Arc::new(Self { enabled: AtomicBool::new(false), locale: locales.get(0) }))
    }
}
impl SpanObject for AllCapsTransformationMethod {
    fn as_any(&self) -> &dyn std::any::Any { self }
}
impl TransformationMethod for AllCapsTransformationMethod {
    fn get_transformation(&self, source: Option<TextRef>, view: Option<&dyn ViewObject>)
        -> Result<Option<TextLease>, CallbackFailure> {
        if !self.enabled.load(Ordering::Relaxed) {
            crate::native_log_output::warning_nullable(0,
                Some(&"AllCapsTransformationMethod".to_utf16_vec()),
                Some(&"Caller did not enable length changes; not transforming text".to_utf16_vec()))?;
            return Ok(source.as_ref().map(|source| source.rooted()));
        }
        let source = match source { None => return Ok(None), Some(source) => source };
        // Original instanceof TextView, THEN getTextLocale, preserving nullable
        // override and actual getter CF. No locale read occurs for a base View.
        let locale = view.and_then(ViewObject::text_locale_view).map(|view| view.text_locale()).transpose()?.flatten();
        let locale = locale.as_ref().or(self.locale.as_ref());
        let copy_spans = source.text().spanned().is_some();
        crate::native_text_utils::to_upper_case(locale, Some(&source), copy_spans).map(Some)
    }
    fn on_focus_changed(&self, _arguments: TransformationFocus<'_>) -> Result<(), CallbackFailure> {
        // Original class body is empty; no focus/rect/Context dereference.
        Ok(())
    }
    fn method2(&self) -> Option<&dyn TransformationMethod2> { Some(self) }
}
impl TransformationMethod2 for AllCapsTransformationMethod {
    fn set_length_changes_allowed(&self, allowed: bool) -> Result<(), CallbackFailure> {
        self.enabled.store(allowed, Ordering::Relaxed); Ok(())
    }
}
