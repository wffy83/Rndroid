// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! DecimalFormatSymbols instance construction, shallow clone and spacing mutation.
use super::{Data, Digits, Outcome as DataResult, TextValue};
use native_icu_currency_abi as currency;
use native_icu_currency_data_abi as spacing;
use native_icu_currency_display_info_abi as display;
use native_icu_decimal_format_symbols_abi::{Failure, InstanceResult, SnapshotView, Span};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::{ffi::c_void, mem::MaybeUninit, ptr, sync::Arc};
fn text(s: &str) -> TextValue {
    Arc::new(s.encode_utf16().collect())
}
fn span(s: &[u16]) -> Span {
    Span {
        data: s.as_ptr(),
        length: s.len(),
    }
}
unsafe fn copy(s: Span) -> Result<TextValue, Error> {
    let mut value = Vec::new();
    value.try_reserve(s.length).map_err(|_| Error::Allocation)?;
    value.extend_from_slice(std::slice::from_raw_parts(s.data, s.length));
    Ok(Arc::new(value))
}
static DEFAULT_CHARS: Lazy<Arc<[u16; 10]>> =
    Lazy::new(|| Arc::new(std::array::from_fn(|i| 48 + i as u16)));
struct Fields {
    requested: TextValue,
    valid: TextValue,
    digit_strings: Digits,
    digits: Arc<[u16; 10]>,
    code_point_zero: i32,
    strings: [TextValue; 13],
    characters: [u16; 8],
    currency: *const c_void,
    international: TextValue,
    symbol: TextValue,
    pattern: Option<TextValue>,
    rows: [*const c_void; 2],
}
// These are original immutable strings/Currency and owned CurrencyData rows.
// The field lock is only Native memory-safety serialization of mutable fields;
// it is never held across data/provider calls or external callbacks.
unsafe impl Send for Fields {}
type Symbols = Mutex<Fields>;
impl Clone for Fields {
    fn clone(&self) -> Self {
        unsafe {
            if !self.currency.is_null() {
                currency::native_icu_currency_retain(self.currency);
            }
            for row in self.rows {
                if !row.is_null() {
                    spacing::native_icu_currency_spacing_row_retain(row);
                }
            }
        }
        Self {
            requested: self.requested.clone(),
            valid: self.valid.clone(),
            digit_strings: self.digit_strings.clone(),
            digits: self.digits.clone(),
            code_point_zero: self.code_point_zero,
            strings: self.strings.clone(),
            characters: self.characters,
            currency: self.currency,
            international: self.international.clone(),
            symbol: self.symbol.clone(),
            pattern: self.pattern.clone(),
            rows: self.rows,
        }
    }
}
impl Drop for Fields {
    fn drop(&mut self) {
        // Only non-fallible heap-value references here; no Bundle/Reader cleanup in Drop.
        unsafe {
            if !self.currency.is_null() {
                currency::native_icu_currency_release(self.currency);
            }
            for row in self.rows {
                if !row.is_null() {
                    spacing::native_icu_currency_spacing_row_release(row);
                }
            }
        }
    }
}
impl Fields {
    fn from_data(data: &Data, name: &[u16]) -> Self {
        // setDigitStrings creates a new array, initially sharing immutable strings.
        let digit_strings = Arc::new(data.digits.as_ref().clone());
        let mut chars = Some([0u16; 10]);
        let mut zero = -1;
        for (i, value) in digit_strings.iter().enumerate() {
            let (cp, width) = match value.first().copied() {
                None => (-1, 0),
                Some(first)
                    if (0xD800..=0xDBFF).contains(&first)
                        && value
                            .get(1)
                            .map_or(false, |v| (0xDC00..=0xDFFF).contains(v)) =>
                {
                    (
                        0x10000 + ((first as i32 - 0xD800) << 10) + (value[1] as i32 - 0xDC00),
                        2,
                    )
                }
                Some(first) => (first as i32, 1),
            };
            if width == value.len() {
                if width == 1 {
                    if let Some(chars) = chars.as_mut() {
                        chars[i] = cp as u16;
                    }
                } else {
                    chars = None;
                }
                if i == 0 {
                    zero = cp;
                } else if cp != zero + i as i32 {
                    zero = -1;
                }
            } else {
                zero = -1;
                chars = None;
            }
        }
        let mut fields = Self {
            requested: Arc::new(name.to_vec()),
            valid: Arc::new(data.valid_locale.clone()),
            digit_strings,
            digits: chars.map_or_else(|| DEFAULT_CHARS.clone(), Arc::new),
            code_point_zero: zero,
            strings: std::array::from_fn(|i| data.symbols[i].clone()),
            characters: [0; 8],
            currency: ptr::null(),
            international: text(""),
            symbol: text(""),
            pattern: None,
            rows: [ptr::null(); 2],
        };
        fields.update_characters();
        fields
    }
    fn update_characters(&mut self) {
        for (i, (s, fallback)) in [
            (0, 46),
            (1, 44),
            (2, 37),
            (3, 45),
            (4, 43),
            (6, 0x2030),
            (9, 46),
            (10, 44),
        ]
        .iter()
        .enumerate()
        {
            let value = &self.strings[*s];
            self.characters[i] = if value.len() == 1 {
                value[0]
            } else {
                *fallback
            };
        }
    }
    fn view(&self) -> SnapshotView {
        SnapshotView {
            requested_locale: span(&self.requested),
            valid_locale: span(&self.valid),
            actual_locale: span(&self.valid),
            digit_strings: std::array::from_fn(|i| span(&self.digit_strings[i])),
            digits: *self.digits,
            code_point_zero: self.code_point_zero,
            strings: std::array::from_fn(|i| span(&self.strings[i])),
            characters: self.characters,
            pattern_separator: 59,
            digit: 35,
            pad_escape: 42,
            significant_digit: 64,
            currency: self.currency,
            international_currency_symbol: span(&self.international),
            currency_symbol: span(&self.symbol),
            currency_pattern_is_null: self.pattern.is_none(),
            currency_pattern: self.pattern.as_ref().map_or(span(&[]), |v| span(v)),
            spacing: self.rows,
        }
    }
}
enum Error {
    Data,
    Display(*mut c_void),
    Currency(*mut c_void),
    Allocation,
    Spacing(i32),
}
struct ResultOwner {
    object: *const c_void,
    error: Option<Error>,
    message: Vec<u16>,
    data: *mut c_void,
    displays: Vec<*mut c_void>,
    currencies: Vec<*mut c_void>,
}
impl ResultOwner {
    fn new() -> Self {
        Self {
            object: ptr::null(),
            error: None,
            message: Vec::new(),
            data: ptr::null_mut(),
            displays: Vec::new(),
            currencies: Vec::new(),
        }
    }
    unsafe fn display(&mut self, p: *mut c_void) -> Result<display::View, Error> {
        self.displays.push(p);
        let mut v = MaybeUninit::uninit();
        display::native_icu_currency_display_view(p, v.as_mut_ptr());
        let v = v.assume_init();
        if v.code == 0 {
            Ok(v)
        } else {
            Err(Error::Display(p))
        }
    }
    unsafe fn currency(&mut self, p: *mut c_void) -> Result<currency::View, Error> {
        self.currencies.push(p);
        let mut v = MaybeUninit::uninit();
        currency::native_icu_currency_view(p, v.as_mut_ptr());
        let v = v.assume_init();
        if v.code == 0 {
            Ok(v)
        } else {
            Err(Error::Currency(p))
        }
    }
    unsafe fn initialize_currency(
        &mut self,
        fields: &mut Fields,
        info: *const c_void,
    ) -> Result<(), Error> {
        let spacing_result = display::native_icu_currency_display_spacing(info);
        self.display(spacing_result)?;
        let sp = display::native_icu_currency_display_take_spacing(spacing_result);
        for side in 0..2 {
            fields.rows[side] = spacing::native_icu_currency_spacing_row(sp, side);
        }
        spacing::native_icu_currency_spacing_release(sp);
        let name = &fields.requested;
        let result = currency::native_icu_currency_for_locale(name.as_ptr(), name.len());
        let view = self.currency(result)?;
        // Original setCurrencyOrNull first assigns the Currency, then its code,
        // then performs a fresh provider lookup via Currency.getSymbol(ulocale).
        fields.currency = currency::native_icu_currency_take(result);
        if fields.currency.is_null() {
            fields.international = text("XXX");
            fields.symbol = text("¤");
            fields.pattern = None;
            return Ok(());
        }
        fields.international = copy(view.iso)?;
        let result =
            currency::native_icu_currency_symbol(fields.currency, name.as_ptr(), name.len());
        let symbol = self.currency(result)?;
        fields.symbol = copy(symbol.symbol)?;
        // Preserve the earlier displayInfo receiver, even if callbacks evicted it
        // from the provider while Currency was being selected or its symbol loaded.
        let code = &fields.international;
        let result =
            display::native_icu_currency_display_formatting(info, code.as_ptr(), code.len());
        let format = self.display(result)?;
        if format.has_format {
            fields.strings[9] = copy(format.decimal)?;
            fields.update_characters();
            fields.strings[10] = copy(format.grouping)?;
            fields.update_characters();
            fields.pattern = Some(copy(format.pattern)?);
        }
        Ok(())
    }
    unsafe fn create(&mut self, name: &[u16]) -> Result<(), Error> {
        self.data = super::native_icu_decimal_symbols_data(name.as_ptr(), name.len());
        let data = &*self.data.cast::<DataResult>();
        if data.error.is_some() {
            return Err(Error::Data);
        }
        let mut fields = Fields::from_data(data.value.as_ref().unwrap(), name);
        let result = display::native_icu_currency_display_get(name.as_ptr(), name.len(), true);
        self.display(result)?;
        let info = display::native_icu_currency_display_take_info(result);
        let initialized = self.initialize_currency(&mut fields, info);
        self.displays
            .push(display::native_icu_currency_display_release(info));
        initialized?;
        self.object = Arc::into_raw(Arc::new(Mutex::new(fields))).cast();
        Ok(())
    }
    unsafe fn drained(&self) -> bool {
        self.object.is_null()
            && (self.data.is_null() || super::native_icu_decimal_symbols_data_drained(self.data))
            && self
                .displays
                .iter()
                .all(|p| display::native_icu_currency_display_drained(*p))
            && self
                .currencies
                .iter()
                .all(|p| currency::native_icu_currency_drained(*p))
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_decimal_symbols_create(
    name: *const u16,
    length: usize,
) -> *mut c_void {
    let mut out = ResultOwner::new();
    out.error = out.create(std::slice::from_raw_parts(name, length)).err();
    Box::into_raw(Box::new(out)).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_decimal_symbols_result_view(
    result: *const c_void,
    view: *mut InstanceResult,
) {
    let out = &*result.cast::<ResultOwner>();
    let mut v = InstanceResult {
        code: 0,
        detail: 0,
        source: ptr::null(),
        message: span(&out.message),
        object: out.object,
    };
    match &out.error {
        None => (),
        Some(Error::Data) => {
            v.code = 1;
            v.source = out.data;
        }
        Some(Error::Display(p)) => {
            v.code = 2;
            v.source = *p;
        }
        Some(Error::Currency(p)) => {
            v.code = 3;
            v.source = *p;
        }
        Some(Error::Allocation) => v.code = 4,
        Some(Error::Spacing(item)) => {
            v.code = 5;
            v.detail = *item;
        }
    }
    *view = v;
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_decimal_symbols_take(result: *mut c_void) -> *const c_void {
    std::mem::replace(&mut (*result.cast::<ResultOwner>()).object, ptr::null())
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_decimal_symbols_retain(object: *const c_void) {
    Arc::increment_strong_count(object.cast::<Symbols>());
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_decimal_symbols_release(object: *const c_void) {
    drop(Arc::from_raw(object.cast::<Symbols>()));
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_decimal_symbols_clone(object: *const c_void) -> *const c_void {
    let fields = (*object.cast::<Symbols>()).lock().clone();
    Arc::into_raw(Arc::new(Mutex::new(fields))).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_decimal_symbols_snapshot(object: *const c_void) -> *mut c_void {
    Box::into_raw(Box::new((*object.cast::<Symbols>()).lock().clone())).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_decimal_symbols_snapshot_view(
    snapshot: *const c_void,
    view: *mut SnapshotView,
) {
    *view = (*snapshot.cast::<Fields>()).view();
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_decimal_symbols_snapshot_release(snapshot: *mut c_void) {
    drop(Box::from_raw(snapshot.cast::<Fields>()));
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_decimal_symbols_set_spacing(
    object: *const c_void,
    item: i32,
    before: bool,
    value: *const u16,
    length: usize,
) -> *mut c_void {
    let mut out = ResultOwner::new();
    if !(0..=2).contains(&item) {
        out.error = Some(Error::Spacing(item));
        out.message = format!("unknown currency spacing: {item}")
            .encode_utf16()
            .collect();
    } else {
        let mut fields = (*object.cast::<Symbols>()).lock();
        let side = if before { 0 } else { 1 };
        let row = spacing::native_icu_currency_spacing_row_clone(fields.rows[side]);
        let old = std::mem::replace(&mut fields.rows[side], row);
        spacing::native_icu_currency_spacing_row_release(old);
        if spacing::native_icu_currency_spacing_set(row, item as usize, value, length, false) != 0 {
            out.error = Some(Error::Allocation);
        }
    }
    Box::into_raw(Box::new(out)).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_decimal_symbols_take_error(result: *mut c_void) -> *mut c_void {
    let out = &*result.cast::<ResultOwner>();
    match &out.error {
        Some(Error::Data) => super::native_icu_decimal_symbols_data_take_error(out.data),
        Some(Error::Display(p)) => display::native_icu_currency_display_take_error(*p),
        Some(Error::Currency(p)) => currency::native_icu_currency_take_error(*p),
        _ => ptr::null_mut(),
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_decimal_symbols_cleanup_next(
    result: *mut c_void,
    failure: *mut Failure,
) -> bool {
    let out = &mut *result.cast::<ResultOwner>();
    (!out.data.is_null() && super::native_icu_decimal_symbols_data_cleanup_next(out.data, failure))
        || out
            .displays
            .iter()
            .any(|p| display::native_icu_currency_display_cleanup_next(*p, failure))
        || out
            .currencies
            .iter()
            .any(|p| currency::native_icu_currency_cleanup_next(*p, failure))
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_decimal_symbols_result_drained(result: *const c_void) -> bool {
    (*result.cast::<ResultOwner>()).drained()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_decimal_symbols_result_release(result: *mut c_void) -> bool {
    if !native_icu_decimal_symbols_result_drained(result) {
        return false;
    }
    let out = Box::from_raw(result.cast::<ResultOwner>());
    if !out.data.is_null() {
        assert!(super::native_icu_decimal_symbols_data_release(out.data));
    }
    for p in out.displays {
        assert!(display::native_icu_currency_display_result_release(p));
    }
    for p in out.currencies {
        assert!(currency::native_icu_currency_result_release(p));
    }
    true
}
