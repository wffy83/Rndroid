// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original oneway finishDrawing/reportKeepClearAreasChanged transactions.
//! Local calls retain the actual List/Rect/Transaction objects; only remote
//! parcels create the original distinct receiver-side objects.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{SpIBinder, binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION, TransactionCode, FLAG_ONEWAY}};
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use crate::native_rect::Rect;
use crate::native_surface_control_client::Transaction;
use std::sync::{Arc, Mutex};

pub(in crate::native_window_session_client) const FINISH_DRAWING: TransactionCode = FIRST_CALL_TRANSACTION + 8;
pub(in crate::native_window_session_client) const REPORT_SYSTEM_GESTURE_EXCLUSION: TransactionCode = FIRST_CALL_TRANSACTION + 32;
pub(in crate::native_window_session_client) const REPORT_KEEP_CLEAR: TransactionCode = FIRST_CALL_TRANSACTION + 33;

/// Same original mutable Rect element, including local Binder aliasing.
pub type KeepClearRect = Arc<Mutex<Rect>>;
/// Same original nullable-element List used by this actual typed AIDL method.
#[derive(Clone)]
pub struct KeepClearRectList(RectList);
#[derive(Clone)]
enum RectList {
    // Original immutable Collections.emptyList object: all tracker initial
    // fields share this value, rather than allocating mutable ArrayLists.
    Empty,
    Array(Arc<Mutex<RectArray>>),
}
struct RectArray { elements: Vec<Option<KeepClearRect>>, mod_count: i32 }
/// Original ArrayList iterator for the actual ViewRootRectTracker for-each.
/// It retains the same list, not a copied membership snapshot.
pub struct KeepClearRectIterator {
    list: KeepClearRectList,
    cursor: usize,
    // Android's ArrayList.Itr captures limit at construction; hasNext does not
    // read live size and does not itself check structural modifications.
    limit: usize,
    expected_mod_count: i32,
}
impl KeepClearRectIterator {
    /// The reached enhanced-for hasNext/next pair. Read one live element only
    /// after its original modCount check; no list guard escapes to a parent call.
    pub fn next_for_each(&mut self) -> Result<Option<Option<KeepClearRect>>, CallbackFailure> {
        if self.cursor >= self.limit { return Ok(None); }
        let RectList::Array(array) = &self.list.0 else { return Ok(None); };
        let element = {
            let array = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if array.mod_count == self.expected_mod_count {
                array.elements.get(self.cursor).cloned()
            } else { None }
        };
        let element = element
            .ok_or_else(native_throwable_sdk::concurrent_modification_failure)?;
        self.cursor += 1;
        Ok(Some(element))
    }
}
impl KeepClearRectList {
    /// Original empty list used by the reached Root/Session path.
    pub fn empty() -> Self { Self(RectList::Empty) }
    /// Adopts the original producer's element references, without cloning Rect values.
    pub fn from_elements(elements: Vec<Option<KeepClearRect>>) -> Self {
        Self(RectList::Array(Arc::new(Mutex::new(RectArray { elements, mod_count: 0 }))))
    }
    /// Original live List.size; a storage borrow never spans service work.
    pub fn len(&self) -> usize {
        match &self.0 { RectList::Empty => 0,
            RectList::Array(elements) => elements.lock().unwrap_or_else(std::sync::PoisonError::into_inner).elements.len() }
    }
    /// Original live List.isEmpty.
    pub fn is_empty(&self) -> bool { self.len() == 0 }
    /// Original ArrayList element identity and bounds failure.
    pub fn get(&self, index: usize) -> Result<Option<KeepClearRect>, CallbackFailure> {
        let elements = match &self.0 {
            RectList::Empty => return Err(native_throwable_sdk::index_out_of_bounds_message(Some(
                &format!("Index: {index}").to_utf16_vec()))),
            RectList::Array(elements) => elements.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
        };
        elements.elements.get(index).cloned().ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(Some(
            &format!("Index {index} out of bounds for length {}", elements.elements.len()).to_utf16_vec())))
    }
    /// ArrayList(Collection)'s reached defensive element-reference copy.
    pub fn elements(&self) -> Vec<Option<KeepClearRect>> {
        match &self.0 { RectList::Empty => Vec::new(),
            RectList::Array(elements) => elements.lock().unwrap_or_else(std::sync::PoisonError::into_inner).elements.clone() }
    }
    /// Original iterator creation after the collector/ArrayList(size) calls.
    pub fn for_each_iterator(&self) -> KeepClearRectIterator {
        let (limit, expected_mod_count) = match &self.0 {
            RectList::Empty => (0, 0),
            RectList::Array(array) => {
                let array = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (array.elements.len(), array.mod_count)
            }
        };
        KeepClearRectIterator { list: self.clone(), cursor: 0, limit, expected_mod_count }
    }
    /// Original ArrayList.clear on this same local list allocation.
    pub fn clear(&self) -> Result<(), CallbackFailure> {
        if let RectList::Array(elements) = &self.0 {
            let old = {
                let mut array = elements.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                array.mod_count = array.mod_count.wrapping_add(1);
                std::mem::take(&mut array.elements)
            };
            drop(old);
        }
        Ok(())
    }
    /// Original addAll takes the source's live element references before mutation.
    pub fn add_all(&self, source: &Self) -> Result<(), CallbackFailure> {
        let source = source.elements();
        match &self.0 {
            RectList::Empty if source.is_empty() => Ok(()),
            RectList::Empty => Err(native_throwable_sdk::unsupported_operation_message(None)),
            RectList::Array(elements) => {
                let mut array = elements.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                // ArrayList.addAll increments modCount even for an empty source.
                array.mod_count = array.mod_count.wrapping_add(1);
                array.elements.extend(source); Ok(())
            }
        }
    }
    /// Original List.equals reads the nullable Rect elements' current values.
    pub fn equals(&self, other: &Self) -> bool {
        let left = self.elements(); let right = other.elements();
        left.len() == right.len() && left.iter().zip(right.iter()).all(|(left, right)| match (left, right) {
            (None, None) => true,
            (Some(left), Some(right)) => {
                let left = *left.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let right = *right.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                left == right
            }
            _ => false,
        })
    }
}
fn status(failure: CallbackFailure) -> binder::Status {
    native_binder_failure_sdk::callback_failure_to_status(failure)
}
fn write_list(parcel: &mut BorrowedParcel<'_>, list: Option<&KeepClearRectList>) -> binder::Result<()> {
    let list = match list { None => return proxy::write_int(parcel, -1), Some(list) => list };
    let count = list.len();
    proxy::write_int(parcel, count as i32)?;
    for index in 0..count {
        let rect = list.get(index).map_err(status)?;
        proxy::write_int(parcel, i32::from(rect.is_some()))?;
        if let Some(rect) = rect {
            let rect = *rect.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            proxy::write_int(parcel, rect.left)?;
            proxy::write_int(parcel, rect.top)?;
            proxy::write_int(parcel, rect.right)?;
            proxy::write_int(parcel, rect.bottom)?;
        }
    }
    Ok(())
}
fn read_list(parcel: &BorrowedParcel<'_>) -> Option<KeepClearRectList> {
    let count = proxy::read_int(parcel);
    if count < 0 { return None; }
    let mut elements = Vec::with_capacity(count as usize);
    for _ in 0..count {
        elements.push(if proxy::read_int(parcel) == 0 { None } else {
            Some(Arc::new(Mutex::new(Rect { left: proxy::read_int(parcel), top: proxy::read_int(parcel),
                right: proxy::read_int(parcel), bottom: proxy::read_int(parcel) })))
        });
    }
    Some(KeepClearRectList::from_elements(elements))
}
pub(in crate::native_window_session_client) fn remote_system_gesture_exclusion(binder: &SpIBinder, window: Option<&SpIBinder>,
    rects: Option<&KeepClearRectList>) -> binder::Result<()> {
    let result = proxy::transact_with_descriptor_typed(binder,
        &super::DESCRIPTOR.to_utf16_vec(), REPORT_SYSTEM_GESTURE_EXCLUSION, FLAG_ONEWAY, false,
        |mut parcel| {
            proxy::write_strong_binder(&mut parcel, window)?;
            write_list(&mut parcel, rects)
        })?;
    drop(result);
    Ok(())
}
pub(in crate::native_window_session_client) fn dispatch_system_gesture_exclusion(session: &dyn super::IWindowSession, data: &BorrowedParcel<'_>)
    -> binder::Result<()> {
    let window = proxy::read_strong_binder(data);
    let rects = read_list(data);
    crate::native_parcel_owner::enforce_no_data_avail(data).map_err(status)?;
    session.report_system_gesture_exclusion_changed(window, rects)
}
pub(in crate::native_window_session_client) fn remote_keep_clear(binder: &SpIBinder, window: Option<&SpIBinder>,
    restricted: Option<&KeepClearRectList>, unrestricted: Option<&KeepClearRectList>) -> binder::Result<()> {
    let result = proxy::transact_with_descriptor_typed(binder,
        &super::DESCRIPTOR.to_utf16_vec(), REPORT_KEEP_CLEAR, FLAG_ONEWAY, false,
        |mut parcel| {
            proxy::write_strong_binder(&mut parcel, window)?;
            write_list(&mut parcel, restricted)?;
            write_list(&mut parcel, unrestricted)
        })?;
    drop(result);
    Ok(())
}
pub(in crate::native_window_session_client) fn remote_finish_drawing(binder: &SpIBinder, window: Option<&SpIBinder>,
    transaction: Option<&Arc<Mutex<Transaction>>>, seq: i32) -> binder::Result<()> {
    let result = proxy::transact_with_descriptor_typed(binder,
        &super::DESCRIPTOR.to_utf16_vec(), FINISH_DRAWING, FLAG_ONEWAY, false,
        |mut parcel| {
            proxy::write_strong_binder(&mut parcel, window)?;
            proxy::write_int(&mut parcel, i32::from(transaction.is_some()))?;
            if let Some(transaction) = transaction {
                transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .write_to_parcel(&mut parcel, 0).map_err(status)?;
            }
            proxy::write_int(&mut parcel, seq)
        })?;
    drop(result);
    Ok(())
}
pub(in crate::native_window_session_client) fn dispatch_keep_clear(session: &dyn super::IWindowSession, data: &BorrowedParcel<'_>)
    -> binder::Result<()> {
    let window = proxy::read_strong_binder(data);
    let restricted = read_list(data);
    let unrestricted = read_list(data);
    crate::native_parcel_owner::enforce_no_data_avail(data).map_err(status)?;
    session.report_keep_clear_areas_changed(window, restricted, unrestricted)
}
pub(in crate::native_window_session_client) fn dispatch_finish_drawing(session: &dyn super::IWindowSession, data: &BorrowedParcel<'_>)
    -> binder::Result<()> {
    let window = proxy::read_strong_binder(data);
    let transaction = if proxy::read_int(data) == 0 { None } else {
        Some(Arc::new(Mutex::new(Transaction::from_parcel(data).map_err(status)?)))
    };
    let seq = proxy::read_int(data);
    crate::native_parcel_owner::enforce_no_data_avail(data).map_err(status)?;
    session.finish_drawing(window, transaction, seq)
}
