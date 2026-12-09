// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! ICULocaleService's original fallback monitor, LocaleKey, and ICUService consumer.
#![allow(missing_docs)]
use native_icu_locale_service_abi::{Factory, Failure, Key, KeyView, Span, View};
use native_icu_service_abi as service;
use native_icu_ulocale_abi as locale;
use parking_lot::{Mutex, ReentrantMutex};
use std::{ffi::c_void, mem::MaybeUninit, ptr, sync::Arc};
fn span(s: &[u16]) -> Span {
    Span {
        data: s.as_ptr(),
        length: s.len(),
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_locale_service_resource_handles_key(
    key: *const Key,
    set: *const c_void,
) -> bool {
    if key.is_null() {
        return false;
    }
    let key = &*(*key).context.cast::<LocaleKey>();
    key.current.as_ref().map_or(false, |id| {
        native_icu_resource_bundle_abi::native_icu_bundle_locale_set_contains(
            set,
            id.as_ptr(),
            id.len(),
        )
    })
}
unsafe fn slice<'a>(s: locale::Span) -> &'a [u16] {
    // The caller pins the original result for the entire synchronous operation.
    std::slice::from_raw_parts(s.data, s.length)
}
struct LocaleKey {
    kind: i32,
    primary: Vec<u16>,
    varstart: Option<usize>,
    fallback: Option<Vec<u16>>,
    current: Option<Vec<u16>>,
    descriptor: Vec<u16>,
}
impl LocaleKey {
    fn new(primary: &[u16], fallback: &[u16], kind: i32) -> Self {
        let root = primary.len() >= 4
            && primary[..4]
                .iter()
                .zip([114u16, 111, 111, 116])
                .all(|(a, b)| *a == b || *a == b - 32);
        let (primary, varstart, fallback) = if primary.len() == 4 && root {
            (Vec::new(), Some(0), None)
        } else {
            let idx = primary.iter().position(|c| *c == 64);
            if root && idx == Some(4) {
                (primary[4..].to_vec(), Some(0), None)
            } else {
                (
                    primary.to_vec(),
                    idx,
                    Some(if primary == fallback {
                        Vec::new()
                    } else {
                        fallback.to_vec()
                    }),
                )
            }
        };
        let current = Some(primary[..varstart.unwrap_or(primary.len())].to_vec());
        Self {
            kind,
            primary,
            varstart,
            fallback,
            current,
            descriptor: Vec::new(),
        }
    }
    fn current_locale_name(&self) -> Vec<u16> {
        let mut value = self
            .current
            .as_ref()
            .expect("factory needs a live LocaleKey")
            .clone();
        if let Some(start) = self.varstart {
            value.extend_from_slice(&self.primary[start..]);
        }
        value
    }
    fn advance(&mut self) -> bool {
        let current = self
            .current
            .as_mut()
            .expect("fallback after null LocaleKey");
        if let Some(mut end) = current.iter().rposition(|c| *c == 95) {
            while end > 0 && current[end - 1] == 95 {
                end -= 1;
            }
            current.truncate(end);
            return true;
        }
        if let Some(fallback) = self.fallback.take() {
            self.fallback = if fallback.is_empty() {
                None
            } else {
                Some(Vec::new())
            };
            self.current = Some(fallback);
            true
        } else {
            self.current = None;
            false
        }
    }
    fn callbacks(&mut self) -> Key {
        Key {
            context: (self as *mut Self).cast(),
            descriptor: key_descriptor,
            fallback: key_fallback,
        }
    }
}
unsafe extern "C" fn key_descriptor(context: *mut c_void, output: *mut Span) -> bool {
    let key = &mut *context.cast::<LocaleKey>();
    if key.current.is_none() {
        return false;
    }
    key.descriptor.clear();
    if key.kind != -1 {
        key.descriptor.extend(key.kind.to_string().encode_utf16());
    }
    key.descriptor.push(47);
    key.descriptor.extend(key.current_locale_name());
    *output = span(&key.descriptor);
    true
}
unsafe extern "C" fn key_fallback(context: *mut c_void) -> bool {
    (*context.cast::<LocaleKey>()).advance()
}
struct Fallback {
    // An owned original ULocale reference prevents address reuse from hiding changes.
    object: *const c_void,
    name: Arc<Vec<u16>>,
}
unsafe impl Send for Fallback {}
impl Drop for Fallback {
    fn drop(&mut self) {
        unsafe {
            if !self.object.is_null() {
                locale::native_icu_ulocale_object_release(self.object);
            }
        }
    }
}
struct LocaleService {
    base: *mut c_void,
    monitor: ReentrantMutex<()>,
    // Short memory-safety field lock; never held across owner calls or callbacks.
    fallback: Mutex<Fallback>,
}
unsafe extern "C" fn receive_name(context: *mut c_void, name: *const u16, length: usize) {
    (*context.cast::<Vec<u16>>()).extend_from_slice(std::slice::from_raw_parts(name, length));
}
impl LocaleService {
    unsafe fn validate(&self, result: *const c_void, name: &[u16]) -> Arc<Vec<u16>> {
        let object = locale::native_icu_ulocale_result_object(result);
        assert!(!object.is_null());
        if self.fallback.lock().object != object {
            let _monitor = self.monitor.lock();
            if self.fallback.lock().object != object {
                let mut base = Vec::<u16>::new();
                locale::native_icu_ulocale_base_name(
                    name.as_ptr(),
                    name.len(),
                    (&mut base as *mut Vec<u16>).cast(),
                    receive_name,
                );
                self.fallback.lock().name = Arc::new(base);
                service::native_icu_service_clear_cache(self.base);
                let old = std::mem::replace(&mut self.fallback.lock().object, object);
                if !old.is_null() {
                    locale::native_icu_ulocale_object_release(old);
                }
                return self.fallback.lock().name.clone();
            }
        }
        locale::native_icu_ulocale_object_release(object);
        self.fallback.lock().name.clone()
    }
}
struct ResultOwner {
    code: i32,
    default: *mut c_void,
    service: *mut c_void,
    actual: *mut c_void,
}
unsafe fn locale_view(result: *const c_void) -> locale::View {
    let mut view = MaybeUninit::uninit();
    locale::native_icu_ulocale_view(result, view.as_mut_ptr());
    view.assume_init()
}
unsafe fn service_view(result: *const c_void) -> service::View {
    let mut view = MaybeUninit::uninit();
    service::native_icu_service_view(result, view.as_mut_ptr());
    view.assume_init()
}
impl ResultOwner {
    unsafe fn get(&mut self, owner: &LocaleService, name: Option<&[u16]>, kind: i32) {
        // Java createKey evaluates validateFallbackLocale even for a null request.
        self.default = locale::native_icu_ulocale_default();
        let default = locale_view(self.default);
        if default.code != 0 {
            self.code = 1;
            return;
        }
        let fallback = owner.validate(self.default, slice(default.name));
        let mut key = name.map(|name| LocaleKey::new(name, &fallback, kind));
        let callbacks = key.as_mut().map(LocaleKey::callbacks);
        self.service = service::native_icu_service_get_key(
            owner.base,
            callbacks.as_ref().map_or(ptr::null(), |k| k),
        );
        let result = service_view(self.service);
        if result.failed {
            self.code = 2;
            return;
        }
        if !result.value.is_null() {
            let descriptor = std::slice::from_raw_parts(
                result.actual_descriptor.data,
                result.actual_descriptor.length,
            );
            let start = descriptor
                .iter()
                .position(|c| *c == 47)
                .map_or(0, |p| p + 1);
            let actual = &descriptor[start..];
            self.actual = locale::native_icu_ulocale_create(actual.as_ptr(), actual.len());
            if locale_view(self.actual).code != 0 {
                self.code = 3;
            }
        }
    }
    unsafe fn drained(&self) -> bool {
        [self.default, self.actual]
            .iter()
            .all(|p| p.is_null() || locale::native_icu_ulocale_result_drained(*p))
            && (self.service.is_null() || service::native_icu_service_result_drained(self.service))
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_locale_service_create(factory: Factory) -> *mut c_void {
    Box::into_raw(Box::new(LocaleService {
        base: service::native_icu_service_create(factory),
        monitor: ReentrantMutex::new(()),
        fallback: Mutex::new(Fallback {
            object: ptr::null(),
            name: Arc::new(Vec::new()),
        }),
    }))
    .cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_locale_service_release(service: *mut c_void) {
    let owner = Box::from_raw(service.cast::<LocaleService>());
    service::native_icu_service_release(owner.base);
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_locale_service_get(
    service: *const c_void,
    name: *const u16,
    length: usize,
    kind: i32,
) -> *mut c_void {
    let mut result = ResultOwner {
        code: 0,
        default: ptr::null_mut(),
        service: ptr::null_mut(),
        actual: ptr::null_mut(),
    };
    result.get(
        &*service.cast::<LocaleService>(),
        if name.is_null() {
            None
        } else {
            Some(std::slice::from_raw_parts(name, length))
        },
        kind,
    );
    Box::into_raw(Box::new(result)).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_locale_service_key_view(key: *const Key, output: *mut KeyView) {
    let key = &*(*key).context.cast::<LocaleKey>();
    *output = KeyView {
        kind: key.kind,
        canonical_id: span(&key.primary),
        current_is_null: key.current.is_none(),
        current_id: span(key.current.as_deref().unwrap_or(&[])),
    };
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_locale_service_key_current_locale(
    key: *const Key,
) -> *mut c_void {
    let name = (*(*key).context.cast::<LocaleKey>()).current_locale_name();
    locale::native_icu_ulocale_create(name.as_ptr(), name.len())
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_locale_service_view(result: *const c_void, output: *mut View) {
    let result = &*result.cast::<ResultOwner>();
    let mut out = View {
        code: result.code,
        source: ptr::null(),
        value: ptr::null(),
        actual_locale: span(&[]),
    };
    match result.code {
        1 => out.source = result.default,
        2 => out.source = result.service,
        3 => out.source = result.actual,
        _ if !result.service.is_null() => {
            out.value = service_view(result.service).value;
            if !result.actual.is_null() {
                out.actual_locale = span(slice(locale_view(result.actual).name));
            }
        }
        _ => (),
    }
    *output = out;
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_locale_service_take_factory_result(
    result: *mut c_void,
) -> *mut c_void {
    let result = &*result.cast::<ResultOwner>();
    if result.service.is_null() {
        ptr::null_mut()
    } else {
        service::native_icu_service_take_factory_result(result.service)
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_locale_service_take_data_error(
    result: *mut c_void,
) -> *mut c_void {
    let result = &*result.cast::<ResultOwner>();
    let source = match result.code {
        1 => result.default,
        3 => result.actual,
        _ => return ptr::null_mut(),
    };
    locale::native_icu_ulocale_take_data_error(source)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_locale_service_cleanup_next(
    result: *mut c_void,
    failure: *mut Failure,
) -> bool {
    let result = &*result.cast::<ResultOwner>();
    [result.default, result.actual]
        .iter()
        .any(|p| !p.is_null() && locale::native_icu_ulocale_cleanup_next(*p, failure))
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_locale_service_result_drained(result: *const c_void) -> bool {
    (*result.cast::<ResultOwner>()).drained()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_locale_service_result_release(result: *mut c_void) -> bool {
    if !native_icu_locale_service_result_drained(result) {
        return false;
    }
    let result = Box::from_raw(result.cast::<ResultOwner>());
    for p in [result.default, result.actual] {
        if !p.is_null() {
            assert!(locale::native_icu_ulocale_result_release(p));
        }
    }
    if !result.service.is_null() {
        assert!(service::native_icu_service_result_release(result.service));
    }
    true
}
