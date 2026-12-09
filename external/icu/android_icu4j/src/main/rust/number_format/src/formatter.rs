// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original NFService NUMBER/CURRENCY/PERCENT owner; shared ICU4C implements the engine.#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;

/// Algorithm-only DecimalFormat handle for java.text's integer constructor. This has no
/// ICU NumberFormat service/prototype cache; SimpleDateFormat owns its original prototype.
#[cfg(native_icu_date_core)]
pub struct JavaIntegerFormat(Mutex<JavaDecimalEngine>);
#[cfg(native_icu_date_core)]
struct JavaDecimalEngine(*mut c_void);
// Exclusive engine operations are protected by the instance mutex, including clone.
#[cfg(native_icu_date_core)]
unsafe impl Send for JavaDecimalEngine {}
#[cfg(native_icu_date_core)]
extern "C" {
    fn unum_open_72(style: i32, pattern: *const u16, length: i32, locale: *const c_char,
        parse_error: *mut c_void, status: *mut i32) -> *mut c_void;
    fn unum_setSymbol_72(format: *mut c_void, kind: i32, value: *const u16, length: i32,
        status: *mut i32);
    fn unum_setAttribute_72(format: *mut c_void, attribute: i32, value: i32);
    fn unum_getAttribute_72(format: *const c_void, attribute: i32) -> i32;
    fn unum_applyPattern_72(format: *mut c_void, localized: bool, pattern: *const u16,
        length: i32, parse_error: *mut c_void, status: *mut i32);
    fn unum_clone_72(format: *const c_void, status: *mut i32) -> *mut c_void;
    fn unum_close_72(format: *mut c_void);
    fn unum_formatDouble_72(format: *const c_void, number: f64, result: *mut u16,
        capacity: i32, position: *mut c_void, status: *mut i32) -> i32;
}
#[cfg(native_icu_date_core)]
impl Drop for JavaDecimalEngine {
    fn drop(&mut self) { if !self.0.is_null() { unsafe { unum_close_72(self.0); } } }
}
#[cfg(native_icu_date_core)]
impl JavaIntegerFormat {
    /// Algorithm-only borrow of this actual cloned Java integer formatter.
    /// The callback must not reenter this object; DateFormat copies its settings
    /// synchronously into its private ICU4C engine and retains no pointer.
    pub fn with_icu_format<R>(&self, action: impl FnOnce(*const c_void) -> R) -> R {
        action(self.0.lock().0)
    }

    /// Constructs DecimalFormat with the actual java.text DecimalFormatSymbols projection,
    /// then applies NumberFormat.INTEGERSTYLE's three setters in original order.
    pub fn from_java_data(name: &[u16], pattern: &[u16], characters: [u16; 4],
        strings: &[Vec<u16>; 11]) -> Result<Self, native_icu_ulocale_owner::DateLocaleError> {
        let engine = JavaDecimalEngine::from_java_data(name, pattern, characters, strings)?;
        unsafe {
            unum_setAttribute_72(engine.0, 6, 0); // maximum fraction digits
            unum_setAttribute_72(engine.0, 2, 0); // decimal separator always shown
            unum_setAttribute_72(engine.0, 0, 1); // parse integer only
        }
        Ok(Self(Mutex::new(engine)))
    }
    /// SimpleDateFormat applies this setter before publishing its integer prototype.
    pub fn set_grouping_used(&self, value: bool) {
        unsafe { unum_setAttribute_72(self.0.lock().0, 1, i32::from(value)); }
    }
    /// java.text.DecimalFormat's current grouping settings, from this SAME
    /// integer engine. The loan/lock ends before the Formatter resumes output;
    /// no ICU pointer, language ABI or second set of settings escapes.
    pub fn grouping(&self) -> (bool, i32) {
        let engine = self.0.lock();
        unsafe { (unum_getAttribute_72(engine.0, 1) != 0, unum_getAttribute_72(engine.0, 10)) }
    }
    /// Creates the original independent formatter clone; no new locale or factory lookup.
    pub fn try_clone(&self) -> Result<Self, native_icu_ulocale_owner::DateLocaleError> {
        let mut status = 0;
        let engine = JavaDecimalEngine(unsafe { unum_clone_72(self.0.lock().0, &mut status) });
        if status > 0 { return Err(native_icu_ulocale_owner::DateLocaleError::icu(status, &[])); }
        if engine.0.is_null() { return Err(native_icu_ulocale_owner::DateLocaleError::icu(-1, &[])); }
        Ok(Self(Mutex::new(engine)))
    }
}

