// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android.text.Annotation ParcelableSpan value, in the same text
//! package. Its original Strings and nullable fields are not Resource copies.
use crate::native_spannable::{ParcelableSpan, SpanObject};
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use std::{any::Any, sync::Arc};

/// Original Annotation allocation with same immutable String fields.
pub struct Annotation { key: Option<Arc<Vec<u16>>>, value: Option<Arc<Vec<u16>>> }
impl Annotation {
    /// Original two-String constructor accepts null fields without dereference.
    pub fn new(key: Option<Arc<Vec<u16>>>, value: Option<Arc<Vec<u16>>>) -> Arc<Self> {
        Arc::new(Self { key, value })
    }
    /// Original Parcel constructor reads key then value from the SAME cursor.
    pub fn from_parcel(source: Option<&BorrowedParcel<'_>>) -> Result<Arc<Self>, CallbackFailure> {
        let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let key = proxy::read_string16_original(source)?.map(Arc::new);
        let value = proxy::read_string16_original(source)?.map(Arc::new);
        Ok(Self::new(key, value))
    }
    /// Same original getKey String identity, including null.
    pub fn key(&self) -> Option<Arc<Vec<u16>>> { self.key.clone() }
    /// Same original getValue String identity, including null.
    pub fn value(&self) -> Option<Arc<Vec<u16>>> { self.value.clone() }
    /// Original describeContents has no fields/Parcel reads.
    pub fn describe_contents(&self) -> i32 { 0 }
}
impl ParcelableSpan for Annotation {
    fn simple_class_name(&self) -> &str { "Annotation" }
    fn span_type_id(&self) -> Result<i32, CallbackFailure> { Ok(18) }
    fn write_to_parcel_internal(&self, destination: Option<&mut BorrowedParcel<'_>>, _flags: i32)
        -> Result<(), CallbackFailure> {
        let destination = destination.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        proxy::write_string16(destination, self.key.as_deref().map(Vec::as_slice))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        proxy::write_string16(destination, self.value.as_deref().map(Vec::as_slice))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
}
impl SpanObject for Annotation {
    fn as_any(&self) -> &dyn Any { self }
    fn parcelable_span(&self) -> Option<&dyn ParcelableSpan> { Some(self) }
}
