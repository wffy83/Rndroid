// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! ICUResourceBundleReader owner: shared ReaderCache, ResB/pool construction and resource access.
//! Native references replace SoftReference/GC, not the original per-reader cache or authority.
#![allow(missing_docs)]
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod format;
use format::{Container, Error, Layout};
use native_direct_buffer_abi as buffer;
use native_icu_binary_abi as data;
use native_icu_resource_reader_abi::{Bytes, Failure, Ints, OpenView, Query, Text};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::{collections::HashMap, ffi::c_void, ptr, sync::{Arc, Weak}};

enum Cached { Missing, Reader(Weak<Reader>) }
const ICU_BASE: &str = "android/icu/impl/data/icudt72b";
type ReaderCacheKey = (Vec<u16>, Vec<u16>);
static CACHE: Lazy<Mutex<HashMap<ReaderCacheKey, Cached>>> = Lazy::new(|| Mutex::new(HashMap::new()));
struct Reader {
    layout: Layout,
    pool: *const c_void,
    strings: Mutex<HashMap<i32, Arc<Vec<u16>>>>,
    containers: Mutex<HashMap<i32, Arc<Container>>>,
}
// A constructed reader's buffer order/position and pool references are immutable. Only its
// two original resource caches mutate. No immutable Rust slice aliases mapped file bytes.
unsafe impl Send for Reader {}
unsafe impl Sync for Reader {}
// All Reader strong-reference increments/decrements and Weak upgrades go through CACHE's
// short lock. Thus a failed try_unwrap followed by drop cannot race another final release.
// Actual buffer cleanup, resource reads, callbacks and file loading run OUTSIDE that lock.

