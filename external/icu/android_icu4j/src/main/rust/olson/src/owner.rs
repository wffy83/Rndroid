// Copyright (C) 2006-2014 IBM; 2016 and later Unicode, Inc.
// License & terms of use: http://www.unicode.org/copyright.html
//! Original OlsonTimeZone system-data construction and historical/final offsets.
#![allow(missing_docs)]
use native_icu_olson_abi::{Failure, Query, View};
use native_icu_resource_bundle_client::{Access, Error as ResourceError, Node};
use native_icu_simple_time_zone_abi as simple;
use std::{
    ffi::c_void,
    ptr,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Weak,
    },
};
fn text(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}
enum Error {
    Resource(ResourceError),
    IllegalArgument,
    InvalidFormat,
}
impl From<ResourceError> for Error {
    fn from(e: ResourceError) -> Self {
        Self::Resource(e)
    }
}
struct FinalZone(*const c_void);
// Only immutable offset/clone calls are exposed to Olson; no cross-owner mutation.
unsafe impl Send for FinalZone {}
unsafe impl Sync for FinalZone {}
impl Drop for FinalZone {
    fn drop(&mut self) {
        unsafe {
            simple::native_icu_simple_zone_release(self.0);
        }
    }
}
impl Clone for FinalZone {
    fn clone(&self) -> Self {
        Self(unsafe { simple::native_icu_simple_zone_clone(self.0) })
    }
}
struct Zone {
    id: Vec<u16>,
    transitions: Arc<Vec<i64>>,
    offsets: Arc<Vec<i32>>,
    types: Arc<Vec<u8>>,
    final_zone: Option<FinalZone>,
    final_start: f64,
    frozen: AtomicBool,
}
unsafe extern "C" fn is_frozen(zone: *const c_void) -> bool {
    (*zone.cast::<Zone>()).frozen.load(Ordering::Acquire)
}
static TIMEZONE_OPERATIONS: native_icu_time_zone_abi::Operations =
    native_icu_time_zone_abi::Operations {
        retain: native_icu_olson_retain,
        release: native_icu_olson_release,
        is_frozen,
        freeze: native_icu_olson_freeze,
        clone_thawed: native_icu_olson_clone_thawed,
        id: native_icu_olson_id,
        offsets: timezone_offsets,
    };
