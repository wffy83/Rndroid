// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/View.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/java/android/widget/ListView.java
//   Copyright (C) 2006 The Android Open Source Project

//! View's actual mTag field. No model/type registry or business data lives here.
use super::{object_abi::Object, object_owner, sdk::receiver,
    tag_value::{Equals, LocalTag, SharedTag, Value}, view_tag_target::ViewTagTarget,
    View, ViewReference, ViewTag};
use crate::native_handler_runtime_owner::OwnerLocalValue;
use crate::native_spannable::{self, PlainText, TextLease};
use native_application_abi::{Reference, ReferenceClass, SharedReference};
use native_handler_runtime::{CallbackFailure, LooperError};
use std::ffi::c_void;

#[derive(Clone)]
pub(super) enum StoredTag {
    Shared(SharedTag),
    Local(OwnerLocalValue<LocalTag>),
    View(ViewTagTarget),
}

impl View {
    /// The original tag stays strongly owned until it is replaced or the View
    /// retires. Replacing it releases the previous value outside the field lock.
    pub(crate) fn set_tag(&self, tag: Option<ViewTag>) -> Result<(), CallbackFailure> {
        let tag = match tag {
            Some(ViewTag(Value::Shared(value))) => Some(StoredTag::Shared(value)),
            Some(ViewTag(Value::Local(value))) => Some(StoredTag::Local(
                OwnerLocalValue::bind(value, None)
                    .map_err(|_| CallbackFailure::new(LooperError::WrongThread))?,
            )),
            Some(ViewTag(Value::View(value, _))) => {
                // This tag variant uses the original independent View result
                // lease, and the owner verifies its class before interpreting it.
                let target = unsafe { ViewReference::from_borrowed_reference(&value) }
                    .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
                Some(StoredTag::View(ViewTagTarget::capture(self, target)?))
            }
            None => None,
        };
        let previous = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut fields.tag, tag)
        };
        drop(previous);
        Ok(())
    }

    /// The original object, rooted as a local SDK result only on its Looper.
    pub(crate) fn tag_object(&self) -> Result<Option<ViewTag>, CallbackFailure> {
        let tag = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tag.clone();
        match tag {
            Some(StoredTag::Shared(tag)) => Ok(Some(ViewTag(Value::Shared(tag)))),
            Some(StoredTag::Local(tag)) => tag.with(|value| Some(ViewTag(Value::Local(value.clone()))))
                .map_err(CallbackFailure::new),
            Some(StoredTag::View(tag)) => Ok(tag.reference()?
                .map(|(view, identity)| ViewTag(Value::View(view, identity)))),
            None => Ok(None),
        }
    }
}

impl ViewTag {
    pub(super) fn from_xml_text(text: TextLease) -> Result<Self, CallbackFailure> {
        if text.text().as_any().is::<PlainText>() {
            let value = text.text().string_value()?;
            return Ok(Self::from_string(
                crate::native_core_oj::native_java_lang_string::value::into_sdk(value),
            ));
        }
        // getText on the original resource holds the actual immutable styled
        // sequence. The canonical SDK reference retains that same allocation.
        let value = unsafe { SharedReference::from_owned(native_spannable::sdk::reference(text)) };
        Ok(Self::styled_text(value))
    }

    /// The query's original equals may run on null and foreign candidates.
    /// The caller already released the View field guard.
    pub(super) fn equals(&self, other: Option<&Self>) -> Result<bool, CallbackFailure> {
        match &self.0 {
            Value::Shared(SharedTag::String(query)) => Ok(other.and_then(Self::as_string)
                .is_some_and(|candidate| query.units() == candidate.units())),
            Value::Shared(SharedTag::Object(query, class, equals)) =>
                self.compare_object(query.as_reference(), *class, *equals, other),
            Value::Local(query) => self.compare_object(&query.value, query.class, query.equals, other),
            Value::View(_, identity) => Ok(matches!(other, Some(ViewTag(Value::View(_, other))) if identity == other)),
            Value::Shared(SharedTag::StyledText(query)) => {
                // Only the original XML text owner constructs this variant.
                let query = unsafe { native_spannable::sdk::acquire(query.as_reference())? };
                let candidate = other.and_then(Self::styled_text_reference)
                    .map(|text| unsafe { native_spannable::sdk::acquire(text) }).transpose()?;
                native_spannable::text_object::equals(&query, candidate.as_ref())
            }
        }
    }

    fn compare_object(&self, query: &Reference, class: ReferenceClass, equals: Option<Equals>,
        other: Option<&Self>) -> Result<bool, CallbackFailure> {
        let Some(equals) = equals else {
            return Ok(other.and_then(Self::reference).is_some_and(|other| query.same_allocation(other)));
        };
        let mut matched = false;
        let failure = unsafe { equals(class, self, other, &mut matched) };
        if failure.is_null() { Ok(matched) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
/// # Safety
/// The tag is null or a borrowed original value on its issuing thread.
// API: M:android.view.View#setTag(Object)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_tag(view: *const Reference, tag: *const ViewTag) -> *mut c_void {
    let result = (|| {
        let view = unsafe { receiver(view)? };
        object_owner::check_ui_owner(view.view())?;
        view.view().set_tag(unsafe { tag.as_ref() }.cloned())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original View caller; output is initialized only for a nonnull result.
// API: M:android.view.View#getTag()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_get_tag(view: *const Reference,
    present: &mut bool, output: *mut ViewTag) -> *mut c_void {
    let result = (|| {
        let view = unsafe { receiver(view)? };
        object_owner::check_ui_owner(view.view())?;
        let tag = view.view().tag_object()?;
        *present = tag.is_some();
        if let Some(tag) = tag {
            unsafe { output.write(tag) };
        }
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// View and nullable tag stay live through the synchronous lookup. The
/// writable output is initialized only when the original search finds a View.
// API: M:android.view.View#findViewWithTag(Object)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_find_view_with_tag(view: *const Reference,
    tag: Option<&ViewTag>, present: &mut bool, output: *mut Object) -> *mut c_void {
    let result = (|| {
        let view = unsafe { receiver(view)? };
        object_owner::check_ui_owner(view.view())?;
        let found = view.find_view_with_tag(tag)?;
        *present = found.is_some();
        if let Some(found) = found {
            unsafe { output.write(object_owner::result(found)) };
        }
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
