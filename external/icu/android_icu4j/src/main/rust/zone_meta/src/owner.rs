// Copyright (C) 2007-2016 IBM; 2016 and later Unicode, Inc.
// License & terms of use: http://www.unicode.org/copyright.html
//! Original ZoneMeta Names and system-zone caches, with real Bundle/Olson calls.
#![allow(missing_docs)]
mod custom;
use native_icu_olson_abi as olson;
use native_icu_resource_bundle_abi as bundle;
use native_icu_resource_bundle_client::{Access, Error as ResourceError};
use native_icu_zone_meta_abi::{Failure, View};
use once_cell::sync::Lazy;
use parking_lot::{Mutex, ReentrantMutex};
use std::{cell::RefCell, collections::HashMap, ffi::c_void, mem::MaybeUninit, ptr, sync::Arc};
fn text(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}
type Names = Arc<Vec<Vec<u16>>>;
static ZONEIDS: Lazy<ReentrantMutex<RefCell<Option<Names>>>> =
    Lazy::new(|| ReentrantMutex::new(RefCell::new(None)));
struct WeakZone(*mut c_void);
// Opaque original Olson Weak<Zone>; immutable weak operations are thread safe.
unsafe impl Send for WeakZone {}
impl Drop for WeakZone {
    fn drop(&mut self) {
        unsafe { olson::native_icu_olson_weak_release(self.0) }
    }
}
enum Entry {
    Null,
    Soft(Option<WeakZone>),
}
static SYSTEM_ZONES: Lazy<Mutex<HashMap<Vec<u16>, Entry>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));
enum Error {
    Resource(ResourceError),
    Olson(*mut c_void),
    NullCacheReset,
}
impl From<ResourceError> for Error {
    fn from(e: ResourceError) -> Self {
        Self::Resource(e)
    }
}
struct Outcome {
    zone: *const c_void,
    error: Option<Error>,
    resources: Access,
    olson_results: Vec<*mut c_void>,
    next: usize,
}
impl Outcome {
    fn new() -> Self {
        Self {
            zone: ptr::null(),
            error: None,
            resources: Access::default(),
            olson_results: Vec::new(),
            next: 0,
        }
    }
    unsafe fn names(&mut self) -> Result<Names, Error> {
        let lock = ZONEIDS.lock();
        if let Some(names) = lock.borrow().as_ref() {
            return Ok(names.clone());
        }
        let loaded = (|| -> Result<Vec<Vec<u16>>, ResourceError> {
            let top = self.resources.open(&text("zoneinfo64"), 0)?;
            let names = self.resources.get(top, &text("Names"))?;
            self.resources.strings(names)
        })();
        let names = match loaded {
            Ok(names) => names,
            Err(e) if e.is_missing() => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        let names = Arc::new(names);
        *lock.borrow_mut() = Some(names.clone());
        Ok(names)
    }
    unsafe fn create(&mut self, id: &[u16]) -> Result<*const c_void, Error> {
        // SystemTimeZoneCache.createInstance opens top before openOlsonResource
        // enters getZoneIndex/getZoneIDs. Do not move Names ahead of that open.
        let created = (|| -> Result<*const c_void, Error> {
            let top = self.resources.open(&text("zoneinfo64"), 0)?;
            let names = self.names()?;
            let mut found = None;
            if !names.is_empty() {
                let (mut start, mut limit, mut last) = (0, names.len(), usize::MAX);
                loop {
                    let mid = (start + limit) / 2;
                    if last == mid {
                        break;
                    }
                    last = mid;
                    match id.cmp(names[mid].as_slice()) {
                        std::cmp::Ordering::Equal => {
                            found = Some(mid);
                            break;
                        }
                        std::cmp::Ordering::Less => limit = mid,
                        std::cmp::Ordering::Greater => start = mid,
                    }
                }
            }
            let index = match found {
                Some(i) => i,
                None => return Ok(ptr::null()),
            };
            let zones = self.resources.get(top, &text("Zones"))?;
            let mut resource = self.resources.index(zones, index as i32)?;
            if self.resources.kind(resource) == 7 {
                let target = self.resources.int(resource)?;
                resource = self.resources.index(zones, target)?;
            }
            let result = olson::native_icu_olson_create(top, resource, id.as_ptr(), id.len());
            self.olson_results.push(result);
            let mut view = MaybeUninit::uninit();
            olson::native_icu_olson_view(result, view.as_mut_ptr());
            let view = view.assume_init();
            if view.code != 0 {
                if view.code == 1 {
                    let mut source = MaybeUninit::uninit();
                    bundle::native_icu_bundle_view(view.source, source.as_mut_ptr());
                    if source.assume_init().code == 1 {
                        return Ok(ptr::null());
                    }
                }
                return Err(Error::Olson(result));
            }
            let zone = olson::native_icu_olson_take(result);
            olson::native_icu_olson_freeze(zone);
            Ok(zone)
        })();
        match created {
            Err(Error::Resource(e)) if e.is_missing() => Ok(ptr::null()),
            other => other,
        }
    }
    unsafe fn get(&mut self, id: &[u16]) -> Result<*const c_void, Error> {
        {
            let cache = SYSTEM_ZONES.lock();
            match cache.get(id) {
                Some(Entry::Null) => return Ok(ptr::null()),
                Some(Entry::Soft(Some(weak))) => {
                    let zone = olson::native_icu_olson_weak_upgrade(weak.0);
                    if !zone.is_null() {
                        return Ok(zone);
                    }
                }
                _ => {}
            }
        }
        // Original SoftCache creates outside its map/reset lock.
        let created = self.create(id)?;
        let mut cache = SYSTEM_ZONES.lock();
        match cache.get_mut(id) {
            None => {
                let entry = if created.is_null() {
                    Entry::Null
                } else {
                    Entry::Soft(Some(WeakZone(olson::native_icu_olson_weak(created))))
                };
                cache.insert(id.to_vec(), entry);
                Ok(created)
            }
            Some(Entry::Null) => {
                if created.is_null() {
                    Ok(created)
                } else {
                    olson::native_icu_olson_release(created);
                    Err(Error::NullCacheReset)
                }
            }
            Some(Entry::Soft(slot)) => {
                let winner = slot
                    .as_ref()
                    .map_or(ptr::null(), |w| olson::native_icu_olson_weak_upgrade(w.0));
                if !winner.is_null() {
                    if !created.is_null() {
                        olson::native_icu_olson_release(created);
                    }
                    Ok(winner)
                } else {
                    *slot = if created.is_null() {
                        None
                    } else {
                        Some(WeakZone(olson::native_icu_olson_weak(created)))
                    };
                    Ok(created)
                }
            }
        }
    }
    unsafe fn drained(&self) -> bool {
        self.resources.drained()
            && self
                .olson_results
                .iter()
                .all(|r| olson::native_icu_olson_result_drained(*r))
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_zone_meta_system(id: *const u16, length: usize) -> *mut c_void {
    let mut out = Outcome::new();
    match out.get(std::slice::from_raw_parts(id, length)) {
        Ok(z) => out.zone = z,
        Err(e) => out.error = Some(e),
    }
    out.resources.finish();
    Box::into_raw(Box::new(out)).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_zone_meta_view(result: *const c_void, output: *mut View) {
    let r = &*result.cast::<Outcome>();
    let mut v = View {
        code: 0,
        detail: 0,
        query_code: 0,
        zone: r.zone,
        source: ptr::null(),
    };
    match &r.error {
        None => {}
        Some(Error::Resource(ResourceError::Bundle(p))) => {
            v.code = 1;
            v.source = *p;
        }
        Some(Error::Resource(ResourceError::Query { code, detail })) => {
            v.code = 2;
            v.query_code = *code;
            v.detail = *detail;
        }
        Some(Error::Resource(ResourceError::Allocation)) => v.code = 3,
        Some(Error::Olson(p)) => {
            v.code = 4;
            v.source = *p;
        }
        Some(Error::NullCacheReset) => v.code = 5,
    }
    *output = v;
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_zone_meta_take(result: *mut c_void) -> *const c_void {
    std::mem::replace(&mut (*result.cast::<Outcome>()).zone, ptr::null())
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_zone_meta_take_data_error(result: *mut c_void) -> *mut c_void {
    match &(*result.cast::<Outcome>()).error {
        Some(Error::Resource(e)) => e.take_data_error(),
        Some(Error::Olson(p)) => olson::native_icu_olson_take_data_error(*p),
        _ => ptr::null_mut(),
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_zone_meta_cleanup_next(
    result: *mut c_void,
    failure: *mut Failure,
) -> bool {
    let r = &mut *result.cast::<Outcome>();
    while let Some(child) = r.olson_results.get(r.next) {
        if olson::native_icu_olson_cleanup_next(*child, failure) {
            return true;
        }
        r.next += 1;
    }
    r.resources.cleanup(failure)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_zone_meta_result_drained(result: *const c_void) -> bool {
    (*result.cast::<Outcome>()).drained()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_zone_meta_result_release(result: *mut c_void) -> bool {
    let r = &mut *result.cast::<Outcome>();
    if !r.drained() {
        return false;
    }
    for child in r.olson_results.drain(..) {
        assert!(olson::native_icu_olson_result_release(child));
    }
    r.resources.release();
    if !r.zone.is_null() {
        olson::native_icu_olson_release(r.zone);
    }
    drop(Box::from_raw(result.cast::<Outcome>()));
    true
}