unsafe extern "C" fn timezone_offsets(zone: *const c_void, date: i64, local: bool, offsets: *mut i32)
    -> native_icu_time_zone_abi::Query {
    let q = native_icu_olson_offsets(zone, date, local, offsets);
    native_icu_time_zone_abi::Query { code: q.code, index: q.index, length: q.length }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_olson_as_timezone(
    zone: *const c_void,
) -> native_icu_time_zone_abi::Reference {
    native_icu_time_zone_abi::Reference {
        object: zone,
        operations: &TIMEZONE_OPERATIONS,
    }
}
impl Zone {
    unsafe fn construct(a: &mut Access, top: Node, res: Node, id: &[u16]) -> Result<Self, Error> {
        if top.is_null() || res.is_null() {
            return Err(Error::IllegalArgument);
        }
        let mut transitions = Vec::new();
        for (key, pairs) in [
            ("transPre32", true),
            ("trans", false),
            ("transPost32", true),
        ] {
            let values = (|| -> Result<Vec<i32>, ResourceError> {
                let r = a.get(res, &text(key))?;
                a.vector(r)
            })();
            match values {
                Err(e) if e.is_missing() => {}
                Err(e) => return Err(e.into()),
                Ok(v) => {
                    if pairs {
                        if v.len() % 2 != 0 {
                            return Err(Error::InvalidFormat);
                        }
                        for pair in v.chunks_exact(2) {
                            transitions.push(
                                ((i64::from(pair[0]) & 0xffffffff) << 32)
                                    | (i64::from(pair[1]) & 0xffffffff),
                            );
                        }
                    } else {
                        transitions.extend(v.into_iter().map(i64::from));
                    }
                }
            }
        }
        let r = a.get(res, &text("typeOffsets"))?;
        let offsets = a.vector(r)?;
        if offsets.len() < 2 || offsets.len() > 0x7ffe || offsets.len() % 2 != 0 {
            return Err(Error::InvalidFormat);
        }
        let types = if transitions.is_empty() {
            Vec::new()
        } else {
            let r = a.get(res, &text("typeMap"))?;
            let values = a.binary(r)?;
            if values.len() != transitions.len() {
                return Err(Error::InvalidFormat);
            }
            values
        };
        let mut rule_found = false;
        let final_rule = (|| -> Result<Option<(FinalZone, f64)>, Error> {
            let r = a.get(res, &text("finalRule"))?;
            let rule_id = a.string(r)?;
            rule_found = true;
            let r = a.get(res, &text("finalRaw"))?;
            let raw = a.int(r)?.wrapping_mul(1000);
            let rules = a.get(top, &text("Rules"))?;
            let r = a.get(rules, &rule_id)?;
            let data = a.vector(r)?;
            if data.len() != 11 {
                return Err(Error::InvalidFormat);
            }
            let mut zone = ptr::null();
            if simple::native_icu_simple_zone_create(
                raw,
                id.as_ptr(),
                id.len(),
                data.as_ptr(),
                &mut zone,
            ) != 0
            {
                return Err(Error::IllegalArgument);
            }
            let zone = FinalZone(zone);
            let r = a.get(res, &text("finalYear"))?;
            let year = a.int(r)?;
            let start = native_icu_grego_abi::native_icu_grego_fields_day(year, 0, 1)
                .wrapping_mul(86400000) as f64;
            Ok(Some((zone, start)))
        })();
        let final_rule = match final_rule {
            Err(Error::Resource(e)) if e.is_missing() => {
                if rule_found {
                    return Err(Error::InvalidFormat);
                }
                None
            }
            Err(e) => return Err(e),
            Ok(value) => value,
        };
        let (final_zone, final_start) = match final_rule {
            Some((zone, start)) => (Some(zone), start),
            None => (None, f64::MAX),
        };
        Ok(Self {
            id: id.to_vec(),
            transitions: Arc::new(transitions),
            offsets: Arc::new(offsets),
            types: Arc::new(types),
            final_zone,
            final_start,
            frozen: AtomicBool::new(false),
        })
    }
    fn at(&self, transition: isize, dst: bool) -> Result<i32, Query> {
        let index = if transition < 0 {
            0
        } else {
            usize::from(self.types[transition as usize]) * 2
        } + usize::from(dst);
        self.offsets.get(index).copied().ok_or(Query {
            code: 2,
            index: index as i32,
            length: self.offsets.len(),
        })
    }
    fn historical(&self, date: i64, local: bool, out: &mut [i32]) -> Result<(), Query> {
        let sec = date.div_euclid(1000);
        let mut index = -1;
        if !self.transitions.is_empty() && (local || sec >= self.transitions[0]) {
            for i in (0..self.transitions.len()).rev() {
                let mut transition = self.transitions[i];
                if local && sec >= transition.wrapping_sub(86400) {
                    let raw_before = self.at(i as isize - 1, false)?;
                    let dst_before = self.at(i as isize - 1, true)?;
                    let before = raw_before.wrapping_add(dst_before);
                    let raw_after = self.at(i as isize, false)?;
                    let dst_after = self.at(i as isize, true)?;
                    let after = raw_after.wrapping_add(dst_after);
                    // getOffset uses LOCAL_FORMER for gaps and LOCAL_LATTER for overlaps:
                    // both choose offsetAfter for the local transition boundary.
                    transition = transition.wrapping_add(i64::from(after));
                    let _ = before;
                }
                if sec >= transition {
                    index = i as isize;
                    break;
                }
            }
        }
        out[0] = self.at(index, false)?.wrapping_mul(1000);
        out[1] = self.at(index, true)?.wrapping_mul(1000);
        Ok(())
    }
}
struct Outcome {
    zone: Option<Arc<Zone>>,
    error: Option<Error>,
    resources: Access,
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_olson_create(
    top: Node,
    res: Node,
    id: *const u16,
    length: usize,
) -> *mut c_void {
    let mut resources = Access::default();
    let result = Zone::construct(
        &mut resources,
        top,
        res,
        std::slice::from_raw_parts(id, length),
    );
    resources.finish();
    let (zone, error) = match result {
        Ok(z) => (Some(Arc::new(z)), None),
        Err(e) => (None, Some(e)),
    };
    Box::into_raw(Box::new(Outcome {
        zone,
        error,
        resources,
    }))
    .cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_olson_view(result: *const c_void, output: *mut View) {
    let result = &*result.cast::<Outcome>();
    let mut v = View {
        code: 0,
        detail: 0,
        query_code: 0,
        source: ptr::null(),
        zone: result
            .zone
            .as_ref()
            .map_or(ptr::null(), |z| Arc::as_ptr(z).cast()),
    };
    match &result.error {
        None => {}
        Some(Error::Resource(ResourceError::Bundle(p))) => {
            v.code = 1;
            v.source = *p;
        }
        Some(Error::Resource(ResourceError::Query { code, detail })) => {
            v.code = 2;
            v.detail = *detail;
            v.query_code = *code;
        }
        Some(Error::Resource(ResourceError::Allocation)) => v.code = 3,
        Some(Error::IllegalArgument) => v.code = 4,
        Some(Error::InvalidFormat) => v.code = 5,
    }
    *output = v;
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_olson_take(result: *mut c_void) -> *const c_void {
    (*result.cast::<Outcome>())
        .zone
        .take()
        .map_or(ptr::null(), |z| Arc::into_raw(z).cast())
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_olson_take_data_error(result: *mut c_void) -> *mut c_void {
    match &(*result.cast::<Outcome>()).error {
        Some(Error::Resource(e)) => e.take_data_error(),
        _ => ptr::null_mut(),
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_olson_cleanup_next(
    result: *mut c_void,
    failure: *mut Failure,
) -> bool {
    (*result.cast::<Outcome>()).resources.cleanup(failure)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_olson_result_drained(result: *const c_void) -> bool {
    (*result.cast::<Outcome>()).resources.drained()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_olson_result_release(result: *mut c_void) -> bool {
    let p = result.cast::<Outcome>();
    if !(*p).resources.drained() {
        return false;
    }
    (*p).resources.release();
    drop(Box::from_raw(p));
    true
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_olson_retain(zone: *const c_void) {
    Arc::increment_strong_count(zone.cast::<Zone>());
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_olson_release(zone: *const c_void) {
    drop(Arc::from_raw(zone.cast::<Zone>()));
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_olson_freeze(zone: *const c_void) {
    (*zone.cast::<Zone>()).frozen.store(true, Ordering::Release);
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_olson_clone_thawed(zone: *const c_void) -> *const c_void {
    let z = &*zone.cast::<Zone>();
    Arc::into_raw(Arc::new(Zone {
        id: z.id.clone(),
        transitions: z.transitions.clone(),
        offsets: z.offsets.clone(),
        types: z.types.clone(),
        final_zone: z.final_zone.clone(),
        final_start: z.final_start,
        frozen: AtomicBool::new(false),
    }))
    .cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_olson_weak(zone: *const c_void) -> *mut c_void {
    let strong = std::mem::ManuallyDrop::new(Arc::from_raw(zone.cast::<Zone>()));
    Box::into_raw(Box::new(Arc::downgrade(&strong))).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_olson_weak_upgrade(weak: *const c_void) -> *const c_void {
    (*weak.cast::<Weak<Zone>>())
        .upgrade()
        .map_or(ptr::null(), |z| Arc::into_raw(z).cast())
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_olson_weak_release(weak: *mut c_void) {
    drop(Box::from_raw(weak.cast::<Weak<Zone>>()));
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_olson_offsets(
    zone: *const c_void,
    date: i64,
    local: bool,
    offsets: *mut i32,
) -> Query {
    let z = &*zone.cast::<Zone>();
    if let Some(final_zone) = &z.final_zone {
        if date as f64 >= z.final_start {
            return Query {
                code: simple::native_icu_simple_zone_offsets(final_zone.0, date, local, offsets),
                ..Query::default()
            };
        }
    }
    match z.historical(date, local, std::slice::from_raw_parts_mut(offsets, 2)) {
        Ok(()) => Query::default(),
        Err(e) => e,
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_olson_id(
    zone: *const c_void,
    context: *mut c_void,
    receive: native_icu_resource_bundle_abi::Text,
) {
    let id = &(*zone.cast::<Zone>()).id;
    receive(context, id.as_ptr(), id.len());
}
