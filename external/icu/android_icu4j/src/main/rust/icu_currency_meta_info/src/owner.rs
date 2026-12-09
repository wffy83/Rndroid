// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! Original CurrencyMap/CurrencyMeta fields and ordered CurrencyCollector.
#![allow(missing_docs)]
use native_icu_currency_meta_data_abi::{Failure, Strings, View};
use native_icu_resource_bundle_client::{Access, Error as ResourceError, Node};
use std::{collections::HashSet, ffi::c_void, ptr};
fn text(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}
struct Instance {
    region: Node,
    digits: Node,
}
enum Error {
    Resource(ResourceError),
    Null(i32),
}
impl From<ResourceError> for Error {
    fn from(e: ResourceError) -> Self {
        Self::Resource(e)
    }
}
struct Outcome {
    instance: *const c_void,
    list: Vec<Vec<u16>>,
    error: Option<Error>,
    resources: Access,
}
impl Outcome {
    fn new() -> Self {
        Self {
            instance: ptr::null(),
            list: Vec::new(),
            error: None,
            resources: Access::default(),
        }
    }
    unsafe fn create(&mut self) -> Result<(), Error> {
        let root = self.resources.open_in(
            &text("android/icu/impl/data/icudt72b/curr"),
            &text("supplementalData"),
            0,
        )?;
        let region = self.resources.find(root, &text("CurrencyMap"), 0)?;
        let digits = self.resources.find(root, &text("CurrencyMeta"), 0)?;
        let region = region.map_or(ptr::null(), |p| self.resources.take_node(p));
        let digits = digits.map_or(ptr::null(), |p| self.resources.take_node(p));
        self.instance = Box::into_raw(Box::new(Instance { region, digits })).cast();
        Ok(())
    }
    unsafe fn region(
        &mut self,
        instance: &Instance,
        region: &[u16],
        tender_only: bool,
    ) -> Result<(), Error> {
        if instance.region.is_null() {
            return Err(Error::Null(0));
        }
        let region = match self.resources.find(instance.region, region, 2)? {
            Some(p) => p,
            None => return Ok(()),
        };
        let mut seen = HashSet::new();
        for i in 0..self.resources.size(region)? {
            let record = self.resources.at_index(region, i)?.ok_or(Error::Null(1))?;
            if self.resources.size(record)? == 0 {
                continue;
            } // Original AQ empty array.
            let id = self
                .resources
                .find(record, &text("id"), 1)?
                .ok_or(Error::Null(2))?;
            let code = self.resources.string(id)?;
            if tender_only {
                if let Some(tender) = self.resources.find(record, &text("tender"), 1)? {
                    if self.resources.string(tender)? != text("true") {
                        continue;
                    }
                }
            }
            // Read every required record, even after the first currency was found.
            // No current-date filter: CurrencyFilter.onRegion uses the full time range.
            if !seen.contains(&code) {
                seen.try_reserve(1).map_err(|_| ResourceError::Allocation)?;
                self.list
                    .try_reserve(1)
                    .map_err(|_| ResourceError::Allocation)?;
                seen.insert(code.clone());
                self.list.push(code);
            }
        }
        Ok(())
    }
    unsafe fn finish(mut self, result: Result<(), Error>) -> *mut c_void {
        self.error = result.err();
        self.resources.finish();
        Box::into_raw(Box::new(self)).cast()
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_meta_data_create() -> *mut c_void {
    let mut out = Outcome::new();
    let result = out.create();
    out.finish(result)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_meta_data_take(result: *mut c_void) -> *const c_void {
    std::mem::replace(&mut (*result.cast::<Outcome>()).instance, ptr::null())
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_meta_data_release(
    instance: *const c_void,
) -> *mut c_void {
    let instance = Box::from_raw(instance as *mut Instance);
    let mut out = Outcome::new();
    for node in [instance.region, instance.digits] {
        if !node.is_null() {
            out.resources.release_node(node);
        }
    }
    out.finish(Ok(()))
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_meta_data_region(
    instance: *const c_void,
    region: *const u16,
    length: usize,
    tender: bool,
) -> *mut c_void {
    let mut out = Outcome::new();
    let result = out.region(
        &*instance.cast::<Instance>(),
        std::slice::from_raw_parts(region, length),
        tender,
    );
    out.finish(result)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_meta_data_view(
    result: *const c_void,
    view: *mut View,
) {
    let out = &*result.cast::<Outcome>();
    let mut v = View {
        code: 0,
        query_code: 0,
        detail: 0,
        source: ptr::null(),
        instance: out.instance,
    };
    match &out.error {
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
        Some(Error::Null(detail)) => {
            v.code = 4;
            v.detail = *detail;
        }
        None => (),
    }
    *view = v;
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_meta_data_list(
    result: *const c_void,
    context: *mut c_void,
    receive: Strings,
) {
    let list = &(*result.cast::<Outcome>()).list;
    for (i, value) in list.iter().enumerate() {
        receive(context, i, list.len(), value.as_ptr(), value.len());
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_meta_data_take_error(
    result: *mut c_void,
) -> *mut c_void {
    match &(*result.cast::<Outcome>()).error {
        Some(Error::Resource(e)) => e.take_data_error(),
        _ => ptr::null_mut(),
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_meta_data_cleanup_next(
    result: *mut c_void,
    failure: *mut Failure,
) -> bool {
    (*result.cast::<Outcome>()).resources.cleanup(failure)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_meta_data_drained(result: *const c_void) -> bool {
    let out = &*result.cast::<Outcome>();
    out.instance.is_null() && out.resources.drained()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_meta_data_result_release(result: *mut c_void) -> bool {
    if !native_icu_currency_meta_data_drained(result) {
        return false;
    }
    let mut out = Box::from_raw(result.cast::<Outcome>());
    out.resources.release();
    true
}
