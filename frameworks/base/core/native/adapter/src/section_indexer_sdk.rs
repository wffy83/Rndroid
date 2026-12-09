// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/SectionIndexer.java
//   Copyright (C) 2008 The Android Open Source Project

//! APP SectionIndexer callbacks on their original adapter's thread.
use super::super::{
    callback_owner::DeclaredCallback,
    section_indexer::{SectionIndexer, Sections},
    Result,
};
use super::{abi, callback_result, item};
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::c_void,
    ptr,
    sync::{Arc, Mutex},
};

struct DeclaredSections(DeclaredCallback<abi::SectionIndexer>);

pub(super) fn bind(input: &abi::SectionIndexer) -> Result<Box<dyn SectionIndexer>> {
    // The image loader keeps executing code mapped for this process. The callback
    // instance itself is retained and retired exclusively by its owning thread.
    let local = DeclaredCallback::bind(abi::SectionIndexer {
        instance: input.instance.clone(),
        sections: input.sections,
        position_for_section: input.position_for_section,
        section_for_position: input.section_for_position,
    }).map_err(CallbackFailure::new)?;
    Ok(Box::new(DeclaredSections(local)))
}

impl DeclaredSections {
    fn index(
        &self,
        index: i32,
        select: impl FnOnce(&abi::SectionIndexer) -> abi::SectionIndex,
    ) -> Result<i32> {
        self.0
            .with(|callbacks| {
                let mut result = 0;
                let callback = select(callbacks);
                callback_result(unsafe {
                    callback(callbacks.instance.as_ptr(), index, &mut result)
                })?;
                Ok(result)
            })
            .map_err(CallbackFailure::new)?
    }
}

impl SectionIndexer for DeclaredSections {
    fn sections(&self) -> Result<Option<Sections>> {
        let mut result: Option<Sections> = None;
        self.0
            .with(|callbacks| {
                callback_result(unsafe {
                    (callbacks.sections)(
                        callbacks.instance.as_ptr(),
                        ptr::from_mut(&mut result).cast(),
                        receive,
                    )
                })
            })
            .map_err(CallbackFailure::new)??;
        Ok(result)
    }

    fn position_for_section(&self, section: i32) -> Result<i32> {
        self.index(section, |callbacks| callbacks.position_for_section)
    }

    fn section_for_position(&self, position: i32) -> Result<i32> {
        self.index(position, |callbacks| callbacks.section_for_position)
    }
}

// API: M:android.widget.SectionIndexer#getSections()
unsafe extern "C" fn receive(
    output: *mut c_void,
    values: *const abi::Item,
    count: usize,
) -> *mut c_void {
    let result = (|| {
        if values.is_null() {
            return Ok(());
        }
        let mut labels = Vec::new();
        labels
            .try_reserve_exact(count)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for label in unsafe { std::slice::from_raw_parts(values, count) } {
            labels.push(unsafe { item(label)? });
        }
        unsafe {
            *output.cast::<Option<Sections>>() = Some(Arc::new(Mutex::new(labels)));
        }
        Ok(())
    })();
    super::finish(result)
}
