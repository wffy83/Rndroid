// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/SectionIndexer.java
//   Copyright (C) 2008 The Android Open Source Project

//! Safe APP SectionIndexer declarations for list adapters.
#![deny(unsafe_op_in_unsafe_fn)]

use super::{abi, Item, ItemValue};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::c_void,
    panic::{catch_unwind, AssertUnwindSafe},
    ptr,
    rc::Rc,
};

/// Section names and positions supplied by a ListAdapter for fast scrolling.
pub trait SectionIndexer: 'static {
    /// The ordered original objects whose text represents the sections.
    fn sections(&self) -> Result<Option<Vec<Option<ItemValue>>>, CallbackFailure>;
    /// The first adapter position belonging to a section.
    fn position_for_section(&self, section: i32) -> Result<i32, CallbackFailure>;
    /// The section index corresponding to an adapter position.
    fn section_for_position(&self, position: i32) -> Result<i32, CallbackFailure>;
}

pub(super) fn declaration<T: SectionIndexer>(source: Rc<T>) -> abi::SectionIndexer {
    let instance = Rc::into_raw(source).cast();
    abi::SectionIndexer {
        instance: unsafe { Reference::from_raw_parts(instance, retain::<T>, release::<T>) },
        sections: sections::<T>,
        position_for_section: position_for_section::<T>,
        section_for_position: section_for_position::<T>,
    }
}

// API: M:android.widget.SectionIndexer#getSections()
unsafe extern "C" fn retain<T>(source: *const c_void) {
    unsafe { Rc::increment_strong_count(source.cast::<T>()) };
}

// API: M:android.widget.SectionIndexer#getSections()
unsafe extern "C" fn release<T>(source: *const c_void) {
    drop(unsafe { Rc::from_raw(source.cast::<T>()) });
}

fn invoke(callback: impl FnOnce() -> Result<(), CallbackFailure>) -> *mut c_void {
    catch_unwind(AssertUnwindSafe(callback))
        .unwrap_or_else(|_| {
            Err(CallbackFailure::new(std::io::Error::other(
                "SectionIndexer callback panicked",
            )))
        })
        .err()
        .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: M:android.widget.SectionIndexer#getSections()
unsafe extern "C" fn sections<T: SectionIndexer>(
    source: *const c_void,
    output: *mut c_void,
    receive: abi::SectionReceiver,
) -> *mut c_void {
    let source = unsafe { &*source.cast::<T>() };
    invoke(|| {
        let Some(labels) = source.sections()? else {
            return Ok(());
        };
        let mut loans = Vec::new();
        loans
            .try_reserve_exact(labels.len())
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        loans.extend(labels.iter().map(|label| {
            Item::abi(label.as_ref().map(|label| match label {
                ItemValue::Object(value) => Item::Object(value),
                ItemValue::Text(value) => Item::Text(value),
            }))
        }));
        let result = unsafe { receive(output, loans.as_ptr(), loans.len()) };
        if result.is_null() {
            Ok(())
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(result) })
        }
    })
}

// API: M:android.widget.SectionIndexer#getPositionForSection(int)
unsafe extern "C" fn position_for_section<T: SectionIndexer>(
    source: *const c_void,
    section: i32,
    output: *mut i32,
) -> *mut c_void {
    let source = unsafe { &*source.cast::<T>() };
    invoke(|| {
        unsafe { output.write(source.position_for_section(section)?) };
        Ok(())
    })
}

// API: M:android.widget.SectionIndexer#getSectionForPosition(int)
unsafe extern "C" fn section_for_position<T: SectionIndexer>(
    source: *const c_void,
    position: i32,
    output: *mut i32,
) -> *mut c_void {
    let source = unsafe { &*source.cast::<T>() };
    invoke(|| {
        unsafe { output.write(source.section_for_position(position)?) };
        Ok(())
    })
}
