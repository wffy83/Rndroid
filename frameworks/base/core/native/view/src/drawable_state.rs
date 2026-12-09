// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View state cache and superclass creators. Mutable arrays retain
//! their identity; field guards end before any original class/child callback.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{View, ViewGroup};
use native_handler_runtime::CallbackFailure;
use crate::native_state_set::DrawableState;
use std::sync::Arc;

/// The concrete class's original onCreateDrawableState during its superclass
/// construction, before the complete allocation is bound. This projection has
/// no outward View lease and is retired at the first complete-class binding.
pub trait InitialDrawableState: Send + Sync {
    /// Same pre-initializer class fields and this same inherited View.
    fn on_create_drawable_state(&self, view: &View, extra_space: i32)
        -> Result<Option<DrawableState>, CallbackFailure>;
    /// Original TextView RTL superclass dispatch before its derived allocation
    /// is bound. This same initial facet records the real pre-initializer
    /// mTextDir write; other Native classes do not claim this override.
    /// # Safety
    /// Same constructor owner, current superclass epoch and complete source.
    unsafe fn text_view_super_rtl(&self, _view: &View, _direction: i32)
        -> Option<Result<(), CallbackFailure>> { None }
    /// Transfer the already written constructor TextView mTextDir into that
    /// same instance's original field initialization, without another callback.
    fn initial_text_direction(&self) -> Option<crate::native_text_layout::TextDirection> { None }
    /// The real TextView super body before its full allocation is bound. Other
    /// constructors do not advertise a TextView receiver merely by class name.
    fn text_view_super_state(&self,_view:&View,_extra_space:i32)
        ->Option<Result<Option<DrawableState>,CallbackFailure>>{None}
}

impl View {
    /// Original TextView super RTL on the still-unbound same constructor facet.
    /// A published but expired allocation cannot fall back to this body.
    /// # Safety
    /// The actual constructor/explicit super caller retains its Context, class
    /// and current partial instance through the callback and failure RETURN.
    pub unsafe fn initial_text_view_rtl(&self, direction: i32) -> Option<Result<(), CallbackFailure>> {
        if self.allocation.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() { return None; }
        let initial = self.initial_drawable_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        initial.and_then(|initial| initial.text_view_super_rtl(self, direction))
    }
    /// Same partial TextView field value, read once by that exact derived
    /// constructor before binding its allocation. This does not replay RTL.
    pub fn initial_text_direction(&self) -> Option<crate::native_text_layout::TextDirection> {
        self.initial_drawable_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(|initial| initial.initial_text_direction())
    }
    /// Same pre-initializer TextView super dispatch, never a fallback for a
    /// completed receiver or another widget class.
    pub fn initial_text_view_state(&self,extra_space:i32)
        ->Option<Result<Option<DrawableState>,CallbackFailure>>{
        let initial=self.initial_drawable_state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        initial.and_then(|initial|initial.text_view_super_state(self,extra_space))
    }
    /// Original final getDrawableState: a non-null clean cache is returned by
    /// identity; otherwise call the actual virtual creator, then publish even
    /// a null result and clear DIRTY. An exception leaves that prefix untouched.
    pub fn drawable_state(&self) -> Result<Option<DrawableState>, CallbackFailure> {
        self.drawable_state_in_source(None)
    }
    // Match the physical receiver and its published construction facet. Field
    // eligibility is prepared separately at the actual operation read.
    pub(super) fn completed_drawable_receiver(&self, source: Option<&super::ViewReference>)
        -> Option<super::ViewReference> {
        source.filter(|source| {
            if !std::ptr::eq(source.view().as_ref(), self) { return false; }
            let bound = self.allocation.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let actual = source.0.current_target().allocation;
            match (bound.as_ref(), actual.as_ref()) {
                (Some(bound), Some(actual)) => std::ptr::eq(bound.as_ptr() as *const (), Arc::as_ptr(actual) as *const ()),
                (None, None) => true,
                _ => false,
            }
        }).cloned()
    }
    /// Same final state getter for native synchronous widget overrides. A
    /// functional Full/Selected loan preserves its exact receiver; only an
    /// independent entry without one obtains a complete source.
    pub fn drawable_state_in_source(&self, source: Option<&super::ViewReadLoan<'_>>)
        -> Result<Option<DrawableState>, CallbackFailure> {
        {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.private_flags & 0x400 == 0 {
                if let Some(state) = &fields.drawable_state { return Ok(Some(state.clone())); }
            }
        }
        let allocation = self.allocation.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().map(|allocation| allocation.upgrade()
                .ok_or_else(|| CallbackFailure::new(super::ReleasedViewAllocation))).transpose()?;
        // Keep the actual receiver and its component/code source through
        // publication and return, not just through the virtual method body.
        let reference = if allocation.is_some() && source.is_none() {
            Some(self.self_reference.upgrade()
                .ok_or_else(|| CallbackFailure::new(super::ReleasedViewAllocation))?.reference()?)
        } else { None };
        let independent = reference.as_ref().map(super::ViewReference::local_read_source).transpose()?;
        let independent = independent.as_ref().map(super::ViewReadLoan::new);
        let read = source.or(independent.as_ref());
        let state = if allocation.is_some() {
            let read = read.ok_or_else(|| super::construction::unpaired("drawable state has no functional receiver"))?;
            if !std::ptr::eq(read.view(), self) {
                return Err(super::construction::unpaired("drawable state read names another View"));
            }
            let selected = read.receiver.allocation()?;
            if Arc::as_ptr(&selected) as *const () != Arc::as_ptr(allocation.as_ref().expect("bound receiver")) as *const () {
                return Err(super::construction::unpaired("drawable state read has another construction facet"));
            }
            selected.on_create_drawable_state(0, Some(read))?
        } else {
            let initial = self.initial_drawable_state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            match initial {
                Some(initial) => initial.on_create_drawable_state(self, 0)?,
                None => self.on_create_drawable_state_super(0)?,
            }
        };
        let previous = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let previous = std::mem::replace(&mut fields.drawable_state, state.clone());
            fields.private_flags &= !0x400;
            previous
        };
        drop(previous);
        Ok(state)
    }

