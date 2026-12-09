// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ViewCapture.mListeners remains the original Core ArrayList; its elements
//! own the WindowListener objects directly.
use super::WindowListener;
use native_application_abi::Reference;
use native_array_list_client::{ResidentArrayList, ResidentObjectValue};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

pub(crate) struct Listeners { values: ResidentArrayList }
fn reference(value: &Arc<WindowListener>) -> Reference { unsafe { Reference::from_raw_parts(Arc::into_raw(value.clone()).cast(), retain, release) } }
// API: M:java.util.Collection#add(E)
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<WindowListener>()); }
// API: M:java.util.Collection#add(E)
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<WindowListener>())); }
unsafe fn object(value: &ResidentObjectValue) -> Arc<WindowListener> {
    // This private original list has one constructor-issued finite value family;
    // no public arbitrary-reference insertion or generic address type test exists.
    let data = value.as_reference().as_ptr().cast::<WindowListener>();
    Arc::increment_strong_count(data); Arc::from_raw(data)
}
impl Listeners {
    pub(crate) unsafe fn new() -> Result<Self, CallbackFailure> {
        Ok(Self { values: ResidentArrayList::new()? })
    }
    pub(crate) unsafe fn add(&self, value: &Arc<WindowListener>) -> Result<(), CallbackFailure> {
        let actual = reference(value);
        self.values.add_resident(Some(&actual), Arc::as_ptr(value) as usize as u64)
            .map(drop)
    }
    pub(crate) unsafe fn remove(&self, value: &Arc<WindowListener>) -> Result<(), CallbackFailure> {
        let index = self.values.index_of_identity(Some(Arc::as_ptr(value) as usize as u64))?;
        if index < 0 { return Ok(()); }
        let removed = self.values.remove_resident(index)?;
        drop(removed);
        Ok(())
    }
    /// Original ArrayList.forEach, not an APP snapshot or iterator with a missed
    /// final modCount check. Each active callback's owner is held through CF.
    pub(crate) unsafe fn for_each(&self, mut action: impl FnMut(&Arc<WindowListener>) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        self.values.for_each_resident(&mut |value| {
            let value = value.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let object = object(value);
            action(&object)
        })
    }
}
