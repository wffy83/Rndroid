// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LocaleDisplayNamesImpl's one cache and real ICU4C display-name objects, not a Frame copy.
//! Selected STANDARD/FULL/SUBSTITUTE and the three Subtype capitalization contexts are paired.
use native_icu_locale_display_names_abi::{InstanceResult, Reference, Text};
use native_icu_ulocale_abi as ulocale;
use std::{ffi::{c_char, c_void, CString}, mem::MaybeUninit, ptr::NonNull,
    sync::{Arc, Mutex}};

extern "C" {
    fn uldn_openForContext_72(locale: *const c_char, contexts: *mut i32, length: i32,
        status: *mut i32) -> *mut c_void;
    fn uldn_close_72(value: *mut c_void);
    fn uldn_localeDisplayName_72(value: *const c_void, locale: *const c_char,
        output: *mut u16, capacity: i32, status: *mut i32) -> i32;
}

struct LocaleOutcome(NonNull<c_void>);
unsafe impl Send for LocaleOutcome {}
unsafe impl Sync for LocaleOutcome {}
impl LocaleOutcome {
    fn view(&self) -> ulocale::View {
        let mut output = MaybeUninit::uninit();
        unsafe { ulocale::native_icu_ulocale_view(self.0.as_ptr(), output.as_mut_ptr()); output.assume_init() }
    }
    unsafe fn from_locale(locale: *const c_void) -> Result<Self, Error> {
        let value = Self(NonNull::new(ulocale::native_icu_ulocale_for_locale(locale))
            .expect("ULocale always returns an owned outcome"));
        if value.view().code == 0 { Ok(value) } else { Err(Error::Locale(value)) }
    }
    fn name(&self) -> Vec<u16> {
        let span = self.view().name;
        if span.length == 0 { Vec::new() } else {
            unsafe { std::slice::from_raw_parts(span.data, span.length).to_vec() }
        }
    }
}
impl Drop for LocaleOutcome {
    fn drop(&mut self) {
        // This Native forLocale producer owns only the original immutable Locale/ULocale
        // cache leases. It never opens the withdrawn legacy ByteBuffer resource chain.
        assert!(unsafe { ulocale::native_icu_ulocale_result_release(self.0.as_ptr()) });
    }
}

enum Error { Locale(LocaleOutcome), Icu(i32), Unpaired }
impl Error {
    fn readout(&self) -> native_throwable_print_abi::BorrowedException {
        match self {
            Self::Locale(value) => {
                let view = value.view();
                if view.code == 100 && !view.source.is_null() {
                    let source = unsafe { &*view.source.cast::<native_block_guard_abi::Failure>() };
                    unsafe { source.readout.cast::<native_throwable_print_abi::BorrowedException>()
                        .as_ref().copied() }.unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE)
                } else { native_throwable_print_abi::BorrowedException::UNAVAILABLE }
            },
            _ => native_throwable_print_abi::BorrowedException::UNAVAILABLE,
        }
    }
    fn transfer(self) -> native_thread_abi::UncaughtFailure {
        let readout = self.readout();
        native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure { payload: Box::into_raw(Box::new(self)).cast(),
                destroy: Some(release_error), describe: Some(describe_error) },
            thread_death: readout.operations.thread_death, print_stack: Some(print_error), readout,
        }
    }
}
// API: M:android.icu.text.LocaleDisplayNames#getInstance(java.util.Locale,android.icu.text.DisplayContext...), M:android.icu.text.LocaleDisplayNames#localeDisplayName(java.util.Locale)
unsafe extern "C" fn release_error(value: *mut c_void) { drop(Box::from_raw(value.cast::<Error>())); }
// API: M:android.icu.text.LocaleDisplayNames#getInstance(java.util.Locale,android.icu.text.DisplayContext...), M:android.icu.text.LocaleDisplayNames#localeDisplayName(java.util.Locale)
unsafe extern "C" fn print_error(value: *const c_void,
    target: *const native_throwable_print_abi::PrintStreamOrWriter) -> native_thread_abi::OutputResult {
    let readout = (&*value.cast::<Error>()).readout();
    match readout.operations.print_stack {
        Some(print) if !readout.context.is_null() => print(readout.context, target),
        _ => native_thread_abi::OutputResult::FormatCode(native_throwable_print_abi::FormatCode::UnsupportedReadout),
    }
}
// API: M:android.icu.text.LocaleDisplayNames#getInstance(java.util.Locale,android.icu.text.DisplayContext...), M:android.icu.text.LocaleDisplayNames#localeDisplayName(java.util.Locale)
unsafe extern "C" fn describe_error(value: *const c_void, context: *mut c_void,
    receive: native_thread_abi::Text) {
    let error = &*value.cast::<Error>();
    let message = match error {
        Error::Locale(value) => {
            let view = value.view();
            if view.code == 100 && !view.source.is_null() {
                let source = &*view.source.cast::<native_block_guard_abi::Failure>();
                if let Some(describe) = source.describe { describe(source.payload, context, receive); return; }
            }
            format!("LocaleDisplayNames ULocale conversion failure {}/{}", view.code, view.detail)
        },
        Error::Icu(code) => format!("LocaleDisplayNames shared ICU4C failure {code}"),
        Error::Unpaired => "LocaleDisplayNames non-selected context or non-ASCII locale ID is not paired".to_owned(),
    };
    receive(context, message.as_ptr(), message.len());
}

