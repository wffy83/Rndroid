// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! ICUService.getKey: original factory read lock and independently published cache.
#![allow(missing_docs)]
use native_icu_service_abi::{Factory, Key, Span, View};
use parking_lot::{Mutex, RwLock};
use std::{collections::HashMap, ffi::c_void, ptr, sync::Arc};
struct Entry {
    descriptor: Vec<u16>,
    value: *const c_void,
    release: unsafe extern "C" fn(*const c_void),
}
unsafe impl Send for Entry {}
unsafe impl Sync for Entry {}
impl Drop for Entry {
    fn drop(&mut self) {
        unsafe {
            (self.release)(self.value);
        }
    }
}
type Cache = Mutex<HashMap<Vec<u16>, Arc<Entry>>>;
struct Service {
    // The reached NFService registers one builtin factory. Keep ICUService's own
    // factory lock; recursive factory reads do not deadlock behind waiting writers.
    factory: RwLock<Factory>,
    cache: Mutex<Option<Arc<Cache>>>,
}
struct ResultOwner {
    entry: Option<Arc<Entry>>,
    failed: bool,
    pending: Vec<*mut c_void>,
    next: usize,
}
impl ResultOwner {
    fn new() -> Self {
        Self {
            entry: None,
            failed: false,
            pending: Vec::new(),
            next: 0,
        }
    }
    unsafe fn get(&mut self, service: &Service, address: *const c_void, key: *const Key) {
        if key.is_null() {
            return;
        } // original handleDefault(null) returns null
        let key_ref = &*key;
        let factory = service.factory.read_recursive();
        let cache = service
            .cache
            .lock()
            .clone()
            .unwrap_or_else(|| Arc::new(Mutex::new(HashMap::new())));
        let mut aliases = Vec::new();
        let mut put_in_cache = false;
        loop {
            let mut descriptor = Span {
                data: ptr::null(),
                length: 0,
            };
            assert!((key_ref.descriptor)(key_ref.context, &mut descriptor));
            let descriptor =
                std::slice::from_raw_parts(descriptor.data, descriptor.length).to_vec();
            let cached = cache.lock().get(&descriptor).cloned();
            if let Some(entry) = cached {
                self.entry = Some(entry);
                break;
            }
            put_in_cache = true;
            // Original factory callback runs under factoryLock.read, but never a
            // native map/field lock. Reentrant lookups obtain their own cache snapshot.
            let reply = (factory.create)(factory.context, key, address);
            if !reply.result.is_null() {
                self.pending.push(reply.result);
            }
            if reply.failed {
                assert!(reply.value.is_null());
                self.failed = true;
                return; // finally releases factoryLock; no absence or cache publication
            }
            if !reply.value.is_null() {
                self.entry = Some(Arc::new(Entry {
                    descriptor,
                    value: reply.value,
                    release: factory.release_value,
                }));
                break;
            }
            aliases.push(descriptor);
            if !(key_ref.fallback)(key_ref.context) {
                break;
            }
        }
        if let Some(entry) = &self.entry {
            if put_in_cache {
                // ConcurrentHashMap.put, not putIfAbsent: keep the original winner
                // and publication semantics, including replacing another fresh cache.
                let old = cache.lock().insert(entry.descriptor.clone(), entry.clone());
                drop(old);
                for descriptor in aliases {
                    let old = cache.lock().insert(descriptor, entry.clone());
                    drop(old);
                }
                let old = service.cache.lock().replace(cache);
                drop(old);
            }
        }
        // No factory match is original handleDefault, not a cached null entry.
    }
}
#[no_mangle]
pub extern "C" fn native_icu_service_create(factory: Factory) -> *mut c_void {
    Box::into_raw(Box::new(Service {
        factory: RwLock::new(factory),
        cache: Mutex::new(None),
    }))
    .cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_service_release(service: *mut c_void) {
    drop(Box::from_raw(service.cast::<Service>()));
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_service_clear_cache(service: *const c_void) {
    let old = (*service.cast::<Service>()).cache.lock().take();
    drop(old); // Do not release values while holding the cache pointer lock.
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_service_get_key(
    service: *const c_void,
    key: *const Key,
) -> *mut c_void {
    let mut out = ResultOwner::new();
    out.get(&*service.cast::<Service>(), service, key);
    Box::into_raw(Box::new(out)).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_service_view(result: *const c_void, output: *mut View) {
    let out = &*result.cast::<ResultOwner>();
    let mut descriptor = out
        .entry
        .as_ref()
        .map_or(&[][..], |e| e.descriptor.as_slice());
    if descriptor.first() == Some(&47) {
        descriptor = &descriptor[1..];
    }
    *output = View {
        failed: out.failed,
        value: out.entry.as_ref().map_or(ptr::null(), |e| e.value),
        actual_descriptor: Span {
            data: descriptor.as_ptr(),
            length: descriptor.len(),
        },
    };
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_service_take_factory_result(
    result: *mut c_void,
) -> *mut c_void {
    let out = &mut *result.cast::<ResultOwner>();
    if out.next == out.pending.len() {
        return ptr::null_mut();
    }
    let p = out.pending[out.next];
    out.next += 1;
    p
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_service_result_drained(result: *const c_void) -> bool {
    let out = &*result.cast::<ResultOwner>();
    out.next == out.pending.len()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_service_result_release(result: *mut c_void) -> bool {
    if !native_icu_service_result_drained(result) {
        return false;
    }
    drop(Box::from_raw(result.cast::<ResultOwner>()));
    true
}
