// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/ArrayUtils.java
//   Copyright (C) 2006 The Android Open Source Project

//! com.android.internal.util.ArrayUtils.java array/collection operations. Class/VMRuntime array
//! allocation becomes the actual statically typed array owner's constructor;
//! this helper owns no Java Class registry or replacement object graph.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use crate::native_array_set::ArraySet;
use native_handler_runtime::CallbackFailure;
use crate::native_map_collections::{Collection, ObjectArray, TypedArray};
use std::sync::Arc;
/// Original owned Throwable failures, never reconstructed from diagnostic text.
pub type Result<T> = std::result::Result<T, CallbackFailure>;
fn npe() -> CallbackFailure {
    native_throwable_sdk::null_pointer_failure()
}
fn oom() -> CallbackFailure {
    native_throwable_sdk::out_of_memory_failure()
}
fn negative(n: i32) -> CallbackFailure {
    native_throwable_sdk::negative_array_size_message(Some(
        &n.to_string().encode_utf16().collect::<Vec<_>>(),
    ))
}
fn vector<T>(n: i32, mut init: impl FnMut() -> T) -> Result<Vec<T>> {
    if n < 0 {
        return Err(negative(n));
    }
    let mut v = Vec::new();
    v.try_reserve_exact(n as usize).map_err(|_| oom())?;
    v.resize_with(n as usize, &mut init);
    Ok(v)
}
/// Actual fixed component array. A clone loans the same original array, not its
/// members; get retains one actual object before releasing its short data loan.
pub trait Array<T>: TypedArray<Arc<T>> {
    /// Reads the same actual array slot and ends its data loan before returning.
    fn get(&self, index: i32) -> Result<Option<Arc<T>>>;
    /// Compares the original live array allocation, not a metadata envelope.
    fn same_array(&self, other: &Self) -> bool;
}
impl<T> Array<T> for ObjectArray<Arc<T>> {
    fn get(&self, index: i32) -> Result<Option<Arc<T>>> {
        self.get(index)
    }
    fn same_array(&self, other: &Self) -> bool {
        self.same_array(other)
    }
}
/// allocate / external call declaration / original typed array allocation / synchronous return.
/// empty / external call declaration / original emptyArray owner policy / synchronous return.
/// concat_empty / external call declaration / original Object/String shared empty or fresh typed empty / return.
/// Replaces only the Class/VM reflection constructor argument. No erased type
/// registrations or type-indexed Native cache are created here. The original
/// 73 Class bucket cache is VM metadata; actual shared empty constants remain
/// supplied by their original owner, rather than duplicated in Framework.
pub struct ArrayKind<A> {
    /// Original typed new-array operation, including length/component failures.
    pub allocate: fn(i32) -> Result<A>,
    /// Original component owner emptyArray policy and shared constants.
    pub empty: fn() -> Result<A>,
    /// Original concat empty policy: canonical String/Object, fresh otherwise.
    pub concat_empty: fn() -> Result<A>,
}
/// Actual ArrayList virtual subset used by these original helpers. Operations
/// run on the same Core list; this interface owns no parallel list storage.
pub trait List<T> {
    /// Calls the actual list size virtual.
    fn size(&self) -> Result<i32>;
    /// Calls the actual isEmpty virtual; Core ArrayList uses size == 0.
    fn is_empty(&self) -> Result<bool> {
        Ok(self.size()? == 0)
    }
    /// Calls the actual checked get(index) virtual.
    fn get(&self, index: i32) -> Result<Option<Arc<T>>>;
    /// Replaces one actual slot, returning its same old object outside data loans.
    fn set(&self, index: i32, value: Option<Arc<T>>) -> Result<Option<Arc<T>>>;
    /// Calls append or indexed insertion on the same actual list.
    fn add(&self, index: Option<i32>, value: Option<Arc<T>>) -> Result<()>;
    /// Calls the actual remove(index), retaining its returned old object.
    fn remove_at(&self, index: i32) -> Result<Option<Arc<T>>>;
    /// Calls the actual remove(Object) with receiver-directed query equals.
    fn remove_value(
        &self,
        value: Option<&Arc<T>>,
        equals: &mut dyn FnMut(&T, Option<&T>) -> Result<bool>,
    ) -> Result<bool>;
    /// Compares actual object identity, including canonical transport projections.
    fn same_element(&self, a: Option<&Arc<T>>, b: Option<&Arc<T>>) -> bool {
        same(a, b)
    }
    /// Compares the same original live list allocation.
    fn same_list(&self, other: &Self) -> bool;
}
/// Original zero-filled primitive allocation, removing only VM padding policy.
pub fn new_unpadded<T: Copy + Default>(length: i32) -> Result<Vec<T>> {
    vector(length, T::default)
}
/// Original nullable-reference array allocation, with no object constructor calls.
pub fn new_unpadded_object<T>(length: i32) -> Result<ObjectArray<Arc<T>>> {
    ObjectArray::new(length)
}
/// Original typed allocation; null Class fails only when allocation is reached.
pub fn new_unpadded_array<A>(kind: Option<&ArrayKind<A>>, length: i32) -> Result<A> {
    (kind.ok_or_else(npe)?.allocate)(length)
}
/// Original typed empty policy, without a Java Class/VM cache.
pub fn empty_array<A>(kind: Option<&ArrayKind<A>>) -> Result<A> {
    (kind.ok_or_else(npe)?.empty)()
}
/// Original emptyIfNull retains a nonnull array without consulting kind.
pub fn empty_if_null<A: Clone>(items: Option<&A>, kind: Option<&ArrayKind<A>>) -> Result<A> {
    items.map_or_else(|| empty_array(kind), |a| Ok(a.clone()))
}
/// Original byte prefix comparison: negative length precedes identity/null checks.
pub fn equals_bytes(
    a: Option<&PrimitiveArray<u8>>,
    b: Option<&PrimitiveArray<u8>>,
    length: i32,
) -> Result<bool> {
    if length < 0 {
        return Err(native_throwable_sdk::illegal_argument_message(None));
    }
    if match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    } {
        return Ok(true);
    }
    let (Some(a), Some(b)) = (a, b) else {
        return Ok(false);
    };
    let n = length as usize;
    // Every array allocation has its own handle even at length zero. End
    // each primitive loan before taking the other, so reverse comparisons
    // never introduce a native lock cycle absent from the original method.
    let a_len = a
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .len();
    let b_len = b
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .len();
    if a_len < n || b_len < n {
        return Ok(false);
    }
    for i in 0..n {
        let left = a.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[i];
        let right = b.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[i];
        if left != right {
            return Ok(false);
        }
    }
    Ok(true)
}
/// Original nullable primitive/reference-array isEmpty overloads.
pub fn is_empty<T>(array: Option<&[T]>) -> bool {
    array.map_or(true, |v| v.is_empty())
}
/// Original nullable collection/map isEmpty calls the actual virtual, not size.
pub fn is_empty_container<T>(
    object: Option<&T>,
    call: impl FnOnce(&T) -> Result<bool>,
) -> Result<bool> {
    object.map_or(Ok(true), call)
}
/// Original array size overload.
pub fn size<T>(array: Option<&[T]>) -> i32 {
    array.map_or(0, |v| v.len() as i32)
}
/// Original nullable collection/map size calls the actual virtual once.
pub fn size_container<T>(object: Option<&T>, call: impl FnOnce(&T) -> Result<i32>) -> Result<i32> {
    object.map_or(Ok(0), call)
}
fn same<T>(a: Option<&Arc<T>>, b: Option<&Arc<T>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}
fn objects_equal<T>(
    a: Option<&Arc<T>>,
    b: Option<&Arc<T>>,
    equals: &mut dyn FnMut(&T, Option<&T>) -> Result<bool>,
) -> Result<bool> {
    if same(a, b) {
        Ok(true)
    } else {
        a.map_or(Ok(false), |a| equals(a, b.map(Arc::as_ref)))
    }
}
/// Original receiver-directed Objects.equals scan of the same live fixed array.
pub fn index_of<T, A: Array<T>>(
    array: Option<&A>,
    value: Option<&Arc<T>>,
    equals: &mut dyn FnMut(&T, Option<&T>) -> Result<bool>,
) -> Result<i32> {
    let Some(array) = array else { return Ok(-1) };
    for i in 0..array.len() {
        let v = array.get(i)?;
        if objects_equal(v.as_ref(), value, equals)? {
            return Ok(i);
        }
    }
    Ok(-1)
}
/// Original nullable reference contains.
pub fn contains<T, A: Array<T>>(
    array: Option<&A>,
    value: Option<&Arc<T>>,
    equals: &mut dyn FnMut(&T, Option<&T>) -> Result<bool>,
) -> Result<bool> {
    Ok(index_of(array, value, equals)? != -1)
}
/// Original nullable primitive contains (int/long/char).
pub fn contains_value<T: PartialEq>(array: Option<&[T]>, value: T) -> bool {
    array.map_or(false, |v| v.contains(&value))
}
/// Original char[] containsAll.
pub fn contains_all_chars(array: Option<&[u16]>, check: Option<&[u16]>) -> bool {
    check.map_or(true, |c| c.iter().all(|v| contains_value(array, *v)))
}
/// Original object containsAll; null check-array is true without touching input.
pub fn contains_all<T, A: Array<T>>(
    array: Option<&A>,
    check: Option<&A>,
    equals: &mut dyn FnMut(&T, Option<&T>) -> Result<bool>,
) -> Result<bool> {
    let Some(check) = check else { return Ok(true) };
    for i in 0..check.len() {
        let value = check.get(i)?;
        if !contains(array, value.as_ref(), equals)? {
            return Ok(false);
        }
    }
    Ok(true)
}
/// Original containsAny's short-circuit/current-element order.
pub fn contains_any<T, A: Array<T>>(
    array: Option<&A>,
    check: Option<&A>,
    equals: &mut dyn FnMut(&T, Option<&T>) -> Result<bool>,
) -> Result<bool> {
    let Some(check) = check else { return Ok(false) };
    for i in 0..check.len() {
        let value = check.get(i)?;
        if contains(array, value.as_ref(), equals)? {
            return Ok(true);
        }
    }
    Ok(false)
}
/// Original wrapping sum of nullable long[].
pub fn total(array: Option<&[i64]>) -> i64 {
    array
        .unwrap_or(&[])
        .iter()
        .fold(0_i64, |a, v| a.wrapping_add(*v))
}
/// Original List<Integer> conversion: allocation uses first size, loop reads live size.
pub fn convert_list_to_int<T, L: List<T>>(
    list: Option<&L>,
    unbox: impl Fn(&T) -> Result<i32>,
) -> Result<Vec<i32>> {
    let list = list.ok_or_else(npe)?;
    let mut out = new_unpadded(list.size()?)?;
    let mut i = 0;
    while i < list.size()? {
        let v = list.get(i)?.ok_or_else(npe)?;
        let value = unbox(&v)?;
        let at = index(out.len(), i)?;
        out[at] = value;
        i += 1;
    }
    Ok(out)
}
/// Original ArraySet<Integer> conversion uses captured size and actual unboxing.
pub fn convert_set_to_int(set: Option<&ArraySet<i32>>) -> Result<Vec<i32>> {
    let set = set.ok_or_else(npe)?;
    let size = set.size();
    let mut out = new_unpadded(size)?;
    for i in 0..size {
        out[i as usize] = *set.value_at(i)?.ok_or_else(npe)?;
    }
    Ok(out)
}
/// Original nullable int[] widening conversion.
pub fn convert_to_long(array: Option<&[i32]>) -> Result<Option<Vec<i64>>> {
    let Some(a) = array else { return Ok(None) };
    let mut out = new_unpadded(a.len() as i32)?;
    for (x, y) in out.iter_mut().zip(a) {
        *x = i64::from(*y)
    }
    Ok(Some(out))
}
fn index(len: usize, i: i32) -> Result<usize> {
    check_bounds(len as i32, i)?;
    Ok(i as usize)
}
/// Original checkBounds, including its exact message.
pub fn check_bounds(len: i32, i: i32) -> Result<()> {
    if i < 0 || len <= i {
        Err(native_throwable_sdk::array_index_out_of_bounds_message(
            Some(
                &format!("length={len}; index={i}")
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            ),
        ))
    } else {
        Ok(())
    }
}
/// Original checked range, preserving negative-length priority and signed overflow.
pub fn throws_if_out_of_bounds(len: i32, offset: i32, count: i32) -> Result<()> {
    let message = if len < 0 {
        Some(format!("Negative length: {len}"))
    } else if (offset | count) < 0 || offset > len.wrapping_sub(count) {
        Some(format!(
            "length={len}; regionStart={offset}; regionLength={count}"
        ))
    } else {
        None
    };
    match message {
        None => Ok(()),
        Some(s) => Err(native_throwable_sdk::array_index_out_of_bounds_message(
            Some(&s.encode_utf16().collect::<Vec<_>>()),
        )),
    }
}
/// Original concat typed-array overload. Allocation/component checks belong to kind.
pub fn concat<T, A: Array<T>>(
    kind: Option<&ArrayKind<A>>,
    arrays: Option<&[Option<A>]>,
) -> Result<A> {
    let kind = kind.ok_or_else(npe)?;
    let arrays = arrays.unwrap_or(&[]);
    let mut total = 0_i32;
    for a in arrays.iter().flatten() {
        total = total.wrapping_add(a.len())
    }
    if total == 0 {
        return (kind.concat_empty)();
    }
    let out = (kind.allocate)(total)?;
    let mut pos = 0;
    for a in arrays.iter().flatten() {
        for i in 0..a.len() {
            out.store(pos, a.get(i)?)?;
            pos += 1;
        }
    }
    Ok(out)
}
/// Original byte concat always allocates a fresh byte array, including zero length.
pub fn concat_bytes(arrays: Option<&[Option<&[u8]>]>) -> Result<Vec<u8>> {
    let arrays = arrays.unwrap_or(&[]);
    let total = arrays
        .iter()
        .flatten()
        .fold(0_i32, |n, a| n.wrapping_add(a.len() as i32));
    let mut out = new_unpadded(total)?;
    let mut pos = 0;
    for a in arrays.iter().flatten() {
        for &v in *a {
            let i = index(out.len(), pos)?;
            out[i] = v;
            pos += 1;
        }
    }
    Ok(out)
}
/// Original appendElement; a duplicate returns the original without touching kind.
pub fn append_element<T, A: Array<T>>(
    kind: Option<&ArrayKind<A>>,
    array: Option<&A>,
    element: Option<Arc<T>>,
    allow_duplicates: bool,
    equals: &mut dyn FnMut(&T, Option<&T>) -> Result<bool>,
) -> Result<A> {
    let end = if let Some(a) = array {
        if !allow_duplicates && contains(Some(a), element.as_ref(), equals)? {
            return Ok(a.clone());
        }
        a.len()
    } else {
        0
    };
    let out = new_unpadded_array(kind, end.wrapping_add(1))?;
    if let Some(a) = array {
        for i in 0..end {
            out.store(i, a.get(i)?)?;
        }
    }
    out.store(end, element)?;
    Ok(out)
}
/// Original removeElement deliberately performs contains and a second equals scan.
pub fn remove_element<T, A: Array<T>>(
    kind: Option<&ArrayKind<A>>,
    array: Option<&A>,
    element: Option<&Arc<T>>,
    equals: &mut dyn FnMut(&T, Option<&T>) -> Result<bool>,
) -> Result<Option<A>> {
    let Some(a) = array else { return Ok(None) };
    if !contains(Some(a), element, equals)? {
        return Ok(Some(a.clone()));
    }
    let len = a.len();
    for i in 0..len {
        let value = a.get(i)?;
        if objects_equal(value.as_ref(), element, equals)? {
            if len == 1 {
                return Ok(None);
            }
            let out = new_unpadded_array(kind, len - 1)?;
            for j in 0..i {
                out.store(j, a.get(j)?)?;
            }
            for j in i + 1..len {
                out.store(j - 1, a.get(j)?)?;
            }
            return Ok(Some(out));
        }
    }
    Ok(Some(a.clone()))
}
/// Same original fixed primitive array. The short mutex protects alias access;
/// no element virtual or external callback is invoked through this carrier.
pub type PrimitiveArray<T> = Arc<std::sync::Mutex<Box<[T]>>>;
fn lock<T>(v: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    v.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn append_primitive<T: Copy + Default + PartialEq>(
    array: Option<&PrimitiveArray<T>>,
    value: T,
    duplicates: bool,
) -> Result<PrimitiveArray<T>> {
    let Some(a) = array else {
        let mut out = new_unpadded(1)?;
        out[0] = value;
        return Ok(Arc::new(std::sync::Mutex::new(out.into_boxed_slice())));
    };
    let source = lock(a);
    if !duplicates && source.contains(&value) {
        return Ok(a.clone());
    }
    let n = source.len();
    let mut result = new_unpadded((n as i32).wrapping_add(1))?;
    result[..n].copy_from_slice(&source);
    result[n] = value;
    Ok(Arc::new(std::sync::Mutex::new(result.into_boxed_slice())))
}
fn remove_primitive<T: Copy + Default + PartialEq>(
    array: Option<&PrimitiveArray<T>>,
    value: T,
) -> Result<Option<PrimitiveArray<T>>> {
    let Some(a) = array else { return Ok(None) };
    let source = lock(a);
    let Some(i) = source.iter().position(|v| *v == value) else {
        return Ok(Some(a.clone()));
    };
    let n = source.len();
    let mut out = new_unpadded((n - 1) as i32)?;
    out[..i].copy_from_slice(&source[..i]);
    out[i..].copy_from_slice(&source[i + 1..]);
    Ok(Some(Arc::new(std::sync::Mutex::new(
        out.into_boxed_slice(),
    ))))
}
/// Original appendInt, with optional duplicate allowance (the short overload passes false).
pub fn append_int(
    array: Option<&PrimitiveArray<i32>>,
    value: i32,
    duplicates: bool,
) -> Result<PrimitiveArray<i32>> {
    append_primitive(array, value, duplicates)
}
/// Original appendLong, including original-array identity for duplicates.
pub fn append_long(
    array: Option<&PrimitiveArray<i64>>,
    value: i64,
    duplicates: bool,
) -> Result<PrimitiveArray<i64>> {
    append_primitive(array, value, duplicates)
}
/// Original removeInt keeps a nonnull empty array when removing its last member.
pub fn remove_int(
    array: Option<&PrimitiveArray<i32>>,
    value: i32,
) -> Result<Option<PrimitiveArray<i32>>> {
    remove_primitive(array, value)
}
/// Original removeLong's nullable and identity behavior.
pub fn remove_long(
    array: Option<&PrimitiveArray<i64>>,
    value: i64,
) -> Result<Option<PrimitiveArray<i64>>> {
    remove_primitive(array, value)
}
/// Original removeString uses one Objects.equals scan and returns an empty array for a singleton.
pub fn remove_string<T, A: Array<T>>(
    array: Option<&A>,
    value: Option<&Arc<T>>,
    equals: &mut dyn FnMut(&T, Option<&T>) -> Result<bool>,
) -> Result<Option<A>> {
    let Some(a) = array else { return Ok(None) };
    for i in 0..a.len() {
        let v = a.get(i)?;
        if objects_equal(v.as_ref(), value, equals)? {
            let out = a.new_same_component(a.len() - 1)?;
            for j in 0..i {
                out.store(j, a.get(j)?)?;
            }
            for j in i + 1..a.len() {
                out.store(j - 1, a.get(j)?)?;
            }
            return Ok(Some(out));
        }
    }
    Ok(Some(a.clone()))
}
/// Original nullable long[] clone produces a new physical array.
pub fn clone_long(array: Option<&PrimitiveArray<i64>>) -> Result<Option<PrimitiveArray<i64>>> {
    let Some(a) = array else { return Ok(None) };
    let a = lock(a);
    let mut out = new_unpadded(a.len() as i32)?;
    out.copy_from_slice(&a);
    Ok(Some(Arc::new(std::sync::Mutex::new(
        out.into_boxed_slice(),
    ))))
}
/// Original nullable object[] clone, retaining member identity/component type.
pub fn clone_or_null<T, A: Array<T>>(array: Option<&A>) -> Result<Option<A>> {
    let Some(a) = array else { return Ok(None) };
    let out = a.new_same_component(a.len())?;
    for i in 0..a.len() {
        out.store(i, a.get(i)?)?;
    }
    Ok(Some(out))
}
/// Original ArraySet clone uses cached hashes and the same element handles.
pub fn clone_set<T: 'static>(
    array: Option<&ArraySet<T>>,
    hash: fn(&T) -> Result<i32>,
    equals: fn(&T, Option<&T>) -> Result<bool>,
) -> Result<Option<Arc<ArraySet<T>>>> {
    array
        .map(|a| ArraySet::copy_of(Some(a), hash, equals).map(Arc::new))
        .transpose()
}
/// Original nullable ArraySet.add; construction is the real class constructor.
pub fn add_set<T: 'static>(
    cur: Option<Arc<ArraySet<T>>>,
    value: Option<Arc<T>>,
    hash: fn(&T) -> Result<i32>,
    equals: fn(&T, Option<&T>) -> Result<bool>,
) -> Result<Arc<ArraySet<T>>> {
    let cur = cur.unwrap_or_else(|| Arc::new(ArraySet::new(hash, equals)));
    cur.add(value)?;
    Ok(cur)
}
/// Original addAll accepts null input collection but always makes a nonnull Set.
pub fn add_all_set<T: 'static>(
    cur: Option<Arc<ArraySet<T>>>,
    values: Option<&dyn Collection<Arc<T>>>,
    hash: fn(&T) -> Result<i32>,
    equals: fn(&T, Option<&T>) -> Result<bool>,
) -> Result<Arc<ArraySet<T>>> {
    let cur = cur.unwrap_or_else(|| Arc::new(ArraySet::new(hash, equals)));
    if let Some(values) = values {
        cur.add_all_collection(Some(values))?;
    }
    Ok(cur)
}
/// Original nullable ArraySet.remove drops the empty return, not an external alias.
pub fn remove_set<T: 'static>(
    cur: Option<Arc<ArraySet<T>>>,
    value: Option<&Arc<T>>,
) -> Result<Option<Arc<ArraySet<T>>>> {
    let Some(cur) = cur else { return Ok(None) };
    cur.remove(value)?;
    Ok(if cur.is_empty() { None } else { Some(cur) })
}
/// Original nullable ArrayList.add/add(index) through its real owner constructor.
pub fn add_list<T, L: List<T>>(
    cur: Option<Arc<L>>,
    index: Option<i32>,
    value: Option<Arc<T>>,
    new: impl FnOnce() -> Result<Arc<L>>,
) -> Result<Arc<L>> {
    let cur = match cur {
        Some(cur) => cur,
        None => new()?,
    };
    cur.add(index, value)?;
    Ok(cur)
}
/// Original nullable ArrayList.remove calls the owner's actual remove(Object).
pub fn remove_list<T, L: List<T>>(
    cur: Option<Arc<L>>,
    value: Option<&Arc<T>>,
    equals: &mut dyn FnMut(&T, Option<&T>) -> Result<bool>,
) -> Result<Option<Arc<L>>> {
    let Some(cur) = cur else { return Ok(None) };
    cur.remove_value(value, equals)?;
    Ok(if cur.is_empty()? { None } else { Some(cur) })
}
/// Original nullable Collection.contains invokes only that real collection.
pub fn contains_collection<T>(
    collection: Option<&dyn Collection<Arc<T>>>,
    value: Option<&Arc<T>>,
) -> Result<bool> {
    collection.map_or(Ok(false), |c| c.contains(value))
}
/// Original trimToSize, keeping array identity for equal sizes and zero padding growth.
pub fn trim_to_size<T, A: Array<T>>(array: Option<&A>, size: i32) -> Result<Option<A>> {
    let Some(a) = array else { return Ok(None) };
    if size == 0 {
        return Ok(None);
    }
    if a.len() == size {
        return Ok(Some(a.clone()));
    }
    let out = a.new_same_component(size)?;
    for i in 0..a.len().min(size) {
        out.store(i, a.get(i)?)?;
    }
    Ok(Some(out))
}
/// Original referenceEquals evaluates BOTH sizes before its late null check.
pub fn reference_equals<T, L: List<T>>(a: Option<&L>, b: Option<&L>) -> Result<bool> {
    if match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.same_list(b),
        _ => false,
    } {
        return Ok(true);
    }
    let size_a = a.ok_or_else(npe)?.size()?;
    let size_b = b.ok_or_else(npe)?.size()?;
    if size_a != size_b {
        return Ok(false);
    }
    let (a, b) = (a.unwrap(), b.unwrap());
    for i in 0..size_a {
        let left = a.get(i)?;
        let right = b.get(i)?;
        if !a.same_element(left.as_ref(), right.as_ref()) {
            return Ok(false);
        }
    }
    Ok(true)
}
/// Original two-ended unstableRemoveIf. Predicate failure preserves swaps and
/// skips the tail-removal pass; collection mutations are re-read by virtuals.
pub fn unstable_remove_if<T, L: List<T>>(
    collection: Option<&L>,
    mut predicate: Option<&mut dyn FnMut(Option<&Arc<T>>) -> Result<bool>>,
) -> Result<i32> {
    let Some(c) = collection else { return Ok(0) };
    let size = c.size()?;
    let (mut left, mut right) = (0_i32, size.wrapping_sub(1));
    while left <= right {
        while left < size {
            let v = c.get(left)?;
            if predicate.as_mut().ok_or_else(npe)?(v.as_ref())? {
                break;
            }
            left += 1;
        }
        while right > left {
            let v = c.get(right)?;
            if !predicate.as_mut().ok_or_else(npe)?(v.as_ref())? {
                break;
            }
            right -= 1;
        }
        if left >= right {
            break;
        }
        // Collections.swap evaluates get(left), set(right,...), then set(left,...).
        let left_value = c.get(left)?;
        let right_value = c.set(right, left_value)?;
        drop(c.set(left, right_value)?);
        left += 1;
        right -= 1;
    }
    for i in (left..size).rev() {
        drop(c.remove_at(i)?);
    }
    Ok(size.wrapping_sub(left))
}
/// Original primitive/default empty constant supplied by its original owner.
pub fn defeat_nullable<A: Clone>(value: Option<&A>, empty: impl FnOnce() -> A) -> A {
    value.map_or_else(empty, Clone::clone)
}
/// Original two-pass filterNotNull; constructor is called only if nulls exist.
pub fn filter_not_null<T, A: Array<T>>(
    value: Option<&A>,
    mut constructor: Option<&mut dyn FnMut(i32) -> Result<Option<A>>>,
) -> Result<Option<A>> {
    let size = value.map_or(0, |a| a.len());
    let mut nulls = 0;
    for i in 0..size {
        if value.unwrap().get(i)?.is_none() {
            nulls += 1
        }
    }
    if nulls == 0 {
        return Ok(value.cloned());
    }
    let out = constructor.as_mut().ok_or_else(npe)?(size - nulls)?;
    let mut j = 0;
    for i in 0..size {
        let v = value.unwrap().get(i)?;
        if v.is_some() {
            out.as_ref().ok_or_else(npe)?.store(j, v)?;
            j += 1;
        }
    }
    Ok(out)
}
/// Original filter retains all-true/empty input identity and evaluates the
/// predicate once per slot before invoking its constructor; copy re-reads slots.
pub fn filter<T, A: Array<T>>(
    items: Option<&A>,
    mut constructor: Option<&mut dyn FnMut(i32) -> Result<Option<A>>>,
    mut predicate: Option<&mut dyn FnMut(Option<&Arc<T>>) -> Result<bool>>,
) -> Result<Option<A>> {
    let Some(a) = items else { return Ok(None) };
    if a.len() == 0 {
        return Ok(Some(a.clone()));
    }
    let size = a.len();
    let mut tests = new_unpadded::<bool>(size)?;
    let mut count = 0;
    for i in 0..size {
        let v = a.get(i)?;
        tests[i as usize] = predicate.as_mut().ok_or_else(npe)?(v.as_ref())?;
        if tests[i as usize] {
            count += 1
        }
    }
    if count == a.len() {
        return Ok(Some(a.clone()));
    }
    let out = constructor.as_mut().ok_or_else(npe)?(count)?;
    if count == 0 {
        return Ok(out);
    }
    let mut j = 0;
    for i in 0..size {
        if tests[i as usize] {
            out.as_ref().ok_or_else(npe)?.store(j, a.get(i)?)?;
            j += 1;
        }
    }
    Ok(out)
}
/// Original startsWith nullable byte-array comparison.
pub fn starts_with(current: Option<&[u8]>, value: Option<&[u8]>) -> bool {
    match (current, value) {
        (Some(c), Some(v)) => c.starts_with(v),
        _ => false,
    }
}
/// Original live fixed-array find; no predicate call on null/empty input.
pub fn find<T, A: Array<T>>(
    items: Option<&A>,
    mut predicate: Option<&mut dyn FnMut(Option<&Arc<T>>) -> Result<bool>>,
) -> Result<Option<Arc<T>>> {
    let Some(a) = items else { return Ok(None) };
    for i in 0..a.len() {
        let value = a.get(i)?;
        if predicate.as_mut().ok_or_else(npe)?(value.as_ref())? {
            return Ok(value);
        }
    }
    Ok(None)
}
/// Original getOrNull checks only upper bound; a negative index still throws.
pub fn get_or_null<T, A: Array<T>>(items: Option<&A>, i: i32) -> Result<Option<Arc<T>>> {
    match items {
        Some(a) if a.len() > i => a.get(i),
        _ => Ok(None),
    }
}
/// Original firstOrNull dereferences a nullable array before checking length.
pub fn first_or_null<T, A: Array<T>>(items: Option<&A>) -> Result<Option<Arc<T>>> {
    let a = items.ok_or_else(npe)?;
    if a.len() > 0 {
        a.get(0)
    } else {
        Ok(None)
    }
}
/// Original toList: actual list capacity before any element get/add. A null
/// input throws, and each successfully added prefix survives later failure.
pub fn to_list<T, A: Array<T>, L: List<T>>(
    array: Option<&A>,
    new: impl FnOnce(i32) -> Result<Arc<L>>,
) -> Result<Arc<L>> {
    let array = array.ok_or_else(npe)?;
    let list = new(array.len())?;
    for i in 0..array.len() {
        list.add(None, array.get(i)?)?;
    }
    Ok(list)
}