fn c_name(name: &[u16]) -> Result<CString, Error> {
    if name.iter().any(|unit| *unit == 0 || *unit > 127) { return Err(Error::Unpaired); }
    CString::new(name.iter().map(|unit| *unit as u8).collect::<Vec<_>>()).map_err(|_| Error::Unpaired)
}

struct Engine(NonNull<c_void>);
unsafe impl Send for Engine {}
impl Drop for Engine { fn drop(&mut self) { unsafe { uldn_close_72(self.0.as_ptr()); } } }
struct DisplayNames {
    // Same input ULocale root retained by the original constructor/cache, not just its name.
    _locale: LocaleOutcome,
    engine: Option<Mutex<Engine>>,
}
#[derive(PartialEq, Eq)]
struct Key { name: Vec<u16>, contexts: [i32; 4] }
struct Cache { key: Option<Key>, value: Option<Arc<DisplayNames>> }
static CACHE: Mutex<Cache> = Mutex::new(Cache { key: None, value: None });

fn contexts(values: &[i32]) -> Result<[i32; 4], Error> {
    let mut result = [0, 256, 512, 768]; // original STANDARD/NONE/FULL/SUBSTITUTE defaults
    for value in values {
        match *value {
            0..=1 => result[0] = *value,
            256..=260 => result[1] = *value,
            512..=513 => result[2] = *value,
            768..=769 => result[3] = *value,
            _ => return Err(Error::Unpaired), // impossible for a valid original enum object
        }
    }
    if result[0] != 0 || result[2] != 512 || result[3] != 768
        || !matches!(result[1], 257..=259) { return Err(Error::Unpaired); }
    Ok(result)
}

// API: M:android.icu.text.LocaleDisplayNames#getInstance(java.util.Locale,android.icu.text.DisplayContext...)
unsafe extern "C" fn retain(value: *const c_void) { Arc::<DisplayNames>::increment_strong_count(value.cast()); }
// API: M:android.icu.text.LocaleDisplayNames#getInstance(java.util.Locale,android.icu.text.DisplayContext...)
unsafe extern "C" fn release(value: *const c_void) { drop(Arc::<DisplayNames>::from_raw(value.cast())); }
fn reference(value: Arc<DisplayNames>) -> Reference {
    Reference { data: Arc::into_raw(value).cast(), retain, release }
}
fn empty_reference() -> Reference { Reference { data: std::ptr::null(), retain, release } }

