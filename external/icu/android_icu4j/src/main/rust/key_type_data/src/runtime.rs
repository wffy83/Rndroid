// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! Unique KeyTypeData state and its real ICUResourceBundle consumer.
#![allow(missing_docs)]
use native_icu_key_type_data::{Data, Error, ResourceBundle};
use native_icu_key_type_data_abi::{Failure, View};
use native_icu_resource_bundle_abi as bundle;
use once_cell::sync::Lazy;
use parking_lot::ReentrantMutex;
use std::{cell::RefCell, ffi::c_void, mem::MaybeUninit, ptr, sync::Arc};

struct State {
    initializing: bool,
    data: Option<Arc<Data>>,
}
static KEYMAP: Lazy<ReentrantMutex<RefCell<State>>> = Lazy::new(|| {
    ReentrantMutex::new(RefCell::new(State {
        initializing: false,
        data: None,
    }))
});

#[derive(Debug)]
enum ResourceError {
    Bundle(*mut c_void),
    Query { code: i32, detail: i32 },
    Allocation,
}
#[derive(Default)]
struct Resources {
    nodes: Vec<*const c_void>,
    results: Vec<*mut c_void>,
    next: usize,
}
impl Resources {
    unsafe fn take(&mut self, result: *mut c_void) -> Result<*const c_void, ResourceError> {
        self.results.push(result);
        let mut view = MaybeUninit::uninit();
        bundle::native_icu_bundle_view(result, view.as_mut_ptr());
        if view.assume_init().code != 0 {
            return Err(ResourceError::Bundle(result));
        }
        let node = bundle::native_icu_bundle_take(result);
        assert!(
            !node.is_null(),
            "successful getBundleInstance/get/index returns a node"
        );
        self.nodes.push(node);
        Ok(node)
    }
    fn query(value: bundle::Query) -> Result<i32, ResourceError> {
        if value.code == 0 {
            Ok(value.value)
        } else {
            Err(ResourceError::Query {
                code: value.code,
                detail: value.detail,
            })
        }
    }
    unsafe fn finish(&mut self) {
        while let Some(node) = self.nodes.pop() {
            self.results.push(bundle::native_icu_bundle_release(node));
        }
    }
    unsafe fn cleanup(&mut self, failure: *mut Failure) -> bool {
        while let Some(result) = self.results.get(self.next) {
            if bundle::native_icu_bundle_cleanup_next(*result, failure) {
                return true;
            }
            self.next += 1;
        }
        false
    }
    unsafe fn drained(&self) -> bool {
        self.nodes.is_empty()
            && self
                .results
                .iter()
                .all(|r| bundle::native_icu_bundle_result_drained(*r))
    }
    unsafe fn release(&mut self) {
        for result in self.results.drain(..) {
            assert!(bundle::native_icu_bundle_result_release(result));
        }
    }
}
unsafe extern "C" fn collect(context: *mut c_void, data: *const u16, length: usize) {
    let output = &mut *context.cast::<Result<Vec<u16>, ResourceError>>();
    if let Ok(value) = output {
        if value.try_reserve(length).is_err() {
            *output = Err(ResourceError::Allocation);
        } else {
            value.extend_from_slice(std::slice::from_raw_parts(data, length));
        }
    }
}
impl ResourceBundle for Resources {
    type Node = *const c_void;
    type Error = ResourceError;
    fn open_direct(&mut self, name: &[u16]) -> Result<Self::Node, Self::Error> {
        unsafe { self.take(bundle::native_icu_bundle_open(name.as_ptr(), name.len(), 3)) }
    }
    fn get(&mut self, node: Self::Node, key: &[u16]) -> Result<Self::Node, Self::Error> {
        unsafe { self.take(bundle::native_icu_bundle_get(node, key.as_ptr(), key.len())) }
    }
    fn index(&mut self, node: Self::Node, index: i32) -> Result<Self::Node, Self::Error> {
        unsafe { self.take(bundle::native_icu_bundle_index(node, index)) }
    }
    fn size(&mut self, node: Self::Node) -> Result<i32, Self::Error> {
        Self::query(unsafe { bundle::native_icu_bundle_size(node) })
    }
    fn key(&mut self, node: Self::Node) -> Result<Option<Vec<u16>>, Self::Error> {
        let mut result = Ok(Vec::new());
        let null = unsafe {
            bundle::native_icu_bundle_key(
                node,
                (&mut result as *mut Result<Vec<u16>, ResourceError>).cast(),
                collect,
            )
        };
        if null {
            Ok(None)
        } else {
            result.map(Some)
        }
    }
    fn string(&mut self, node: Self::Node) -> Result<Vec<u16>, Self::Error> {
        let mut result = Ok(Vec::new());
        Self::query(unsafe {
            bundle::native_icu_bundle_string(
                node,
                (&mut result as *mut Result<Vec<u16>, ResourceError>).cast(),
                collect,
            )
        })?;
        result
    }
    fn is_missing(error: &Self::Error) -> bool {
        if let ResourceError::Bundle(result) = error {
            let mut view = MaybeUninit::uninit();
            unsafe {
                bundle::native_icu_bundle_view(*result, view.as_mut_ptr());
                view.assume_init().code == 1
            }
        } else {
            false
        }
    }
}
struct Outcome {
    value: Option<Vec<u16>>,
    error: Option<Error<ResourceError>>,
    resources: Resources,
}
fn lookup(key: &[u16], value: Option<&[u16]>) -> Outcome {
    let mut resources = Resources::default();
    let result = (|| {
        let lock = KEYMAP.lock();
        let ready = {
            let state = lock.borrow();
            if state.initializing || state.data.is_some() {
                state.data.clone()
            } else {
                None
            }
        };
        let data = if let Some(data) = ready {
            data
        } else {
            {
                let mut state = lock.borrow_mut();
                state.initializing = true;
                state.data = Some(Arc::new(Data::empty()));
            }
            // Keep the original initialization monitor but never a RefCell
            // borrow across Bundle -> ULocale -> KeyTypeData same-thread reentry.
            let built = Data::load(&mut resources, |partial| {
                lock.borrow_mut().data = Some(Arc::new(partial.clone()));
            });
            let mut state = lock.borrow_mut();
            state.initializing = false;
            match built {
                Ok(data) => {
                    let data = Arc::new(data);
                    state.data = Some(data.clone());
                    data
                }
                Err(error) => {
                    state.data = None;
                    return Err(error);
                }
            }
        };
        Ok(match value {
            Some(value) => data.legacy_type(key, value),
            None => data.legacy_key(key),
        })
    })();
    unsafe {
        resources.finish();
    }
    match result {
        Ok(value) => Outcome {
            value,
            error: None,
            resources,
        },
        Err(error) => Outcome {
            value: None,
            error: Some(error),
            resources,
        },
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_key_type_legacy_key(
    key: *const u16,
    length: usize,
) -> *mut c_void {
    Box::into_raw(Box::new(lookup(
        std::slice::from_raw_parts(key, length),
        None,
    )))
    .cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_key_type_legacy_type(
    key: *const u16,
    length: usize,
    value: *const u16,
    value_length: usize,
) -> *mut c_void {
    Box::into_raw(Box::new(lookup(
        std::slice::from_raw_parts(key, length),
        Some(std::slice::from_raw_parts(value, value_length)),
    )))
    .cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_key_type_view(result: *const c_void, output: *mut View) {
    let result = &*result.cast::<Outcome>();
    let value = result.value.as_deref().unwrap_or(&[]);
    let mut view = View {
        code: 0,
        detail: 0,
        query_code: 0,
        missing: result.value.is_none(),
        source: ptr::null(),
        value: value.as_ptr(),
        value_length: value.len(),
        enum_class: "".as_ptr(),
        enum_class_length: 0,
    };
    match &result.error {
        None => {}
        Some(Error::Resource(ResourceError::Bundle(result))) => {
            view.code = 1;
            view.source = *result;
        }
        Some(Error::Resource(ResourceError::Query { code, detail })) => {
            view.code = 2;
            view.query_code = *code;
            view.detail = *detail;
        }
        Some(Error::Resource(ResourceError::Allocation)) => view.code = 3,
        Some(Error::NullKey(site)) => {
            view.code = 4;
            view.detail = i32::from(*site);
        }
        Some(Error::Enum { class, value }) => {
            view.code = 5;
            view.value = value.as_ptr();
            view.value_length = value.len();
            view.enum_class = class.as_ptr();
            view.enum_class_length = class.len();
        }
        Some(Error::EmptyTypeKey) => view.code = 6,
    }
    *output = view;
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_key_type_take_data_error(result: *mut c_void) -> *mut c_void {
    match &(*result.cast::<Outcome>()).error {
        Some(Error::Resource(ResourceError::Bundle(result))) => {
            bundle::native_icu_bundle_take_data_error(*result)
        }
        _ => ptr::null_mut(),
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_key_type_cleanup_next(
    result: *mut c_void,
    failure: *mut Failure,
) -> bool {
    (*result.cast::<Outcome>()).resources.cleanup(failure)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_key_type_result_drained(result: *const c_void) -> bool {
    (*result.cast::<Outcome>()).resources.drained()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_key_type_result_release(result: *mut c_void) -> bool {
    let result = result.cast::<Outcome>();
    if !(*result).resources.drained() {
        return false;
    }
    (*result).resources.release();
    drop(Box::from_raw(result));
    true
}