    // Cached and dirty state are finite same-target reads. The actual virtual
    // creator receives that same loan, including a selected child receiver.
    fn drawable_state_in_read(&self, source: &super::ViewReadSource)
        -> Result<Option<DrawableState>, CallbackFailure> {
        self.drawable_state_in_source(Some(&super::ViewReadLoan::new(source)))
    }

    /// Original View.onCreateDrawableState, not the cached getter. A duplicate
    /// parent invokes that actual parent's creator with the same extraSpace.
    pub fn on_create_drawable_state_super(&self, extra_space: i32)
        -> Result<Option<DrawableState>, CallbackFailure> {
        self.on_create_drawable_state_in_source(extra_space, None)
    }
    pub(super) fn on_create_drawable_state_in_source(&self, extra_space: i32,
        _source: Option<&super::ViewReadLoan<'_>>) -> Result<Option<DrawableState>, CallbackFailure> {
        let parent = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.view_flags & 0x0040_0000 != 0 { fields.parent.clone() } else { None }
        };
        if let Some(parent) = parent {
            let parent = parent.upgrade().ok_or_else(|| CallbackFailure::new(super::ReleasedViewParent))?;
            if let Some(group) = parent.inherited_group() {
                let reference = group.view().reference()?;
                return reference.with_read(|read| reference.allocation()?.on_create_drawable_state(extra_space, Some(read)));
            }
        }
        let index = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let flags = fields.private_flags;
            let mut index = 0;
            if flags & 0x4000 != 0 { index |= 1 << 4; }
            if fields.view_flags & 0x20 == 0 { index |= 1 << 3; }
            if flags & 2 != 0 { index |= 1 << 2; }
            if flags & 4 != 0 { index |= 1 << 1; }
            if let Some(attach) = &fields.attach_info {
                if attach.has_window_focus.load(std::sync::atomic::Ordering::Relaxed) { index |= 1; }
                if attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .hardware_acceleration_requested { index |= 1 << 6; }
            }
            if flags & 0x4000_0000 != 0 { index |= 1 << 5; }
            if flags & 0x1000_0000 != 0 { index |= 1 << 7; }
            if fields.private_flags2 & 1 != 0 { index |= 1 << 8; }
            if fields.private_flags2 & 2 != 0 { index |= 1 << 9; }
            index
        };
        let state = crate::native_state_set::get(index).map_err(|error| match error {
            crate::native_state_set::GetError::StyleableLength => native_throwable_sdk::illegal_state_message(
                Some(&error.to_string().to_utf16_vec())),
            crate::native_state_set::GetError::InvalidMask => native_throwable_sdk::illegal_argument_message(
                Some(&error.to_string().to_utf16_vec())),
            crate::native_state_set::GetError::NegativeMask(_) => native_throwable_sdk::array_index_out_of_bounds_message(Some(&error.to_string().to_utf16_vec())),
            crate::native_state_set::GetError::Allocation => native_throwable_sdk::out_of_memory_failure(),
        })?;
        if extra_space == 0 { return Ok(Some(state)); }
        let count = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        let length = (count as i32).wrapping_add(extra_space);
        if length < 0 {
            return Err(native_throwable_sdk::negative_array_size_message(Some(
                &length.to_string().to_utf16_vec())));
        }
        let mut output = Vec::new();
        output.try_reserve_exact(length as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        output.resize(length as usize, 0);
        if count > output.len() { return Err(array_copy_failure(count, output.len(), 0, count)); }
        output[..count].copy_from_slice(&state.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        Ok(Some(crate::native_state_set::new_drawable_state(output)))
    }
}

