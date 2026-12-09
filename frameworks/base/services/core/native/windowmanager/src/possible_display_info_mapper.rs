// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original WMS PossibleDisplayInfoMapper over DisplayManagerInternal's one DMS authority.
use native_framework::native_display_info::DisplayInfo;
use crate::display_service::local_service::DisplayManagerInternal;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_array_set::{ResidentObjects,ResidentValue};
use native_framework::native_sparse_array::SparseArray;
use native_framework::native_application_abi::Reference;
use std::{ffi::c_void,fmt,sync::{Arc,Mutex,MutexGuard}};

/// Preserves either DMS's original callback failure or the local missing-service dereference.
#[derive(Debug)]
pub(in crate::window_manager) enum MapperError {
    /// DMS or the same Framework value/collection owner failed; no empty fallback.
    DisplayManager(CallbackFailure),
    /// Original null mDisplayManagerInternal is dereferenced only at query time.
    MissingDisplayManager(binder::Status),
    /// DisplayInfo.equals failed while ArraySet was adding the new value.
    Equality(binder::Status),
}
impl fmt::Display for MapperError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DisplayManager(error) => fmt::Display::fmt(error, f),
            Self::MissingDisplayManager(error) | Self::Equality(error) => fmt::Display::fmt(error, f),
        }
    }
}
impl std::error::Error for MapperError {}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// One WMS-owned mapper; callers hold WMS's existing global monitor around its operations.
pub(in crate::window_manager) struct PossibleDisplayInfoMapper {
    display_manager: Option<Arc<DisplayManagerInternal>>,
    infos: Mutex<SparseArray<Arc<ResidentObjects>>>,
}
impl PossibleDisplayInfoMapper {
    /// Original constructor accepts the nullable LocalServices lookup without an early gate.
    pub(in crate::window_manager) fn new(display_manager: Option<Arc<DisplayManagerInternal>>) -> Self {
        Self { display_manager, infos: Mutex::new(SparseArray::new()) }
    }

    /// Query DMS first, then clear/rebuild the entire SparseArray and return List.copyOf.
    /// A failed DMS query leaves the previous cache intact, exactly as the Java call order.
    pub(in crate::window_manager) fn get_possible_display_infos(&self, display_id: i32)
        -> Result<Vec<Arc<DisplayInfo>>, MapperError> {
        self.update_possible_display_infos(display_id)?;
        // Original contains uses indexOfKey (including gc), then get. Neither
        // absent keys nor a real null value are replaced by a fabricated Set.
        if lock(&self.infos).index_of_key(display_id)<0{return Ok(Vec::new());}
        let set=lock(&self.infos).get(display_id)
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)
            .map_err(MapperError::DisplayManager)?;
        // Original List.copyOf first captures the same whole Set.toArray,
        // then checks nulls/copies immutable element references. Keep EVERY
        // old element loan through all conversions, failure and publication.
        let array=set.to_array().map_err(MapperError::DisplayManager)?;
        let mut result=Vec::new();
        result.try_reserve_exact(array.len()).map_err(|_|MapperError::DisplayManager(
            native_framework::native_throwable_sdk::out_of_memory_failure()))?;
        for value in &array{
            let value=value.as_ref().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)
                .map_err(MapperError::DisplayManager)?;
            let same=unsafe{DisplayInfo::from_borrowed_resident_reference(value.as_reference())}
                .map_err(MapperError::DisplayManager)?;
            result.push(same);
        }
        Ok(result)
    }

    /// Original updatePossibleDisplayInfos invokes DMS for the requested ID, whose result can
    /// contain entries for multiple logical display IDs after device-state layout lookup.
    pub(in crate::window_manager) fn update_possible_display_infos(&self, display_id: i32) -> Result<(), MapperError> {
        let manager = self.display_manager.as_ref().ok_or_else(|| MapperError::MissingDisplayManager(
            binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER, None::<&str>)))?;
        let values = manager.possible_display_info(display_id).map_err(MapperError::DisplayManager)?;
        SparseArray::clear_shared(&self.infos).map_err(MapperError::DisplayManager)?;
        for value in values {
            let display_id=value.display_id;
            // Java evaluates new ArraySet<>() even when get finds an old Set.
            let default=ResidentObjects::new();
            let set=lock(&self.infos).get(display_id).unwrap_or(default);
            // Moving the DMS value into its original stable Arc does NOT copy
            // into the separate mutable DisplayInfoObject constructor family.
            let same=Arc::new(value);
            let incoming=unsafe{ResidentValue::new(same.resident_reference(),
                Arc::as_ptr(&same) as usize,hash_info,equals_info)};
            unsafe{set.add(Some(&incoming))}.map_err(MapperError::DisplayManager)?;
            let previous=lock(&self.infos).put(display_id,set.clone()).map_err(MapperError::DisplayManager)?;
            drop(previous);
        }
        Ok(())
    }

    /// Original display-added/changed/removed invalidation removes only this display ID.
    pub(in crate::window_manager) fn remove_possible_display_infos(&self, display_id: i32) {
        let previous=lock(&self.infos).delete(display_id);
        drop(previous);
    }
}

// API: M:java.lang.Object#hashCode()
unsafe extern "C" fn hash_info(_data:*const c_void,out:*mut i32)->*mut c_void{
    // DisplayInfo.java454 deliberately returns zero, NOT object identity hash.
    out.write(0);std::ptr::null_mut()
}
// API: M:java.lang.Object#equals(Object)
unsafe extern "C" fn equals_info(data:*const c_void,other:*const Reference,out:*mut bool)->*mut c_void{
    let result=(||{
        let Some(other)=other.as_ref() else{out.write(false);return Ok(());};
        let other=DisplayInfo::from_borrowed_resident_reference(other)?;
        // data was bound once to the SAME typed Arc<DisplayInfo> above. The
        // private Set's only producer is this Frame profile; function/vtable/
        // envelope addresses are not used as a type proof or Runtime token.
        let same=&*data.cast::<DisplayInfo>();
        out.write(same.equals(&other).map_err(
            native_framework::native_binder_failure_sdk::status_to_callback_failure)?);
        Ok::<_,CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

impl From<binder::Status> for MapperError {
    fn from(error: binder::Status) -> Self { Self::Equality(error) }
}