// The real Core ArrayList is the product implementation of this List loan;
// tests may use other actual subclass fixtures, never a product Vec substitute.
impl List<native_core_oj::native_array_list::Element>
    for native_core_oj::native_array_list::ArrayList
{
    fn size(&self) -> Result<i32> {
        Ok(self.size())
    }
    fn get(&self, index: i32) -> Result<Option<Arc<native_core_oj::native_array_list::Element>>> {
        self.get(index)
    }
    fn set(
        &self,
        index: i32,
        value: Option<Arc<native_core_oj::native_array_list::Element>>,
    ) -> Result<Option<Arc<native_core_oj::native_array_list::Element>>> {
        self.set(index, value)
    }
    fn add(
        &self,
        index: Option<i32>,
        value: Option<Arc<native_core_oj::native_array_list::Element>>,
    ) -> Result<()> {
        match index {
            Some(i) => self.add_at(i, value),
            None => self.add(value).map(drop),
        }
    }
    fn remove_at(
        &self,
        index: i32,
    ) -> Result<Option<Arc<native_core_oj::native_array_list::Element>>> {
        self.remove(index)
    }
    fn remove_value(
        &self,
        value: Option<&Arc<native_core_oj::native_array_list::Element>>,
        equals: &mut dyn FnMut(
            &native_core_oj::native_array_list::Element,
            Option<&native_core_oj::native_array_list::Element>,
        ) -> Result<bool>,
    ) -> Result<bool> {
        self.remove_where(&mut |candidate| match value {
            None => Ok(candidate.is_none()),
            Some(value) => equals(value, candidate.map(Arc::as_ref)),
        })
    }
    fn same_list(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
    fn same_element(
        &self,
        a: Option<&Arc<native_core_oj::native_array_list::Element>>,
        b: Option<&Arc<native_core_oj::native_array_list::Element>>,
    ) -> bool {
        match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => a.same_object(b),
            _ => false,
        }
    }
}