impl ViewGroup {
    /// Original creator: fixed child count, two live getChildAt/getDrawableState
    /// traversals, with the superclass allocation strictly between them.
    pub fn on_create_drawable_state_super(&self, extra_space: i32)
        -> Result<Option<DrawableState>, CallbackFailure> {
        self.on_create_drawable_state_in_source(extra_space, None)
    }
    pub(crate) fn on_create_drawable_state_in_source(&self, extra_space: i32,
        source: Option<&super::ViewReadLoan<'_>>) -> Result<Option<DrawableState>, CallbackFailure> {
        if !self.boolean_flag(0x2000) { return self.view.on_create_drawable_state_in_source(extra_space, source); }
        let read = source.map(|read| read.receiver);
        let count = self.child_count();
        let mut need = 0i32;
        for index in 0..count {
            let mut count_state = |child: Option<&super::ViewReadSource>| {
                let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if let Some(state) = child.receiver.inherited_view().drawable_state_in_read(child)? {
                    need = need.wrapping_add(state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len() as i32);
                }
                Ok(())
            };
            match read {
                Some(source) => unsafe { self.with_child_at_loan(index, source, count_state)?; },
                None => self.with_child_at_rooted(index, |_child, source| {
                    match source {
                        Some(source) => source.with_read(|read| count_state(Some(read.receiver))),
                        None => count_state(None),
                    }
                })?,
            }
        }
        let mut state = self.view.on_create_drawable_state_in_source(extra_space.wrapping_add(need), source)?;
        for index in 0..count {
            let mut merge_state = |child: Option<&super::ViewReadSource>| {
                let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if let Some(child_state) = child.receiver.inherited_view().drawable_state_in_read(child)? {
                    state = Some(merge_drawable_states(state.as_ref(), Some(&child_state))?);
                }
                Ok(())
            };
            match read {
                Some(source) => unsafe { self.with_child_at_loan(index, source, merge_state)?; },
                None => self.with_child_at_rooted(index, |_child, source| {
                    match source {
                        Some(source) => source.with_read(|read| merge_state(Some(read.receiver))),
                        None => merge_state(None),
                    }
                })?,
            }
        }
        Ok(state)
    }
}