#[cfg(native_icu_date_core)]
impl JavaDecimalEngine {
    fn from_java_data(name: &[u16], pattern: &[u16], characters: [u16; 4], strings: &[Vec<u16>; 11])
        -> Result<Self, native_icu_ulocale_owner::DateLocaleError> {
        use native_icu_ulocale_owner::DateLocaleError;
        let name8 = CString::new(String::from_utf16_lossy(name))
            .map_err(|_| DateLocaleError::icu(-1, name))?;
        let mut status = 0;
        let engine = Self(unsafe { unum_open_72(0, pattern.as_ptr(),
            0, name8.as_ptr(), ptr::null_mut(), &mut status) });
        if status > 0 { return Err(DateLocaleError::icu(status, name)); }
        if engine.0.is_null() { return Err(DateLocaleError::icu(-1, name)); }
        fn first(value: &[u16], fallback: u16) -> u16 {
            // Android maybeStripMarkers accepts exactly one non-marker character.
            let mut glyphs = value.iter().copied()
                .filter(|unit| !matches!(*unit, 0x200e | 0x200f | 0x061c));
            match (glyphs.next(), glyphs.next()) { (Some(value), None) => value, _ => fallback }
        }
        let percent = first(&strings[0], 37); let minus = first(&strings[4], 45);
        let permille = first(&strings[1], 0x2030);
        let monetary = strings[2].first().copied().unwrap_or(characters[1]);
        let monetary_group = strings[3].first().copied().unwrap_or(characters[2]);
        for (kind, value) in [(0, characters[1]), (1, characters[2]),
            (2, characters[3]), (3, percent), (4, characters[0]), (5, 35),
            (6, minus), (7, 43), (10, monetary), (12, permille), (17, monetary_group)] {
            unsafe { unum_setSymbol_72(engine.0, kind, &value, 1, &mut status); }
            if status > 0 { return Err(DateLocaleError::icu(status, name)); }
        }
        for (kind, value) in [(11, &strings[5]), (14, &strings[6]), (15, &strings[7])] {
            unsafe { unum_setSymbol_72(engine.0, kind, value.as_ptr(), value.len() as i32, &mut status); }
            if status > 0 { return Err(DateLocaleError::icu(status, name)); }
        }
        // java.text supplies the complete symbols before DecimalFormat applies its pattern.
        unsafe { unum_applyPattern_72(engine.0, false, pattern.as_ptr(), pattern.len() as i32,
            ptr::null_mut(), &mut status); }
        if status > 0 { return Err(DateLocaleError::icu(status, name)); }
        Ok(engine)
    }
}

/// java.text NumberFormat.PERCENTSTYLE with the Locale's DecimalFormatData
/// pattern and the same DecimalFormatSymbols construction used by INTEGERSTYLE.
#[cfg(native_icu_date_core)]
pub fn format_java_percent(name: &[u16], pattern: &[u16], characters: [u16; 4],
    symbols: &[Vec<u16>; 11], value: f64) -> Result<Vec<u16>, native_icu_ulocale_owner::DateLocaleError> {
    use native_icu_ulocale_owner::DateLocaleError;
    const BUFFER_OVERFLOW: i32 = 15;
    const MEMORY_ALLOCATION: i32 = 7;
    let engine = JavaDecimalEngine::from_java_data(name, pattern, characters, symbols)?;
    let mut status = 0;
    let mut local = [0; 32];
    let size = unsafe { unum_formatDouble_72(engine.0, value, local.as_mut_ptr(), local.len() as i32,
        ptr::null_mut(), &mut status) };
    if status > 0 && status != BUFFER_OVERFLOW {
        return Err(DateLocaleError::icu(status, name));
    }
    let length = usize::try_from(size).map_err(|_| DateLocaleError::icu(-1, name))?;
    let mut result = Vec::new();
    result.try_reserve_exact(length).map_err(|_| DateLocaleError::icu(MEMORY_ALLOCATION, name))?;
    if length <= local.len() && status <= 0 {
        result.extend_from_slice(&local[..length]);
    } else {
        result.resize(length, 0);
        status = 0;
        let actual = unsafe { unum_formatDouble_72(engine.0, value, result.as_mut_ptr(), size,
            ptr::null_mut(), &mut status) };
        if status > 0 || actual != size {
            return Err(DateLocaleError::icu(if status > 0 { status } else { -1 }, name));
        }
    }
    Ok(result)
}
#[cfg(not(native_icu_date_core))]
use native_icu_locale_service_abi as service;
#[cfg(not(native_icu_date_core))]
use native_icu_currency_abi as currency;
use native_icu_number_format_abi::{Failure, InstanceView, IntegerParse, Span};
#[cfg(not(native_icu_date_core))]
use native_icu_numbering_system_abi as numbering;
#[cfg(not(native_icu_date_core))]
use native_icu_resource_bundle_abi as bundle;
#[cfg(not(native_icu_date_core))]
use native_icu_service_abi::{Factory, FactoryReply, Key};
use native_icu_ulocale_abi as locale;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::{
    ffi::{c_char, c_void, CString},
    mem::MaybeUninit,
    ptr,
};

#[repr(C)]
struct EngineParse {
    status: i32,
    index: i32,
    error_index: i32,
    found: bool,
    decimal: bool,
    kind: i32,
    integer: i64,
    floating: f64,
}
extern "C" {
    fn native_icu_nf_engine_create(
        locale: *const c_char,
        numbers: *const c_char,
        choice: i32,
        status: *mut i32,
    ) -> *mut c_void;
    fn native_icu_nf_engine_clone(value: *const c_void, status: *mut i32) -> *mut c_void;
    fn native_icu_nf_engine_release(value: *mut c_void);
    fn native_icu_nf_engine_integer(value: *mut c_void, only: bool) -> i32;
    fn native_icu_nf_engine_missing_currency_symbol(value: *mut c_void) -> bool;
    fn native_icu_nf_engine_factory_currency(value: *mut c_void, iso: *const u16,
        normalize_missing_symbol: bool) -> i32;
    fn native_icu_nf_engine_pattern(value: *const c_void, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, i32) -> bool) -> i32;
    fn native_icu_nf_engine_parse(
        value: *mut c_void,
        text: *const u16,
        length: i32,
        start: i32,
        out: *mut EngineParse,
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const c_char, i32),
    );
}
struct Engine(*mut c_void);
unsafe impl Send for Engine {}
impl Drop for Engine {
    fn drop(&mut self) {
        unsafe { native_icu_nf_engine_release(self.0) }
    }
}
struct Formatter {
    engine: Mutex<Engine>,
    actual: Vec<u16>,
    // Original post-clone setCurrency value. None = no factory override; Some(null) is
    // a real null Currency, independent of ICU4C's effective currency for pattern/parse.
    #[cfg(not(native_icu_date_core))]
    _currency_override: Option<Currency>,
}
#[cfg(not(native_icu_date_core))]
struct Currency(*const c_void);
#[cfg(not(native_icu_date_core))]
impl Drop for Currency {
    fn drop(&mut self) {
        if !self.0.is_null() { unsafe { currency::native_icu_currency_release(self.0) }; }
    }
}

