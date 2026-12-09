// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android.util sparse-array owners. Each class keeps its own fields
//! and state; shared primitive growth/search helpers own no objects or authority.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_sparse_array;
#[cfg(not(native_framework_libcore))]
extern crate native_array_map_sdk_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_array_set;
#[cfg(not(native_framework_libcore))]
extern crate native_log_wtf;

#[allow(unused_imports)]
use native_utf16::EncodeUtf16 as _;
mod long_array;
mod long_object_owner;
pub use long_array::{LongSparseArray, StringParcelling};
mod long_owner;
mod long_sparse_long_array;
mod scalar_long_array;
pub use long_sparse_long_array::{LongSparseLongArray, LongSparseLongParcelling};
pub mod sparse_double_array;
pub use scalar_long_array::SparseLongArray;
mod time_sparse_array;
pub use time_sparse_array::TimeSparseArray;
mod sparse_set_array;
pub use sparse_set_array::SparseSetArray;
mod sparse_array_map;
pub use sparse_array_map::{SparseArrayMap, TriConsumer};
mod resident;
pub use resident::{ResidentSparseArray, ResidentValue};
mod object_values;
mod object_array;
pub use object_array::{ObjectSparseArray, SparseKey, SparseValue, StringParcel};
/// Original int-key owner; default construction allocates no backing array.
pub type SparseArray<T> = ObjectSparseArray<T, i32>;

use native_handler_runtime::CallbackFailure;
fn builder_failure(error: native_core_oj::native_string_builder::Error) -> CallbackFailure {
    use native_core_oj::native_string_builder::Error;
    match error {
        Error::Allocation(message) => native_throwable_sdk::out_of_memory_message(
            message.as_ref().map(|text| text.to_utf16_vec()).as_deref(),
        ),
        Error::StringBounds(message) => {
            native_throwable_sdk::string_index_out_of_bounds_message(Some(&message.to_utf16_vec()))
        }
        Error::Bounds(message) => {
            native_throwable_sdk::index_out_of_bounds_message(Some(&message.to_utf16_vec()))
        }
        Error::NegativeSize(size) => native_throwable_sdk::negative_array_size_message(Some(
            &size.to_string().to_utf16_vec(),
        )),
        Error::ArrayBounds { length, index } => array_bounds(length, index),
    }
}
fn array_bounds(length: usize, index: i32) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("length={length}; index={index}").to_utf16_vec(),
    ))
}
/// Original GrowingArrayUtils.growSize, including signed overflow.
pub fn grown_size(size: usize) -> Result<usize, CallbackFailure> {
    let grown = crate::native_growing_array_utils::grow_size(size as i32);
    if grown < 0 {
        return Err(native_throwable_sdk::negative_array_size_message(Some(
            &grown.to_string().to_utf16_vec(),
        )));
    }
    Ok(grown as usize)
}

/// The SAME SparseArray.DELETED Object for erased Object-valued API results.
/// Typed consumers cast this ordinary Object at their original call site.
pub fn deleted_object_reference() -> native_application_abi::Reference {
    use std::{
        ffi::c_void,
        sync::{Arc, OnceLock},
    };
    static OBJECT: OnceLock<Arc<()>> = OnceLock::new();
    // API: M:android.util.SparseArray#valueAt(int)
    unsafe extern "C" fn retain(data: *const c_void) {
        Arc::increment_strong_count(data.cast::<()>());
    }
    // API: M:android.util.SparseArray#valueAt(int)
    unsafe extern "C" fn release(data: *const c_void) {
        drop(Arc::from_raw(data.cast::<()>()));
    }
    let object = Arc::clone(OBJECT.get_or_init(|| Arc::new(())));
    unsafe { native_application_abi::Reference::from_raw_parts(
        Arc::into_raw(object).cast(),
        retain,
        release,
    ) }
}

/// Actual inherited Object.toString of the same SparseArray.DELETED sentinel.
/// Object-valued Parcel consumers use this for their original unsupported-type error.
pub fn deleted_object_to_string() -> Result<Vec<u16>, CallbackFailure> {
    native_core_oj::native_java_lang_object::default_to_string(
        "java.lang.Object",
        <i32 as SparseKey>::deleted_hash(),
    )
    .map_err(|_| native_throwable_sdk::out_of_memory_failure())
}

// The original ContainerHelpers algorithm normally operates on a validated
// prefix. Both parcelled long sparse classes also admit MIN_VALUE mSize:
// high=size-1 then wraps positive. Keep its exact checked array access rather
// than indexing a Rust slice and aborting. No Java type/runtime state is added.
fn checked_binary_search<K: SparseKey>(
    keys: &[K],
    size: i32,
    key: K,
) -> Result<i32, CallbackFailure> {
    if size != i32::MIN {
        return Ok(K::binary_search(keys, size, key));
    }
    let (mut low, mut high) = (0_i32, size.wrapping_sub(1));
    while low <= high {
        let mid = ((low.wrapping_add(high) as u32) >> 1) as i32;
        let value = *keys
            .get(mid as usize)
            .ok_or_else(|| array_bounds(keys.len(), mid))?;
        match value.cmp(&key) {
            std::cmp::Ordering::Less => low = mid.wrapping_add(1),
            std::cmp::Ordering::Greater => high = mid.wrapping_sub(1),
            std::cmp::Ordering::Equal => return Ok(mid),
        }
    }
    Ok(!low)
}
