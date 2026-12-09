// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! Original concrete CurrencyData provider, not a reflective loader or local fallback.
#![allow(missing_docs)]
use native_icu_currency_data_abi as spacing;
use native_icu_currency_display_info_abi::{Failure, Span, View};
use native_icu_resource_bundle_client::{Access, Error as ResourceError};
use native_icu_resource_reader_abi as reader;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::{ffi::c_void, ptr, sync::Arc};
fn text(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}
fn equals(s: &[u16], key: &str) -> bool {
    s.iter().copied().eq(key.encode_utf16())
}
struct FormatInfo {
    iso: Vec<u16>,
    pattern: Vec<u16>,
    decimal: Vec<u16>,
    grouping: Vec<u16>,
}
struct Formatting {
    iso: Vec<u16>,
    symbol: Option<Vec<u16>>,
    name: Option<Vec<u16>>,
    format: Option<FormatInfo>,
}
struct Info {
    locale: Vec<u16>,
    fallback: bool,
    bundle: *const c_void,
    formatting: Mutex<Option<Arc<Formatting>>>,
    spacing: Mutex<*const c_void>,
}
// Bundle is retained and immutable; independent volatile fields use short locks.
// Loading, callbacks, and fallible Bundle release never run under these locks.
unsafe impl Send for Info {}
unsafe impl Sync for Info {}
static CACHE: Lazy<Mutex<Option<Arc<Info>>>> = Lazy::new(|| Mutex::new(None));
// Every Info strong-reference transition uses CACHE, allowing explicit final
// resource release without a fallible Drop or a race after Arc::try_unwrap.
unsafe fn retire(info: *const c_void, resources: &mut Access) {
    let info = {
        let _guard = CACHE.lock();
        match Arc::try_unwrap(Arc::from_raw(info.cast::<Info>())) {
            Ok(info) => info,
            Err(shared) => {
                drop(shared);
                return;
            }
        }
    };
    let cached = info.spacing.into_inner();
    if !cached.is_null() {
        spacing::native_icu_currency_spacing_release(cached);
    }
    resources.release_node(info.bundle);
}
enum Error {
    Resource(ResourceError),
    Query(i32, i32),
    Allocation,
    Unexpected(Vec<u16>),
}
impl From<ResourceError> for Error {
    fn from(e: ResourceError) -> Self {
        Self::Resource(e)
    }
}
fn query(q: reader::Query) -> Result<i32, Error> {
    if q.code == 0 {
        Ok(q.value)
    } else {
        Err(Error::Query(q.code, q.detail))
    }
}
unsafe extern "C" fn collect(c: *mut c_void, p: *const u16, n: usize) {
    let out = &mut *c.cast::<Result<Vec<u16>, Error>>();
    if let Ok(out) = out {
        if out.try_reserve(n).is_err() {
            *c.cast::<Result<Vec<u16>, Error>>() = Err(Error::Allocation);
        } else {
            out.extend_from_slice(std::slice::from_raw_parts(p, n));
        }
    }
}
unsafe fn string(value: reader::ResourceValue) -> Result<Vec<u16>, Error> {
    let mut out: Result<Vec<u16>, Error> = Ok(Vec::new());
    query(reader::native_icu_resource_reader_string(
        value.reader,
        value.resource,
        false,
        (&mut out as *mut Result<Vec<u16>, Error>).cast(),
        collect,
    ))?;
    out
}
unsafe fn entry(
    value: reader::ResourceValue,
    i: i32,
) -> Result<Option<(Vec<u16>, reader::ResourceValue)>, Error> {
    let mut key: Result<Vec<u16>, Error> = Ok(Vec::new());
    let mut child = value;
    let found = query(reader::native_icu_resource_reader_value_table_entry(
        value,
        i,
        (&mut key as *mut Result<Vec<u16>, Error>).cast(),
        collect,
        &mut child,
    ))?;
    Ok(if found == 0 {
        None
    } else {
        Some((key?, child))
    })
}
struct Sink {
    no_root: bool,
    spacing: *const c_void,
    formatting: Option<Formatting>,
    error: Option<Error>,
}
impl Sink {
    unsafe fn spacing(&mut self, value: reader::ResourceValue) -> Result<(), Error> {
        query(reader::native_icu_resource_reader_value_table_size(value))?;
        let mut i = 0;
        while let Some((key, child)) = entry(value, i)? {
            i += 1;
            let side = if equals(&key, "beforeCurrency") {
                0
            } else if equals(&key, "afterCurrency") {
                1
            } else {
                continue;
            };
            spacing::native_icu_currency_spacing_mark(self.spacing, side);
            query(reader::native_icu_resource_reader_value_table_size(child))?;
            let mut j = 0;
            while let Some((key, cell)) = entry(child, j)? {
                j += 1;
                let index = if equals(&key, "currencyMatch") {
                    0
                } else if equals(&key, "surroundingMatch") {
                    1
                } else if equals(&key, "insertBetween") {
                    2
                } else {
                    continue;
                };
                // Original argument evaluation decodes even an overridden parent value.
                let value = string(cell)?;
                let row = spacing::native_icu_currency_spacing_row(self.spacing, side);
                let code = spacing::native_icu_currency_spacing_set(
                    row,
                    index,
                    value.as_ptr(),
                    value.len(),
                    true,
                );
                spacing::native_icu_currency_spacing_row_release(row);
                if code != 0 {
                    return Err(Error::Allocation);
                }
            }
        }
        Ok(())
    }
    unsafe fn formatting(
        &mut self,
        key: &[u16],
        mut value: reader::ResourceValue,
    ) -> Result<(), Error> {
        if !matches!((value.resource as u32) >> 28, 8 | 9) {
            let mut message = text("Unexpected data type in Currencies table for ");
            message.extend_from_slice(key);
            return Err(Error::Unexpected(message));
        }
        let array = value;
        let size = query(reader::native_icu_resource_reader_value_array_size(array))?;
        let data = self.formatting.as_mut().unwrap();
        if data.symbol.is_none() {
            query(reader::native_icu_resource_reader_value_array_entry(
                array, 0, &mut value,
            ))?;
            data.symbol = Some(string(value)?);
        }
        if data.name.is_none() {
            query(reader::native_icu_resource_reader_value_array_entry(
                array, 1, &mut value,
            ))?;
            data.name = Some(string(value)?);
        }
        if size > 2 && data.format.is_none() {
            query(reader::native_icu_resource_reader_value_array_entry(
                array, 2, &mut value,
            ))?;
            let array = value;
            query(reader::native_icu_resource_reader_value_array_size(array))?;
            query(reader::native_icu_resource_reader_value_array_entry(
                array, 0, &mut value,
            ))?;
            let pattern = string(value)?;
            query(reader::native_icu_resource_reader_value_array_entry(
                array, 1, &mut value,
            ))?;
            let decimal = string(value)?;
            query(reader::native_icu_resource_reader_value_array_entry(
                array, 2, &mut value,
            ))?;
            let grouping = string(value)?;
            data.format = Some(FormatInfo {
                iso: key.to_vec(),
                pattern,
                decimal,
                grouping,
            });
        }
        Ok(())
    }
}
unsafe extern "C" fn put(
    c: *mut c_void,
    key: *const u16,
    length: usize,
    value: reader::ResourceValue,
    is_root: bool,
) -> bool {
    let sink = &mut *c.cast::<Sink>();
    if sink.no_root && is_root {
        return true;
    }
    let result = if !sink.spacing.is_null() {
        sink.spacing(value)
    } else {
        sink.formatting(std::slice::from_raw_parts(key, length), value)
    };
    match result {
        Ok(()) => true,
        Err(e) => {
            sink.error = Some(e);
            false
        }
    }
}
struct Outcome {
    info: *const c_void,
    spacing: *const c_void,
    formatting: Option<Arc<Formatting>>,
    fallback: bool,
    error: Option<Error>,
    resources: Access,
}
impl Outcome {
    fn new() -> Self {
        Self {
            info: ptr::null(),
            spacing: ptr::null(),
            formatting: None,
            fallback: false,
            error: None,
            resources: Access::default(),
        }
    }
    unsafe fn get(&mut self, locale: &[u16], fallback: bool) -> Result<(), Error> {
        {
            let cache = CACHE.lock();
            if let Some(info) = cache
                .as_ref()
                .filter(|i| i.locale == locale && i.fallback == fallback)
            {
                self.info = Arc::into_raw(info.clone()).cast();
                return Ok(());
            }
        }
        let root = match self.resources.open_in(
            &text("android/icu/impl/data/icudt72b/curr"),
            locale,
            if fallback { 0 } else { 2 },
        ) {
            Err(e) if !fallback && e.is_missing() => return Ok(()),
            other => other?,
        };
        let info = Arc::new(Info {
            locale: locale.to_vec(),
            fallback,
            bundle: self.resources.take_node(root),
            formatting: Mutex::new(None),
            spacing: Mutex::new(ptr::null()),
        });
        let old = {
            let mut cache = CACHE.lock();
            self.info = Arc::into_raw(info.clone()).cast();
            cache.replace(info).map(|old| Arc::into_raw(old).cast())
        };
        // Volatile assignment replaces the cache, not a putIfAbsent winner.
        if let Some(old) = old {
            retire(old, &mut self.resources);
        }
        Ok(())
    }
    unsafe fn enumerate(
        &mut self,
        info: &Info,
        path: &[u16],
        sink: &mut Sink,
    ) -> Result<(), Error> {
        let result = self
            .resources
            .all_items(info.bundle, path, (sink as *mut Sink).cast(), put);
        if let Some(e) = sink.error.take() {
            return Err(e);
        }
        result.map_err(Error::from)
    }
    unsafe fn spacing(&mut self, info: &Info) -> Result<(), Error> {
        let cached = {
            let value = info.spacing.lock();
            if !value.is_null() {
                spacing::native_icu_currency_spacing_retain(*value);
            }
            *value
        };
        if cached.is_null() {
            self.spacing = spacing::native_icu_currency_spacing_create();
            let mut sink = Sink {
                no_root: !info.fallback,
                spacing: self.spacing,
                formatting: None,
                error: None,
            };
            if let Err(e) = self.enumerate(info, &text("currencySpacing"), &mut sink) {
                spacing::native_icu_currency_spacing_release(std::mem::replace(
                    &mut self.spacing,
                    ptr::null(),
                ));
                return Err(e);
            }
            let old = {
                let mut cache = info.spacing.lock();
                spacing::native_icu_currency_spacing_retain(self.spacing);
                std::mem::replace(&mut *cache, self.spacing)
            };
            if !old.is_null() {
                spacing::native_icu_currency_spacing_release(old);
            }
        } else {
            self.spacing = cached;
        }
        if info.fallback
            && (!spacing::native_icu_currency_spacing_present(self.spacing, 0)
                || !spacing::native_icu_currency_spacing_present(self.spacing, 1))
        {
            spacing::native_icu_currency_spacing_release(self.spacing);
            self.spacing = spacing::native_icu_currency_spacing_default();
        }
        Ok(())
    }
    unsafe fn formatting(&mut self, info: &Info, iso: &[u16]) -> Result<(), Error> {
        self.fallback = info.fallback;
        self.formatting = info
            .formatting
            .lock()
            .as_ref()
            .filter(|f| f.iso == iso)
            .cloned();
        if self.formatting.is_some() {
            return Ok(());
        }
        let mut sink = Sink {
            no_root: !info.fallback,
            spacing: ptr::null(),
            error: None,
            formatting: Some(Formatting {
                iso: iso.to_vec(),
                name: None,
                symbol: None,
                format: None,
            }),
        };
        let mut path = text("Currencies/");
        path.extend_from_slice(iso);
        match self.enumerate(info, &path, &mut sink) {
            Err(Error::Resource(e)) if e.is_missing() => (),
            other => other?,
        }
        let data = Arc::new(sink.formatting.take().unwrap());
        *info.formatting.lock() = Some(data.clone());
        self.formatting = Some(data);
        Ok(())
    }
    unsafe fn finish(mut self, result: Result<(), Error>) -> *mut c_void {
        self.error = result.err();
        self.resources.finish();
        Box::into_raw(Box::new(self)).cast()
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_display_get(
    locale: *const u16,
    length: usize,
    fallback: bool,
) -> *mut c_void {
    let mut out = Outcome::new();
    let result = out.get(
        if locale.is_null() {
            &[]
        } else {
            std::slice::from_raw_parts(locale, length)
        },
        fallback,
    );
    out.finish(result)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_display_spacing(info: *const c_void) -> *mut c_void {
    let mut out = Outcome::new();
    let result = out.spacing(&*info.cast::<Info>());
    out.finish(result)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_display_formatting(
    info: *const c_void,
    iso: *const u16,
    length: usize,
) -> *mut c_void {
    let mut out = Outcome::new();
    let result = out.formatting(
        &*info.cast::<Info>(),
        std::slice::from_raw_parts(iso, length),
    );
    out.finish(result)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_display_view(result: *const c_void, view: *mut View) {
    let out = &*result.cast::<Outcome>();
    let span = |s: &[u16]| Span {
        data: s.as_ptr(),
        length: s.len(),
    };
    let mut v = View {
        code: 0,
        query_code: 0,
        detail: 0,
        source: ptr::null(),
        message: span(&[]),
        info: out.info,
        spacing: out.spacing,
        symbol_is_null: true,
        symbol: span(&[]),
        has_format: false,
        format_iso: span(&[]),
        pattern: span(&[]),
        decimal: span(&[]),
        grouping: span(&[]),
    };
    match &out.error {
        Some(Error::Resource(ResourceError::Bundle(p))) => {
            v.code = 1;
            v.source = *p;
        }
        Some(Error::Resource(ResourceError::Query { code, detail }))
        | Some(Error::Query(code, detail)) => {
            v.code = 2;
            v.query_code = *code;
            v.detail = *detail;
        }
        Some(Error::Resource(ResourceError::Allocation)) | Some(Error::Allocation) => v.code = 3,
        Some(Error::Unexpected(message)) => {
            v.code = 4;
            v.message = span(message);
        }
        None => (),
    }
    if let Some(data) = &out.formatting {
        let symbol = data.symbol.as_deref().or_else(|| {
            if out.fallback {
                Some(data.iso.as_slice())
            } else {
                None
            }
        });
        if let Some(symbol) = symbol {
            v.symbol_is_null = false;
            v.symbol = span(symbol);
        }
        if let Some(f) = &data.format {
            v.has_format = true;
            v.format_iso = span(&f.iso);
            v.pattern = span(&f.pattern);
            v.decimal = span(&f.decimal);
            v.grouping = span(&f.grouping);
        }
    }
    *view = v;
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_display_take_info(
    result: *mut c_void,
) -> *const c_void {
    std::mem::replace(&mut (*result.cast::<Outcome>()).info, ptr::null())
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_display_take_spacing(
    result: *mut c_void,
) -> *const c_void {
    std::mem::replace(&mut (*result.cast::<Outcome>()).spacing, ptr::null())
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_display_retain(info: *const c_void) {
    let _guard = CACHE.lock();
    Arc::increment_strong_count(info.cast::<Info>());
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_display_release(info: *const c_void) -> *mut c_void {
    let mut out = Outcome::new();
    retire(info, &mut out.resources);
    out.finish(Ok(()))
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_display_take_error(
    result: *mut c_void,
) -> *mut c_void {
    match &(*result.cast::<Outcome>()).error {
        Some(Error::Resource(e)) => e.take_data_error(),
        _ => ptr::null_mut(),
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_display_cleanup_next(
    result: *mut c_void,
    failure: *mut Failure,
) -> bool {
    (*result.cast::<Outcome>()).resources.cleanup(failure)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_display_drained(result: *const c_void) -> bool {
    let out = &*result.cast::<Outcome>();
    out.info.is_null() && out.spacing.is_null() && out.resources.drained()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_display_result_release(result: *mut c_void) -> bool {
    if !native_icu_currency_display_drained(result) {
        return false;
    }
    let mut out = Box::from_raw(result.cast::<Outcome>());
    out.resources.release();
    true
}