/// Original protected mergeDrawableStates. The returned object is baseState,
/// not a resized/copy array. Null and arraycopy failures occur at original reads.
pub fn merge_drawable_states(base: Option<&DrawableState>, additional: Option<&DrawableState>)
    -> Result<DrawableState, CallbackFailure> {
    let base = base.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let count = base.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
    let mut end = count;
    while end != 0 {
        if base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[end - 1] != 0 { break; }
        end -= 1;
    }
    let additional = additional.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let length = additional.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
    if length > count - end { return Err(array_copy_failure(length, count, end, length)); }
    if Arc::ptr_eq(base, additional) {
        base.lock().unwrap_or_else(std::sync::PoisonError::into_inner).copy_within(0..length, end);
    } else {
        let values = additional.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[end..end + length].copy_from_slice(&values);
    }
    Ok(base.clone())
}

fn array_copy_failure(source: usize, destination: usize, offset: usize, count: usize) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("src.length={source} srcPos=0 dst.length={destination} dstPos={offset} length={count}")
            .to_utf16_vec()))
}

// API: M:android.view.View#onCreateDrawableState(int)
unsafe extern "C" fn retain_array(data:*const std::ffi::c_void){
    Arc::increment_strong_count(data.cast::<DrawableState>());
}
// API: M:android.view.View#onCreateDrawableState(int)
unsafe extern "C" fn release_array(data:*const std::ffi::c_void){
    drop(Arc::from_raw(data.cast::<DrawableState>()));
}
/// Primitive int[] API reference to the SAME mutable drawable-state array.
/// This adapter adds no cache, state value copy or APP object layout.
pub fn drawable_state_reference(state:DrawableState)->native_application_abi::Reference{
    unsafe { native_application_abi::Reference::from_class_parts(Arc::into_raw(Arc::new(state)).cast(),
        retain_array,release_array, native_application_abi::ReferenceClass::VIEW_DRAWABLE_STATE) }
}
/// Same owner-issued array passed between real View API operations.
/// # Safety
/// reference remains alive for this synchronous same-version call.
pub unsafe fn drawable_state_from_reference(reference:&native_application_abi::Reference)
    ->Result<DrawableState,CallbackFailure>{
    if !reference.has_class(native_application_abi::ReferenceClass::VIEW_DRAWABLE_STATE){
        return Err(CallbackFailure::new(InvalidDrawableStateArray));
    }
    Ok((*reference.as_ptr().cast::<DrawableState>()).clone())
}

/// Original mergeDrawableStates using a synchronous primitive-array SDK loan.
/// The actual base array is neither resized nor replaced. Validation order is
/// base.length/zero scan, then additional.length, then original arraycopy.
/// # Safety
/// additional is the caller's actual int[] storage for length elements and
/// remains borrowed until return; it may alias base, as System.arraycopy permits.
pub unsafe fn merge_drawable_state_borrowed(base:Option<&DrawableState>,additional:*const u32,
    length:usize,present:bool)->Result<(),CallbackFailure>{
    let base=base.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let count=base.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
    let mut end=count;
    while end!=0{
        if base.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[end-1]!=0{break;}
        end-=1;
    }
    if !present{return Err(native_throwable_sdk::null_pointer_failure());}
    if length>count-end{return Err(array_copy_failure(length,count,end,length));}
    if length!=0{
        let mut base=base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // memmove preserves original same-array overlap. No pointer/loan is
        // stored, and no extra temporary allocation precedes Java's checks.
        std::ptr::copy(additional,base.as_mut_ptr().add(end),length);
    }
    Ok(())
}
#[derive(Debug)]
struct InvalidDrawableStateArray;
impl std::fmt::Display for InvalidDrawableStateArray{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        out.write_str("drawable-state argument is not its original int[] API object")
    }
}
impl std::error::Error for InvalidDrawableStateArray{}