struct Open {
    reader: *const c_void,
    code: i32,
    detail: i32,
    message: String,
    data: *mut c_void,
    input: *const c_void,
    body: *const c_void,
    discard_reader: *const c_void,
    child: Option<Box<Open>>,
    child_error: bool,
}
impl Open {
    fn new() -> Self { Self { reader: ptr::null(), code: 0, detail: 0, message: String::new(),
        data: ptr::null_mut(), input: ptr::null(), body: ptr::null(), discard_reader: ptr::null(),
        child: None, child_error: false } }
    fn fail(&mut self, error: Error, full_name: &[u16]) {
        match error {
            Error::Header(message) => { self.code = 5; self.message = format!(
                "Data file {} is corrupt - {}", String::from_utf16_lossy(full_name), message); }
            Error::Buffer(code) => { self.code = 2; self.detail = code; }
            Error::Invalid(message) => { self.code = 3; self.message = message.to_owned(); }
            Error::Allocation(_) => self.code = 4,
        }
    }
    fn failed(&self) -> bool { self.code != 0 || self.child_error }
}
unsafe fn acquire(base: &[u16], name: &[u16]) -> Open {
    let mut result = Open::new();
    // Only ICU's actual slash-separated data namespaces enter this boundary.
    // ClassLoader/dotted Java ResourceBundle names are not native prerequisites.
    let root: Vec<u16> = ICU_BASE.to_utf16_vec();
    assert!(base.starts_with(&root) && (base.len() == root.len() || base[root.len()] == 47));
    assert!(!base.contains(&46));
    let mut key = (Vec::new(), Vec::new());
    if format::reserve(&mut key.0, base.len()).is_err()
        || format::reserve(&mut key.1, name.len()).is_err() { result.code = 4; return result; }
    key.0.extend_from_slice(base); key.1.extend_from_slice(name);
    {
        let cache = CACHE.lock();
        match cache.get(&key) {
            Some(Cached::Missing) => return result,
            Some(Cached::Reader(value)) => if let Some(value) = value.upgrade() {
                result.reader = Arc::into_raw(value).cast(); return result;
            },
            None => (),
        }
    }
    // Original createInstance is outside the shared cache's publication lock.
    let mut full_name = Vec::new();
    if format::reserve(&mut full_name, base.len().saturating_add(name.len()).saturating_add(5)).is_err() {
        result.code = 4; return result;
    }
    full_name.extend_from_slice(base);
    if full_name.last() != Some(&47) { full_name.push(47); }
    full_name.extend_from_slice(name); full_name.extend_from_slice(&[46, 114, 101, 115]);
    let item = &full_name[root.len() + 1..];
    let outcome = data::native_icu_binary_get_data(item.as_ptr(), item.len(), full_name.as_ptr(), full_name.len(), false);
    let mut view = std::mem::MaybeUninit::uninit();
    data::native_icu_binary_file_data_view(outcome, view.as_mut_ptr());
    if view.assume_init().code != 0 { result.code = 6; result.data = outcome; return result; }
    result.input = data::native_icu_binary_file_data_take_buffer(outcome);
    assert!(data::native_icu_binary_file_data_release(outcome), "successful ICU data reference transfer");
    if !result.input.is_null() {
        let parsed = (|| -> Result<Layout, Error> {
            let version = format::header(result.input)?;
            let mut major = 0;
            format::check(buffer::native_direct_buffer_read(result.input, 16, &mut major, 1))?;
            let mut code = 0;
            result.body = buffer::native_direct_buffer_slice(result.input, &mut code);
            format::check(code)?;
            buffer::native_direct_buffer_order(result.body, format::state(result.input).big_endian);
            Layout::parse(result.body, version, major)
        })();
        let layout = match parsed { Ok(value) => value, Err(error) => { result.fail(error, &full_name); return result; } };
        let mut pool = ptr::null();
        if layout.flags & 4 != 0 {
            let mut child = Box::new(acquire(base, &[112, 111, 111, 108]));
            if child.failed() { result.child_error = true; result.child = Some(child); return result; }
            pool = std::mem::replace(&mut child.reader, ptr::null());
            result.child = Some(child);
            if pool.is_null() || (*pool.cast::<Reader>()).layout.flags & 2 == 0 {
                result.discard_reader = pool;
                result.fail(Error::Invalid("pool.res is not a pool bundle"), &full_name); return result;
            }
            if (*pool.cast::<Reader>()).layout.checksum != layout.checksum {
                result.discard_reader = pool;
                result.fail(Error::Invalid("pool.res has a different checksum than this bundle"), &full_name); return result;
            }
        }
        result.reader = Arc::into_raw(Arc::new(Reader { layout, pool,
            strings: Mutex::new(HashMap::new()), containers: Mutex::new(HashMap::new()) })).cast();
        result.body = ptr::null(); // ownership moved to the Reader
    }
    let mut cache = CACHE.lock();
    let winner = match cache.get(&key) {
        Some(Cached::Missing) => Some(ptr::null()),
        Some(Cached::Reader(value)) => value.upgrade().map(|value| Arc::into_raw(value).cast()),
        None => None,
    };
    if let Some(winner) = winner {
        result.discard_reader = std::mem::replace(&mut result.reader, winner);
    } else {
        // Missing readers are the original strongly held NULL_READER sentinel, not an
        // evicted weak entry. Native weak references preserve sharing while a reader is live.
        if cache.try_reserve(1).is_err() {
            result.discard_reader = std::mem::replace(&mut result.reader, ptr::null());
            result.code = 4; return result;
        }
        let entry = if result.reader.is_null() { Cached::Missing } else {
            let value = Arc::from_raw(result.reader.cast::<Reader>());
            let weak = Arc::downgrade(&value);
            let _ = Arc::into_raw(value);
            Cached::Reader(weak)
        };
        cache.insert(key, entry);
    }
    result
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_reader_acquire(bundle: *const u16, length: usize) -> *mut c_void {
    let base: Vec<u16> = ICU_BASE.to_utf16_vec();
    native_icu_resource_reader_acquire_in(base.as_ptr(), base.len(), bundle, length)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_reader_acquire_in(base: *const u16, base_length: usize, bundle: *const u16, length: usize) -> *mut c_void {
    Box::into_raw(Box::new(acquire(std::slice::from_raw_parts(base, base_length), std::slice::from_raw_parts(bundle, length)))).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_reader_open_view(result: *const c_void, view: *mut OpenView) {
    let result = &*result.cast::<Open>();
    if result.child_error {
        native_icu_resource_reader_open_view((&**result.child.as_ref().unwrap() as *const Open).cast(), view); return;
    }
    *view = OpenView { code: result.code, detail: result.detail, reader: result.reader,
        data_version: if result.reader.is_null() { 0 } else { (*result.reader.cast::<Reader>()).layout.version },
        message: result.message.as_ptr(), message_length: result.message.len(), data: result.data };
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_reader_take(result: *mut c_void) -> *const c_void {
    std::mem::replace(&mut (*result.cast::<Open>()).reader, ptr::null())
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_reader_take_data(result: *mut c_void) -> *mut c_void {
    let result = &mut *result.cast::<Open>();
    if !result.data.is_null() { return std::mem::replace(&mut result.data, ptr::null_mut()); }
    result.child.as_mut().map_or(ptr::null_mut(), |child|
        native_icu_resource_reader_take_data((&mut **child as *mut Open).cast()))
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_reader_retain(reader: *const c_void) {
    let _cache = CACHE.lock(); Arc::increment_strong_count(reader.cast::<Reader>());
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_reader_release(reader: *const c_void, pool: *mut *const c_void) -> Failure {
    *pool = ptr::null();
    let value = {
        let _cache = CACHE.lock();
        match Arc::try_unwrap(Arc::from_raw(reader.cast::<Reader>())) {
            Ok(value) => value,
            Err(shared) => { drop(shared); return Failure::success(); }
        }
    };
    *pool = value.pool;
    buffer::native_direct_buffer_release(value.layout.bytes)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_reader_cleanup_next(result: *mut c_void, failure: *mut Failure) -> bool {
    let result = &mut *result.cast::<Open>();
    if let Some(child) = result.child.as_mut() {
        if native_icu_resource_reader_cleanup_next((&mut **child as *mut Open).cast(), failure) { return true; }
    }
    if !result.discard_reader.is_null() {
        *failure = native_icu_resource_reader_release(result.discard_reader, &mut result.discard_reader); return true;
    }
    for value in [&mut result.body, &mut result.input] {
        if !value.is_null() {
            *failure = buffer::native_direct_buffer_release(std::mem::replace(value, ptr::null())); return true;
        }
    }
    false
}
fn drained(result: &Open) -> bool {
    result.reader.is_null() && result.input.is_null() && result.body.is_null()
        && result.discard_reader.is_null() && result.data.is_null()
        && result.child.as_ref().map_or(true, |child| drained(child))
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_reader_result_drained(result: *const c_void) -> bool {
    drained(&*result.cast::<Open>())
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_reader_result_release(result: *mut c_void) -> bool {
    if !drained(&*result.cast::<Open>()) { return false; }
    drop(Box::from_raw(result.cast::<Open>())); true
}

impl Reader {
    fn pool(&self) -> Result<&Reader, Error> {
        if self.pool.is_null() { Err(Error::Invalid("missing pool bundle reference")) }
        else { Ok(unsafe { &*self.pool.cast::<Reader>() }) }
    }
    fn container(&self, resource: i32) -> Result<Arc<Container>, Error> {
        if let Some(value) = self.containers.lock().get(&resource) { return Ok(value.clone()); }
        let value = Arc::new(self.layout.container(resource)?);
        if resource & 0x0fffffff == 0 { return Ok(value); }
        let mut cache = self.containers.lock();
        cache.try_reserve(1).map_err(Error::Allocation)?;
        Ok(cache.entry(resource).or_insert(value).clone())
    }
    fn string_local(&self, resource: i32, v2: bool) -> Result<Arc<Vec<u16>>, Error> {
        if let Some(value) = self.strings.lock().get(&resource) { return Ok(value.clone()); }
        let value = Arc::new(if v2 { self.layout.string_v2(resource)? } else { self.layout.string32(resource)? });
        let mut cache = self.strings.lock(); cache.try_reserve(1).map_err(Error::Allocation)?;
        Ok(cache.entry(resource).or_insert(value).clone())
    }
    fn string(&self, resource: i32) -> Result<Arc<Vec<u16>>, Error> {
        let offset = resource & 0x0fffffff;
        if offset == 0 { return Ok(Arc::new(Vec::new())); }
        if (resource as u32) >> 28 == 6 {
            if offset < self.layout.pool_limit { self.pool()?.string_local(resource, true) }
            else { self.string_local(resource.wrapping_sub(self.layout.pool_limit), true) }
        } else { self.string_local(resource, false) }
    }
    fn key_storage(&self, container: &Container, offset: i32) -> Result<(&[u8], usize), Error> {
        let (bytes, offset) = if container.keys32 {
            if offset >= 0 { (&self.layout.keys, offset) }
            else { (&self.pool()?.layout.keys, offset & 0x7fffffff) }
        } else if offset < self.layout.local_key_limit { (&self.layout.keys, offset) }
        else { (&self.pool()?.layout.keys, offset - self.layout.local_key_limit) };
        Ok((bytes, usize::try_from(offset).map_err(|_| Error::Buffer(2))?))
    }
    fn key(&self, container: &Container, index: i32) -> Result<Option<Vec<u16>>, Error> {
        if index < 0 || index >= container.size { return Ok(None); }
        let (bytes, offset) = self.key_storage(container, container.keys[index as usize])?;
        let bytes = bytes.get(offset..).ok_or(Error::Buffer(2))?;
        let length = bytes.iter().position(|byte| *byte == 0).ok_or(Error::Buffer(2))?;
        let mut result = Vec::new();
        format::reserve(&mut result, length)?;
        // getKey uses ISO_8859_1 (unsigned bytes). compareKeys below deliberately
        // retains Java's signed byte comparison; the two operations are not interchangeable.
        result.extend(bytes[..length].iter().map(|byte| *byte as u16));
        Ok(Some(result))
    }
    fn compare(&self, container: &Container, offset: i32, key: &[u16]) -> Result<i32, Error> {
        let (bytes, mut offset) = self.key_storage(container, offset)?;
        let mut index = 0;
        loop {
            let byte = *bytes.get(offset).ok_or(Error::Buffer(2))? as i8 as i32;
            if byte == 0 { return Ok(if index == key.len() { 0 } else { 1 }); }
            if index == key.len() { return Ok(-1); }
            let delta = key[index] as i32 - byte;
            if delta != 0 { return Ok(delta); }
            offset += 1; index += 1;
        }
    }
}
fn normal(value: i32) -> Query { Query { code: 0, detail: 0, value } }
fn mismatch() -> Query { Query { code: 1, detail: 0, value: 0 } }
fn query(value: Result<i32, Error>) -> Query { match value {
    Ok(value) => normal(value),
    Err(Error::Buffer(detail)) => Query { code: 2, detail, value: 0 },
    Err(Error::Allocation(_)) => Query { code: 4, detail: 0, value: 0 },
    Err(_) => Query { code: 3, detail: 0, value: 0 },
} }
fn is_container(resource: i32) -> bool { matches!((resource as u32) >> 28, 2 | 4 | 5 | 8 | 9) }
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_reader_root(reader: *const c_void) -> i32 { (*reader.cast::<Reader>()).layout.root }
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_reader_no_fallback(reader: *const c_void) -> bool {
    (*reader.cast::<Reader>()).layout.flags & 1 != 0
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_reader_find(reader: *const c_void, table: i32, key: *const u16, length: usize) -> Query {
    if !matches!((table as u32) >> 28, 2 | 4 | 5) { return mismatch(); }
    let reader = &*reader.cast::<Reader>(); let key = std::slice::from_raw_parts(key, length);
    query((|| {
        let table = reader.container(table)?;
        let (mut start, mut limit) = (0, table.size);
        while start < limit {
            let middle = (((start.wrapping_add(limit)) as u32) >> 1) as i32;
            let order = reader.compare(&table, table.keys[middle as usize], key)?;
            if order < 0 { limit = middle; } else if order > 0 { start = middle + 1; }
            else { return table.item(&reader.layout, middle); }
        }
        Ok(-1)
    })())
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_reader_size(reader: *const c_void, resource: i32) -> Query {
    if !is_container(resource) { return mismatch(); }
    query((*reader.cast::<Reader>()).container(resource).map(|value| value.size))
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_reader_value_array_size(value: native_icu_resource_reader_abi::ResourceValue) -> Query {
    if !matches!((value.resource as u32) >> 28, 8 | 9) { return mismatch(); }
    native_icu_resource_reader_size(value.reader, value.resource)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_reader_value_array_entry(value: native_icu_resource_reader_abi::ResourceValue, index: i32, output: *mut native_icu_resource_reader_abi::ResourceValue) -> Query {
    let size = native_icu_resource_reader_value_array_size(value);
    if size.code != 0 { return size; }
    if index < 0 || index >= size.value { return Query { code: 0, detail: 0, value: 0 }; }
    let item = native_icu_resource_reader_item(value.reader, value.resource, index);
    if item.code != 0 { return item; }
    *output = native_icu_resource_reader_abi::ResourceValue { reader: value.reader, resource: item.value };
    Query { code: 0, detail: 0, value: 1 }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_reader_value_table_size(value: native_icu_resource_reader_abi::ResourceValue) -> Query {
    if !matches!((value.resource as u32) >> 28, 2 | 4 | 5) { return mismatch(); }
    native_icu_resource_reader_size(value.reader, value.resource)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_reader_value_table_entry(value: native_icu_resource_reader_abi::ResourceValue, index: i32, context: *mut c_void, key: Text, output: *mut native_icu_resource_reader_abi::ResourceValue) -> Query {
    let size = native_icu_resource_reader_value_table_size(value);
    if size.code != 0 { return size; }
    if index < 0 || index >= size.value { return Query { code: 0, detail: 0, value: 0 }; }
    let key_result = native_icu_resource_reader_key(value.reader, value.resource, index, context, key);
    if key_result.code != 0 { return key_result; }
    let item = native_icu_resource_reader_item(value.reader, value.resource, index);
    if item.code != 0 { return item; }
    *output = native_icu_resource_reader_abi::ResourceValue { reader: value.reader, resource: item.value };
    Query { code: 0, detail: 0, value: 1 }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_reader_item(reader: *const c_void, resource: i32, index: i32) -> Query {
    if !is_container(resource) { return mismatch(); }
    let reader = &*reader.cast::<Reader>();
    query(reader.container(resource).and_then(|value| value.item(&reader.layout, index)))
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_reader_key(reader: *const c_void, table: i32, index: i32, context: *mut c_void, receive: Text) -> Query {
    if !matches!((table as u32) >> 28, 2 | 4 | 5) { return mismatch(); }
    let reader = &*reader.cast::<Reader>();
    query((|| {
        let table = reader.container(table)?;
        match reader.key(&table, index)? {
            Some(key) => { receive(context, key.as_ptr(), key.len()); Ok(0) }
            None => Ok(-1),
        }
    })())
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_reader_string(reader: *const c_void, resource: i32, alias: bool, context: *mut c_void, receive: Text) -> Query {
    let kind = (resource as u32) >> 28;
    if if alias { kind != 3 } else { !matches!(kind, 0 | 6) } { return mismatch(); }
    query((*reader.cast::<Reader>()).string(resource).map(|value| { receive(context, value.as_ptr(), value.len()); 0 }))
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_reader_vector(reader: *const c_void, resource: i32, context: *mut c_void, receive: Ints) -> Query {
    if (resource as u32) >> 28 != 14 { return mismatch(); }
    query((*reader.cast::<Reader>()).layout.vector(resource).map(|value| { receive(context, value.as_ptr(), value.len()); 0 }))
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_reader_binary(reader: *const c_void, resource: i32, context: *mut c_void, receive: Bytes) -> Query {
    if (resource as u32) >> 28 != 1 { return mismatch(); }
    query((*reader.cast::<Reader>()).layout.binary(resource).map(|value| { receive(context, value.as_ptr(), value.len()); 0 }))
}