/// Original public getInstance(Locale,DisplayContext...) selected path.
/// # Safety
/// Locale is a retained real libcore Locale handle; contexts are valid original enum values.
/// Output is writable, and one successful reference or one failure must be consumed once.
// API: M:android.icu.text.LocaleDisplayNames#getInstance(java.util.Locale,android.icu.text.DisplayContext...)
#[no_mangle]
pub unsafe extern "C" fn native_icu_locale_display_names_get_instance(locale: *const c_void,
    values: *const i32, length: usize, output: *mut InstanceResult) {
    let result: Result<Arc<DisplayNames>, Error> = (|| {
        // Original ULocale.forLocale occurs before the reflective factory/catch prefix.
        let locale = LocaleOutcome::from_locale(locale)?;
        let values = if length == 0 { &[] } else { std::slice::from_raw_parts(values, length) };
        let contexts = contexts(values)?;
        let name = locale.name();
        let c_locale = c_name(&name)?;
        let key = Key { name, contexts };
        let mut cache = CACHE.lock().unwrap_or_else(|error| error.into_inner());
        if cache.key.as_ref() == Some(&key) {
            if let Some(value) = cache.value.as_ref() { return Ok(value.clone()); }
            // An earlier first constructor failure already committed this key. Cache.get
            // returns its actual null value without retrying; the outer factory creates
            // a fresh LastResort receiver on each such call.
            return Ok(Arc::new(DisplayNames { _locale: locale, engine: None }));
        }
        // Cache.get commits its key fields before constructing the new Impl.
        cache.key = Some(key);
        let mut status = 0;
        let mut arguments = contexts;
        let raw = uldn_openForContext_72(c_locale.as_ptr(), arguments.as_mut_ptr(), 4, &mut status);
        if status > 0 || raw.is_null() {
            if !raw.is_null() { uldn_close_72(raw); }
            // The original factory catches InvocationTargetException and constructs a new
            // LastResort object; it does NOT overwrite the previous Impl cache on failure.
            return Ok(Arc::new(DisplayNames { _locale: locale, engine: None }));
        }
        let value = Arc::new(DisplayNames { _locale: locale,
            engine: Some(Mutex::new(Engine(NonNull::new(raw).expect("checked ICU object")))) });
        let old = cache.value.replace(value.clone());
        drop(cache);
        drop(old);
        Ok(value)
    })();
    *output = match result {
        Ok(value) => InstanceResult { value: reference(value), failure: native_thread_abi::UncaughtFailure::success() },
        Err(error) => InstanceResult { value: empty_reference(), failure: error.transfer() },
    };
}

/// Original public localeDisplayName(Locale), retaining both actual receiver and forLocale root.
/// # Safety
/// Receiver is a live reference from getInstance; Locale is the real retained SDK handle.
/// The synchronous text callback must not unwind or retain the borrowed span.
// API: M:android.icu.text.LocaleDisplayNames#localeDisplayName(java.util.Locale)
#[no_mangle]
pub unsafe extern "C" fn native_icu_locale_display_names_locale_display_name(receiver: *const c_void,
    locale: *const c_void, context: *mut c_void, receive: Text) -> native_thread_abi::UncaughtFailure {
    let result: Result<Vec<u16>, Error> = (|| {
        let receiver = &*receiver.cast::<DisplayNames>();
        let locale = LocaleOutcome::from_locale(locale)?;
        let name = locale.name();
        let Some(engine) = receiver.engine.as_ref() else { return Ok(name); };
        let locale = c_name(&name)?;
        let engine = engine.lock().unwrap_or_else(|error| error.into_inner());
        let mut output = vec![0u16; 128];
        loop {
            let mut status = 0;
            let count = uldn_localeDisplayName_72(engine.0.as_ptr(), locale.as_ptr(), output.as_mut_ptr(),
                i32::try_from(output.len()).map_err(|_| Error::Icu(7))?, &mut status);
            if status == 15 && count >= 0 { output.resize(count as usize + 1, 0); continue; }
            if status > 0 || count < 0 { return Err(Error::Icu(status)); }
            output.truncate(count as usize);
            return Ok(output);
        }
    })();
    match result {
        Ok(value) => { receive(context, true, value.as_ptr(), value.len()); native_thread_abi::UncaughtFailure::success() },
        Err(error) => error.transfer(),
    }
}
