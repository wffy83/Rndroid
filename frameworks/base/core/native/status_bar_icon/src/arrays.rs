// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Typed-array views used by the original status-bar AIDL. The array allocation
//! and each mutable element remain the Framework objects; views only retain them.
use crate::native_status_bar_icon::register_result::ReferenceArray;
use binder::binder_impl::BorrowedParcel;
use crate::native_appearance_region::AppearanceRegion;
use native_handler_runtime::CallbackFailure;
use crate::native_letterbox_details::LetterboxDetails;
use crate::native_parcel_owner::{parcelable::Creator, typed};
use std::sync::{Arc, Mutex};

macro_rules! array_view {
    ($name:ident, $element:ty, $creator:ident) => {
        /// Same fixed-size nullable-element array, shared with its original owner.
        /// array / shared member / original Parcelable array / final alias.
        #[derive(Clone)]
        pub struct $name(pub ReferenceArray<$element>);

        impl $name {
            /// Original declaring CREATOR.newArray allocation.
            pub fn new_array(size: i32) -> Result<Self, CallbackFailure> {
                $creator.new_array(size).map(Self)
            }
            /// Original createTypedArray, including allocation before reading elements.
            pub fn from_parcel(source: &BorrowedParcel<'_>)
                -> Result<Option<Self>, CallbackFailure> {
                typed::create_typed_array(&mut &*source, Some(&$creator),
                    &|array: &mut ReferenceArray<$element>, index, value| {
                        array.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                            [index as usize] = value;
                        Ok(())
                    }).map(|array| array.map(Self))
            }

            /// Original writeTypedArray: each element is retained for its own writer,
            /// with no array storage guard spanning Parcelable callbacks.
            pub fn write_optional_to_parcel(value: Option<&Self>,
                destination: &mut BorrowedParcel<'_>, flags: i32)
                -> Result<(), CallbackFailure> {
                typed::write_typed_array(destination, value.map(|value| &value.0), flags,
                    &|array| Ok(array.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len() as i32),
                    &|array, index| Ok(array.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        [index as usize].clone()),
                    &|value, destination, flags| value.write_to_parcel(destination, flags))
            }
        }

        struct $creator;
        impl Creator<&BorrowedParcel<'_>> for $creator {
            type Value = Arc<$element>;
            type Array = ReferenceArray<$element>;
            type Error = CallbackFailure;

            fn create_from_parcel(&self, source: &mut &BorrowedParcel<'_>)
                -> Result<Self::Value, Self::Error> {
                <$element>::from_parcel(source).map(Arc::new)
            }

            fn new_array(&self, size: i32) -> Result<Self::Array, Self::Error> {
                if size < 0 {
                    return Err(native_throwable_sdk::negative_array_size_message(Some(
                        &size.to_string().encode_utf16().collect::<Vec<_>>())));
                }
                let mut elements = Vec::new();
                elements.try_reserve_exact(size as usize)
                    .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                elements.resize_with(size as usize, || None);
                Ok(Arc::new(Mutex::new(elements.into_boxed_slice())))
            }
        }
    };
}

array_view!(AppearanceRegions, AppearanceRegion, AppearanceRegionCreator);
array_view!(Letterboxes, LetterboxDetails, LetterboxDetailsCreator);