/// Original DecimalFormat cast/toPattern, keeping the same instance and engine lock.
/// # Safety
/// format is live; receiver only copies borrowed UTF-16 to private caller storage and must
/// not reenter this instance. The lock and borrow end before this function returns.
#[no_mangle]
pub unsafe extern "C" fn native_icu_number_format_decimal_pattern(
    format: *const c_void, context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, i32) -> bool,
) -> i32 {
    let formatter = &*format.cast::<Formatter>();
    native_icu_nf_engine_pattern(formatter.engine.lock().0, context, receive)
}
#[cfg(not(native_icu_date_core))]
mod full {
#[allow(unused_imports)]
use native_utf16::EncodeUtf16 as _;
use super::*;
struct SharedService(*mut c_void);
unsafe impl Send for SharedService {}
unsafe impl Sync for SharedService {}
static SERVICE: Lazy<SharedService> = Lazy::new(|| unsafe {
    SharedService(service::native_icu_locale_service_create(Factory {
        context: ptr::null(),
        create: factory,
        release_value: release_prototype,
    }))
});
unsafe extern "C" fn release_prototype(value: *const c_void) {
    drop(Box::from_raw(value.cast_mut().cast::<Formatter>()));
}
#[derive(Clone, Copy)]
struct Error {
    code: i32,
    detail: i32,
    source: *const c_void,
}
struct Created {
    names: *mut c_void,
    locale: *mut c_void,
    numbering: *mut c_void,
    error: Option<Error>,
}
impl Created {
    unsafe fn drained(&self) -> bool {
        bundle::native_icu_bundle_locale_names_drained(self.names)
            && (self.locale.is_null() || locale::native_icu_ulocale_result_drained(self.locale))
            && (self.numbering.is_null()
                || numbering::native_icu_numbering_result_drained(self.numbering))
    }
}

unsafe extern "C" fn factory(_: *const c_void, key: *const Key, _: *const c_void) -> FactoryReply {
    let base: Vec<u16> = "android/icu/impl/data/icudt72b".to_utf16_vec();
    let mut r = Box::new(Created {
        names: bundle::native_icu_bundle_full_locale_names(base.as_ptr(), base.len()),
        locale: ptr::null_mut(),
        numbering: ptr::null_mut(),
        error: None,
    });
    let mut nv = MaybeUninit::uninit();
    bundle::native_icu_bundle_locale_names_view(r.names, nv.as_mut_ptr());
    let nv = nv.assume_init();
    let value = if nv.code != 0 {
        r.error = Some(Error {
            code: 3,
            detail: nv.code,
            source: r.names,
        });
        ptr::null()
    } else if !service::native_icu_locale_service_resource_handles_key(key, nv.set) {
        ptr::null()
    } else {
        r.locale = service::native_icu_locale_service_key_current_locale(key);
        let mut lv = MaybeUninit::uninit();
        locale::native_icu_ulocale_view(r.locale, lv.as_mut_ptr());
        let lv = lv.assume_init();
        if lv.code != 0 {
            r.error = Some(Error {
                code: 1,
                detail: lv.code,
                source: r.locale,
            });
            ptr::null()
        } else {
            let name = std::slice::from_raw_parts(lv.name.data, lv.name.length);
            match CString::new(String::from_utf16_lossy(name)) {
                Err(_) => {
                    r.error = Some(Error {
                        code: 6,
                        detail: 0,
                        source: ptr::null(),
                    });
                    ptr::null()
                }
                Ok(name8) => {
                    // ICU4C rejects an unknown @numbers name; ICU4J resolves the
                    // locale default. Reuse that existing original owner until
                    // its own ICU4C replacement has been behaviorally verified.
                    r.numbering = numbering::native_icu_numbering_get(name.as_ptr(), name.len());
                    let mut ns = MaybeUninit::uninit();
                    numbering::native_icu_numbering_view(r.numbering, ns.as_mut_ptr());
                    let ns = ns.assume_init();
                    if ns.code != 0 {
                        r.error = Some(Error {
                            code: 7,
                            detail: ns.code,
                            source: r.numbering,
                        });
                        return FactoryReply {
                            value: ptr::null(),
                            result: Box::into_raw(r).cast(),
                            failed: true,
                        };
                    }
                    let resolved = CString::new(String::from_utf16_lossy(
                        std::slice::from_raw_parts(ns.name.data, ns.name.length),
                    ))
                    .expect("resource numbering-system name is invariant ASCII");
                    let mut status = 0;
                    let mut key_view = MaybeUninit::uninit();
                    service::native_icu_locale_service_key_view(key, key_view.as_mut_ptr());
                    let choice = key_view.assume_init().kind;
                    let engine = native_icu_nf_engine_create(
                        name8.as_ptr(), resolved.as_ptr(), choice, &mut status);
                    if engine.is_null() {
                        r.error = Some(Error {
                            code: 4,
                            detail: status,
                            source: ptr::null(),
                        });
                        ptr::null()
                    } else {
                        Box::into_raw(Box::new(Formatter {
                            engine: Mutex::new(Engine(engine)),
                            actual: name.to_vec(),
                            _currency_override: None,
                        }))
                        .cast()
                    }
                }
            }
        }
    };
    let failed = r.error.is_some();
    FactoryReply {
        value,
        result: Box::into_raw(r).cast(),
        failed,
    }
}
struct ResultValue {
    object: *mut c_void,
    locale: *mut c_void,
    service: *mut c_void,
    currency: *mut c_void,
    created: Vec<Box<Created>>,
    error: Option<Error>,
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_number_format_get(
    name: *const u16,
    length: usize,
) -> *mut c_void {
    get_instance(name, length, 0)
}

/// Original PERCENTSTYLE factory: same service, separate kind in its original cache key.
/// # Safety
/// Non-null name is a readable canonical ULocale UTF-16 span; null selects FORMAT default.
#[no_mangle]
pub unsafe extern "C" fn native_icu_number_format_get_percent(
    name: *const u16, length: usize,
) -> *mut c_void {
    get_instance(name, length, 2)
}

/// Original CURRENCYSTYLE, including requested-locale Currency adjustment after clone.
/// # Safety
/// Non-null name is a readable canonical ULocale span; null selects FORMAT default.
#[no_mangle]
pub unsafe extern "C" fn native_icu_number_format_get_currency(
    name: *const u16, length: usize,
) -> *mut c_void {
    get_instance(name, length, 1)
}

unsafe fn get_instance(name: *const u16, length: usize, choice: i32) -> *mut c_void {
    let mut r = ResultValue {
        object: ptr::null_mut(),
        locale: if name.is_null() {
            locale::native_icu_ulocale_default_category(1)
        } else {
            locale::native_icu_ulocale_create(name, length)
        },
        service: ptr::null_mut(),
        currency: ptr::null_mut(),
        created: Vec::new(),
        error: None,
    };
    let mut lv = MaybeUninit::uninit();
    locale::native_icu_ulocale_view(r.locale, lv.as_mut_ptr());
    let lv = lv.assume_init();
    if lv.code != 0 {
        r.error = Some(Error {
            code: 1,
            detail: lv.code,
            source: r.locale,
        });
    } else {
        r.service =
            service::native_icu_locale_service_get(SERVICE.0, lv.name.data, lv.name.length, choice);
        loop {
            let child = service::native_icu_locale_service_take_factory_result(r.service);
            if child.is_null() {
                break;
            }
            r.created.push(Box::from_raw(child.cast::<Created>()));
        }
        let mut sv = MaybeUninit::uninit();
        service::native_icu_locale_service_view(r.service, sv.as_mut_ptr());
        let sv = sv.assume_init();
        if sv.code != 0 {
            r.error = r.created.iter().find_map(|c| c.error).or(Some(Error {
                code: 2,
                detail: sv.code,
                source: r.service,
            }));
        } else if sv.value.is_null() {
            r.error = Some(Error {
                code: 5,
                detail: 0,
                source: ptr::null(),
            });
        } else {
            let prototype = &*sv.value.cast::<Formatter>();
            let mut status = 0;
            let engine = native_icu_nf_engine_clone(prototype.engine.lock().0, &mut status);
            if engine.is_null() {
                r.error = Some(Error {
                    code: 4,
                    detail: status,
                    source: ptr::null(),
                });
            } else {
                let mut formatter = Box::new(Formatter {
                    engine: Mutex::new(Engine(engine)),
                    actual: Vec::new(),
                    _currency_override: None,
                });
                if choice == 1 {
                    // Use REQUESTED locale, not the service's fallback/actual locale.
                    r.currency = currency::native_icu_currency_for_locale(lv.name.data, lv.name.length);
                    let mut cv = MaybeUninit::uninit();
                    currency::native_icu_currency_view(r.currency, cv.as_mut_ptr());
                    let cv = cv.assume_init();
                    if cv.code != 0 {
                        r.error = Some(Error { code: 8, detail: cv.code, source: r.currency });
                    } else {
                        let mut iso = [0u16; 4];
                        let input = if cv.currency.is_null() { ptr::null() } else {
                            assert_eq!(cv.iso.length, 3, "Currency owner ISO contract");
                            iso[..3].copy_from_slice(std::slice::from_raw_parts(cv.iso.data, 3));
                            iso.as_ptr()
                        };
                        // Preserve nullable original object/identity even though the C++ engine
                        // needs an effective symbol currency for its current pattern/parse surface.
                        formatter._currency_override = Some(Currency(currency::native_icu_currency_take(r.currency)));
                        let engine = formatter.engine.lock();
                        // ICU4J's null Symbols currency has international symbol XXX; ICU4C
                        // exposes its original uninitialized symbol as ¤¤. Select only this
                        // observed difference; never replace a real currency/explicit symbol.
                        let normalize = input.is_null() && native_icu_nf_engine_missing_currency_symbol(engine.0);
                        let status = native_icu_nf_engine_factory_currency(engine.0, input, normalize);
                        if status > 0 {
                            r.error = Some(Error { code: 4, detail: status, source: ptr::null() });
                        }
                    }
                }
                if r.error.is_none() {
                    // Original fmt.setLocale follows setCurrency, not vice versa.
                    formatter.actual = std::slice::from_raw_parts(sv.actual_locale.data, sv.actual_locale.length).to_vec();
                    r.object = Box::into_raw(formatter).cast();
                }
            }
        }
    }
    Box::into_raw(Box::new(r)).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_number_format_instance_view(
    result: *const c_void,
    out: *mut InstanceView,
) {
    let r = &*result.cast::<ResultValue>();
    let actual = if r.object.is_null() {
        &[][..]
    } else {
        &(*r.object.cast::<Formatter>()).actual
    };
    let e = r.error.unwrap_or(Error {
        code: 0,
        detail: 0,
        source: ptr::null(),
    });
    *out = InstanceView {
        code: e.code,
        detail: e.detail,
        source: e.source,
        object: r.object,
        actual_locale: Span {
            data: actual.as_ptr(),
            length: actual.len(),
        },
    };
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_number_format_instance_take(
    result: *mut c_void,
) -> *mut c_void {
    std::mem::replace(&mut (*result.cast::<ResultValue>()).object, ptr::null_mut())
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_number_format_instance_take_data_error(
    result: *mut c_void,
) -> *mut c_void {
    let r = &mut *result.cast::<ResultValue>();
    let mut p = locale::native_icu_ulocale_take_data_error(r.locale);
    if !p.is_null() {
        return p;
    }
    if !r.currency.is_null() {
        p = currency::native_icu_currency_take_error(r.currency);
        if !p.is_null() { return p; }
    }
    if !r.service.is_null() {
        p = service::native_icu_locale_service_take_data_error(r.service);
        if !p.is_null() {
            return p;
        }
    }
    for c in &r.created {
        p = bundle::native_icu_bundle_locale_names_take_data_error(c.names);
        if !p.is_null() {
            return p;
        }
        if !c.locale.is_null() {
            p = locale::native_icu_ulocale_take_data_error(c.locale);
            if !p.is_null() {
                return p;
            }
        }
        if !c.numbering.is_null() {
            p = numbering::native_icu_numbering_take_data_error(c.numbering);
            if !p.is_null() {
                return p;
            }
        }
    }
    ptr::null_mut()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_number_format_instance_cleanup_next(
    result: *mut c_void,
    failure: *mut Failure,
) -> bool {
    let r = &mut *result.cast::<ResultValue>();
    if locale::native_icu_ulocale_cleanup_next(r.locale, failure) {
        return true;
    }
    if !r.currency.is_null() && currency::native_icu_currency_cleanup_next(r.currency, failure) {
        return true;
    }
    if !r.service.is_null() && service::native_icu_locale_service_cleanup_next(r.service, failure) {
        return true;
    }
    for c in &r.created {
        if bundle::native_icu_bundle_locale_names_cleanup_next(c.names, failure) {
            return true;
        }
        if !c.locale.is_null() && locale::native_icu_ulocale_cleanup_next(c.locale, failure) {
            return true;
        }
        if !c.numbering.is_null()
            && numbering::native_icu_numbering_cleanup_next(c.numbering, failure)
        {
            return true;
        }
    }
    false
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_number_format_instance_drained(result: *const c_void) -> bool {
    let r = &*result.cast::<ResultValue>();
    locale::native_icu_ulocale_result_drained(r.locale)
        && (r.currency.is_null() || currency::native_icu_currency_drained(r.currency))
        && (r.service.is_null() || service::native_icu_locale_service_result_drained(r.service))
        && r.created.iter().all(|c| c.drained())
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_number_format_instance_release(result: *mut c_void) -> bool {
    if !native_icu_number_format_instance_drained(result) {
        return false;
    }
    let r = &mut *result.cast::<ResultValue>();
    if !r.currency.is_null() {
        assert!(currency::native_icu_currency_result_release(r.currency));
    }
    for c in &r.created {
        assert!(bundle::native_icu_bundle_locale_names_release(c.names));
        if !c.locale.is_null() {
            assert!(locale::native_icu_ulocale_result_release(c.locale));
        }
        if !c.numbering.is_null() {
            assert!(numbering::native_icu_numbering_result_release(c.numbering));
        }
    }
    if !r.service.is_null() {
        assert!(service::native_icu_locale_service_result_release(r.service));
    }
    assert!(locale::native_icu_ulocale_result_release(r.locale));
    if !r.object.is_null() {
        native_icu_number_format_release(r.object);
    }
    drop(Box::from_raw(result.cast::<ResultValue>()));
    true
}
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_number_format_release(format: *mut c_void) {
    drop(Box::from_raw(format.cast::<Formatter>()));
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_number_format_set_integer_only(
    format: *mut c_void,
    only: bool,
) -> i32 {
    native_icu_nf_engine_integer((*format.cast::<Formatter>()).engine.lock().0, only)
}
unsafe extern "C" fn exact(context: *mut c_void, text: *const c_char, length: i32) {
    *context.cast::<Vec<u8>>() =
        std::slice::from_raw_parts(text.cast::<u8>(), length as usize).to_vec();
}
// DecimalFormat returns Long or ICU BigDecimal, not a saturating C integer.
// Only the observable Number.intValue conversion is needed by ZoneMeta; keep the
// arbitrary-precision quantity/parse engine in ICU4C, not a second Rust BigDecimal.
fn decimal_int(text: &[u8], floating: f64) -> i32 {
    if text == b"NaN" || text == b"Infinity" {
        return floating as i32;
    }
    let negative = text.first() == Some(&b'-');
    let text = if negative || text.first() == Some(&b'+') {
        &text[1..]
    } else {
        text
    };
    let parts: Vec<_> = text.split(|b| *b == b'E' || *b == b'e').collect();
    let exponent = if parts.len() == 2 {
        std::str::from_utf8(parts[1])
            .unwrap()
            .parse::<i64>()
            .unwrap()
    } else {
        0
    };
    let digits: Vec<u8> = parts[0].iter().copied().filter(|b| *b != b'.').collect();
    let point = parts[0]
        .iter()
        .position(|b| *b == b'.')
        .unwrap_or(parts[0].len()) as i64;
    let integral = point + exponent;
    let first = digits
        .iter()
        .position(|b| *b != b'0')
        .unwrap_or(digits.len()) as i64;
    let magnitude = integral - first - 1;
    if magnitude > 999_999_999 {
        return if negative { i32::MIN } else { i32::MAX };
    }
    if integral <= 0 || integral - digits.len() as i64 >= 32 {
        return 0;
    }
    let mut value = 0u32;
    for i in 0..integral as usize {
        let digit = digits.get(i).map_or(0, |b| b - b'0');
        value = value.wrapping_mul(10).wrapping_add(u32::from(digit));
    }
    if negative {
        value.wrapping_neg() as i32
    } else {
        value as i32
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_number_format_parse_int_value(
    format: *mut c_void,
    text: *const u16,
    length: usize,
    index: i32,
    error_index: i32,
) -> IntegerParse {
    let mut out = IntegerParse {
        code: 0,
        detail: 0,
        found: false,
        index,
        error_index,
        value: 0,
    };
    if text.is_null() {
        out.code = 1;
        return out;
    }
    if index < 0 {
        out.code = 2;
        return out;
    }
    if index as usize >= length {
        return out;
    }
    if length > i32::MAX as usize {
        out.code = 4;
        return out;
    }
    let mut parsed = MaybeUninit::uninit();
    let mut decimal = Vec::<u8>::new();
    native_icu_nf_engine_parse(
        (*format.cast::<Formatter>()).engine.lock().0,
        text,
        length as i32,
        index,
        parsed.as_mut_ptr(),
        (&mut decimal as *mut Vec<u8>).cast(),
        exact,
    );
    let p = parsed.assume_init();
    if p.status > 0 {
        out.code = 3;
        out.detail = p.status;
        return out;
    }
    if p.found {
        out.found = true;
        out.index = p.index;
        out.value = match p.kind {
            0 => p.integer as i32,
            1 => decimal_int(&decimal, p.floating),
            _ => p.floating as i32,
        };
    } else if p.decimal && p.error_index >= 0 {
        out.error_index = p.error_index;
    }
    out
}

#[cfg(native_icu_date_core)]
mod selected {
    #[allow(unused_imports)]
use native_utf16::EncodeUtf16 as _;
use super::*;
    use native_icu_ulocale_owner::{date_resource_locale, DateLocaleError};
    use std::{collections::HashMap, sync::Arc};
    // The selected default NFService prototypes stay in this original NumberFormat
    // owner. No old service/Bundle chain or consumer-local factory cache is copied.
    static SERVICE: Lazy<Mutex<HashMap<(Vec<u16>, i32), Arc<Formatter>>>> =
        Lazy::new(|| Mutex::new(HashMap::new()));
    extern "C" { fn ucurr_forLocale_72(locale: *const c_char, result: *mut u16,
        capacity: i32, status: *mut i32) -> i32;
        fn ures_openNoDefault_72(package: *const c_char, locale: *const c_char,
            status: *mut i32) -> *mut c_void;
        fn ures_getStringByKeyWithFallback_72(resource: *const c_void, key: *const c_char,
            length: *mut i32, status: *mut i32) -> *const u16;
        fn ures_close_72(resource: *mut c_void);
    }
    struct ResultValue { object: *mut c_void, locale: *mut c_void,
        error: Option<DateLocaleError>, original: MaybeUninit<native_block_guard_abi::Failure>,
        has_original: bool, transferred: bool }
    impl ResultValue {
        fn fail(&mut self, mut error: DateLocaleError) {
            if let Some(original) = error.take_original_failure() { self.original.write(original); self.has_original = true; }
            self.error = Some(error);
        }
    }
    impl Drop for ResultValue { fn drop(&mut self) { unsafe {
        if !self.object.is_null() { native_icu_number_format_release(self.object); }
        if !self.locale.is_null() { locale::native_icu_ulocale_result_release(self.locale); }
        if self.has_original && !self.transferred { let original = self.original.assume_init_read();
            if let Some(destroy) = original.destroy { destroy(original.payload); } }
    } } }
    fn pattern(name: &[u16], resolved: &[u16], numbers: &[u16], choice: i32)
        -> Result<Vec<u16>, DateLocaleError> {
        struct Resource(*mut c_void);
        impl Drop for Resource { fn drop(&mut self) { unsafe { ures_close_72(self.0); } } }
        let locale8 = CString::new(String::from_utf16_lossy(resolved))
            .map_err(|_| DateLocaleError::icu(1, name))?;
        let mut status = 0;
        let resource = Resource(unsafe { ures_openNoDefault_72(ptr::null(), locale8.as_ptr(), &mut status) });
        if status > 0 { return Err(DateLocaleError::icu(status, name)); }
        let kind = match choice { 0 => "decimalFormat", 2 => "percentFormat", _ => {
            if native_icu_locale_id::keyword_value(name, &[99,102]).map_or(false, |value|
                value.iter().copied().eq("account".encode_utf16())) { "accountingFormat" } else { "currencyFormat" }
        } };
        let path = |ns: &[u16]| CString::new(format!("NumberElements/{}/patterns/{}",
            String::from_utf16_lossy(ns), kind)).expect("built-in numbering names have no NUL");
        let mut selected = path(numbers); let mut length = 0;
        let mut value = unsafe { ures_getStringByKeyWithFallback_72(resource.0,
            selected.as_ptr(), &mut length, &mut status) };
        let fallback_get = status == 2;
        if status == 2 {
            selected = path(&[108,97,116,110]); status = 0;
            value = unsafe { ures_getStringByKeyWithFallback_72(resource.0,
                selected.as_ptr(), &mut length, &mut status) };
        }
        if status == 2 {
            let message: Vec<u16> = "Can't find resource for bundle android.icu.impl.ICUResourceBundleImpl$ResourceTable, key 2"
                .to_utf16_vec();
            let key: Vec<u16> = selected.to_bytes().iter().map(|unit| u16::from(*unit)).collect();
            return Err(DateLocaleError::from_original(native_throwable_reference_sdk::missing_resource(
                Some(&message), Some(&key), None).map_or_else(|e| e.into_original(), |e| e.into_original())));
        }
        if status > 0 { return Err(DateLocaleError::icu(status, name)); }
        let mut result = Vec::new();
        result.try_reserve(length as usize).map_err(|_| DateLocaleError::icu(7, name))?;
        if length != 0 { result.extend_from_slice(unsafe { std::slice::from_raw_parts(value, length as usize) }); }
        if fallback_get && result == [0x2205,0x2205,0x2205] {
            let message: Vec<u16> = "Encountered NO_INHERITANCE_MARKER".to_utf16_vec();
            let key: Vec<u16> = selected.to_bytes().iter().map(|unit| u16::from(*unit)).collect();
            return Err(DateLocaleError::from_original(native_throwable_reference_sdk::missing_resource(
                Some(&message), Some(&key), None).map_or_else(|e| e.into_original(), |e| e.into_original())));
        }
        Ok(result)
    }
    fn create(name: &[u16], choice: i32) -> Result<Formatter, DateLocaleError> {
        let key = (name.to_vec(), choice);
        let cached = SERVICE.lock().get(&key).cloned();
        let prototype = match cached {
            Some(prototype) => prototype,
            None => {
                let numbering = native_icu_numbering_system_owner::date_numbering(name)?;
                let resolved = date_resource_locale(name)?;
                // Original getPattern precedes the full Symbols constructor. Keep its
                // actual missing/NO_INHERITANCE/allocating String failure boundary.
                let _pattern = pattern(name, &resolved, &numbering.name, choice)?;
                // Complete the real dependency constructor, including its original
                // defaults/list bounds and spacing/currency failures, before publication.
                let _symbols = native_icu_decimal_format_symbols_owner::date_construct_symbols(name)?;
                let numbering = native_icu_numbering_system_owner::date_numbering(name)?;
                let locale8 = CString::new(String::from_utf16_lossy(&resolved))
                    .map_err(|_| DateLocaleError::icu(1, name))?;
                let numbers8 = CString::new(String::from_utf16_lossy(&numbering.name))
                    .map_err(|_| DateLocaleError::icu(1, name))?;
                let mut status = 0;
                let engine = unsafe { native_icu_nf_engine_create(locale8.as_ptr(), numbers8.as_ptr(), choice, &mut status) };
                if status > 0 { return Err(DateLocaleError::icu(status, name)); }
                if engine.is_null() { return Err(DateLocaleError::icu(7, name)); }
                let candidate = Arc::new(Formatter { engine: Mutex::new(Engine(engine)), actual: resolved });
                let mut cache = SERVICE.lock();
                if let Some(previous) = cache.get(&key) { previous.clone() } else {
                    cache.try_reserve(1).map_err(|_| DateLocaleError::icu(7, name))?;
                    cache.insert(key, candidate.clone()); candidate
                }
            }
        };
        let mut status = 0;
        let engine = unsafe { native_icu_nf_engine_clone(prototype.engine.lock().0, &mut status) };
        if status > 0 { return Err(DateLocaleError::icu(status, name)); }
        if engine.is_null() { return Err(DateLocaleError::icu(7, name)); }
        let formatter = Formatter { engine: Mutex::new(Engine(engine)), actual: prototype.actual.clone() };
        if choice == 1 {
            // The requested locale, not the prototype's resource fallback, selects
            // the factory clone's Currency. rg is interpreted by the same locale parser.
            let requested = CString::new(String::from_utf16_lossy(name))
                .map_err(|_| DateLocaleError::icu(1, name))?;
            let mut iso = [0u16; 4]; status = 0;
            let length = if let Some(code) = native_icu_locale_id::keyword_value(name,
                &[99,117,114,114,101,110,99,121]) {
                if code.len() != 3 || code.iter().any(|c| !matches!(*c, 65..=90 | 97..=122)) {
                    return Err(DateLocaleError::from_original(native_throwable_reference_sdk::illegal_argument_message(
                        Some(&"The input currency code is not 3-letter alphabetic code.".to_utf16_vec()))
                        .map_or_else(|e| e.into_original(), |e| e.into_original())));
                }
                for (out, input) in iso.iter_mut().zip(&code) { *out = if (97..=122).contains(input) { *input - 32 } else { *input }; }
                3
            } else { unsafe { ucurr_forLocale_72(requested.as_ptr(), iso.as_mut_ptr(), 4, &mut status) } };
            // A region without a currency is the original nullable Currency, not
            // an invented ISO object. Non-missing errors remain real failures.
            if status > 0 && status != 2 { return Err(DateLocaleError::icu(status, name)); }
            let input = if status == 2 || length == 0 { ptr::null() } else { iso.as_ptr() };
            let engine = formatter.engine.lock();
            let normalize = input.is_null() && unsafe { native_icu_nf_engine_missing_currency_symbol(engine.0) };
            status = unsafe { native_icu_nf_engine_factory_currency(engine.0, input, normalize) };
            if status > 0 { return Err(DateLocaleError::icu(status, name)); }
        }
        Ok(formatter)
    }
    unsafe fn get_instance(name: *const u16, length: usize, choice: i32) -> *mut c_void {
        let mut result = Box::new(ResultValue { object: ptr::null_mut(), locale: ptr::null_mut(),
            error: None, original: MaybeUninit::uninit(), has_original: false, transferred: false });
        let mut supplied = Vec::new();
        let input = if name.is_null() {
            result.locale = locale::native_icu_ulocale_default_category(1);
            let mut view = MaybeUninit::uninit(); locale::native_icu_ulocale_view(result.locale, view.as_mut_ptr());
            let view = view.assume_init();
            if view.code != 0 {
                if view.code == 100 { let original = locale::native_icu_ulocale_take_data_error(result.locale)
                    .cast::<native_block_guard_abi::Failure>();
                    if !original.is_null() { result.original.write(ptr::read(original)); result.has_original = true; } }
                result.error = Some(DateLocaleError::icu(-1, &[])); return Box::into_raw(result).cast();
            }
            if supplied.try_reserve(view.name.length).is_err() {
                result.fail(DateLocaleError::icu(7, &[])); return Box::into_raw(result).cast();
            }
            if view.name.length != 0 { supplied.extend_from_slice(std::slice::from_raw_parts(view.name.data, view.name.length)); }
            &supplied
        } else if length == 0 { &[] } else { std::slice::from_raw_parts(name, length) };
        match create(input, choice) { Ok(formatter) => result.object = Box::into_raw(Box::new(formatter)).cast(),
            Err(error) => result.fail(error) }
        Box::into_raw(result).cast()
    }
    /// # Safety
    /// Borrow a canonical ULocale name, or null for the original FORMAT default.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_number_format_get(name: *const u16, length: usize) -> *mut c_void {
        get_instance(name, length, 0)
    }
    /// # Safety
    /// Same retained instance/FORMAT contract, with the original CURRENCYSTYLE.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_number_format_get_currency(name: *const u16, length: usize) -> *mut c_void {
        get_instance(name, length, 1)
    }
    /// # Safety
    /// Same retained instance/FORMAT contract, with the original PERCENTSTYLE.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_number_format_get_percent(name: *const u16, length: usize) -> *mut c_void {
        get_instance(name, length, 2)
    }
    /// # Safety
    /// Output borrows the retained formatter and its same original untransferred guard.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_number_format_instance_view(result: *const c_void, output: *mut InstanceView) {
        let result = &*result.cast::<ResultValue>();
        let actual = if result.object.is_null() { &[] } else { &(*result.object.cast::<Formatter>()).actual[..] };
        *output = InstanceView { code: if result.error.is_none() { 0 } else if result.has_original { 100 } else { 4 },
            detail: result.error.as_ref().map_or(0, |e| e.code),
            source: if result.has_original && !result.transferred { result.original.as_ptr().cast() } else { ptr::null() },
            object: result.object, actual_locale: Span { data: actual.as_ptr(), length: actual.len() } };
    }
    /// # Safety
    /// Transfers the formatter once; release it through the original same-owner endpoint.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_number_format_instance_take(result: *mut c_void) -> *mut c_void {
        std::mem::replace(&mut (*result.cast::<ResultValue>()).object, ptr::null_mut())
    }
    /// # Safety
    /// Marks the guard slot; read it once before releasing its outcome.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_number_format_instance_take_data_error(result: *mut c_void) -> *mut c_void {
        let result = &mut *result.cast::<ResultValue>(); if !result.has_original || result.transferred { return ptr::null_mut(); }
        result.transferred = true; result.original.as_mut_ptr().cast()
    }
    /// # Safety
    /// The owned C++ format and explicit resource references have no fallible Cleaner.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_number_format_instance_cleanup_next(_: *mut c_void, _: *mut Failure) -> bool { false }
    /// # Safety
    /// Borrow one live result; no deferred Cleaner step is outstanding.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_number_format_instance_drained(_: *const c_void) -> bool { true }
    /// # Safety
    /// Consume one outcome once, including a retained format or untransferred original cause.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_number_format_instance_release(result: *mut c_void) -> bool {
        drop(Box::from_raw(result.cast::<ResultValue>())); true
    }
}