/// A synchronous formatting projection supplied by the ACTUAL value owner.
/// Primitive slices borrow the real array for this call; A keeps the original
/// Object[] alive; V is an explicitly classified non-array object loan. This
/// enum stores no objects/array model and never classifies an opaque Reference.
pub enum StringValue<'a, A, V> {
    /// The actual null object value.
    Null,
    /// A borrowed actual boolean array.
    Boolean(&'a [bool]),
    /// A borrowed actual signed-byte array, preserving its bits.
    Byte(&'a [u8]),
    /// A borrowed actual UTF-16 char array.
    Char(&'a [u16]),
    /// A borrowed actual signed-short array.
    Short(&'a [i16]),
    /// A borrowed actual int array.
    Int(&'a [i32]),
    /// A borrowed actual long array.
    Long(&'a [i64]),
    /// A borrowed actual float array.
    Float(&'a [f32]),
    /// A borrowed actual double array.
    Double(&'a [f64]),
    /// A strong loan of the original Object array.
    ObjectArray(A),
    /// A producer-declared non-array object with its actual virtual formatter.
    Object(V),
}
/// Original deepToString dispatch. All primitive and Object[] rendering stays
/// in the existing Core Arrays owner; an ordinary toString may return null.
/// Classification, live read, same-allocation and virtual text are facts from
/// the actual original producer, never inferred from pointer/class-name text.
pub fn deep_to_string<A, V>(
    value: StringValue<'_, A, V>,
    length: impl Fn(&A) -> usize,
    same_allocation: impl Fn(&A, &A) -> bool,
    read: impl FnMut(&A, usize) -> Result<native_core_oj::native_arrays::DeepElement<A, V>>,
    mut text: impl FnMut(&V) -> Result<Option<Arc<Vec<u16>>>>,
) -> Result<Option<Arc<Vec<u16>>>> {
    use native_core_oj::native_arrays as arrays;
    Ok(Some(match value {
        StringValue::Null => Arc::new(vec![110, 117, 108, 108]),
        StringValue::Boolean(v) => arrays::boolean_array_to_string(Some(v))?,
        StringValue::Byte(v) => arrays::byte_array_to_string(Some(v))?,
        StringValue::Char(v) => arrays::char_array_to_string(Some(v))?,
        StringValue::Short(v) => arrays::short_array_to_string(Some(v))?,
        StringValue::Int(v) => arrays::int_array_to_string(Some(v))?,
        StringValue::Long(v) => arrays::long_array_to_string(Some(v))?,
        StringValue::Float(v) => arrays::float_array_to_string(Some(v))?,
        StringValue::Double(v) => arrays::double_array_to_string(Some(v))?,
        StringValue::ObjectArray(a) => {
            arrays::object_array_deep_to_string(Some(a), length, same_allocation, read, text)?
        }
        StringValue::Object(v) => return text(&v),
    }))
}

/// Original ArrayUtils.EMPTY_FILE, shared in this one Framework class owner.
/// The immutable File capabilities retain their original Core File owner;
/// the fixed array is empty and owns no File instances.
pub fn empty_file_array(
) -> Result<ObjectArray<Arc<native_core_oj::native_file_path_client::FilePath>>> {
    type Files = ObjectArray<Arc<native_core_oj::native_file_path_client::FilePath>>;
    static EMPTY_FILE: std::sync::Mutex<Option<Files>> = std::sync::Mutex::new(None);
    let mut slot = lock(&EMPTY_FILE);
    if let Some(array) = slot.as_ref() {
        return Ok(array.clone());
    }
    let array = Files::new(0)?;
    *slot = Some(array.clone());
    Ok(array)
}
