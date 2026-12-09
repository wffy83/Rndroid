// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! Concrete ICUResourceBundle loader. Calls original ULocale and Reader owners
//! directly through C ABI, never an application-supplied fallback strategy.
use super::{
    loading::OpenType,
    lookup::{Error, Loader, Lookup},
    nodes::Link,
    parent_locale,
    result::Outcome,
    values,
};
use native_icu_resource_reader_abi as reader;
use native_icu_ulocale_abi as locale;
use std::{ffi::c_void, mem::MaybeUninit};

pub(super) const ICU_BASE: &str = "android/icu/impl/data/icudt72b";
fn text(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}
unsafe extern "C" fn collect(context: *mut c_void, data: *const u16, length: usize) {
    let result = &mut *context.cast::<Result<Vec<u16>, Error>>();
    if let Ok(value) = result {
        if value.try_reserve(length).is_err() {
            *result = Err(values::Error::Allocation.into());
        } else {
            value.extend_from_slice(std::slice::from_raw_parts(data, length));
        }
    }
}
fn field(
    input: &[u16],
    get: unsafe extern "C" fn(*const u16, usize, *mut c_void, locale::Text),
) -> Result<Vec<u16>, Error> {
    let mut result: Result<Vec<u16>, Error> = Ok(Vec::new());
    unsafe {
        get(
            input.as_ptr(),
            input.len(),
            (&mut result as *mut Result<Vec<u16>, Error>).cast(),
            collect,
        );
    }
    result
}
unsafe fn copy(span: locale::Span) -> Vec<u16> {
    std::slice::from_raw_parts(span.data, span.length).to_vec()
}

pub(super) struct BundleLoader<'a> {
    pub outcome: &'a mut Outcome,
}
impl BundleLoader<'_> {
    pub unsafe fn find(&mut self, node: Link, key: &[u16], mode: u8) -> Result<Link, Error> {
        let mut lookup = Lookup::default();
        let result = match mode {
            0 => lookup.find_top(node, key, self),
            1 => lookup.at_key(node, key, self),
            2 => lookup.find_path(node, key, self),
            _ => unreachable!("original find operation"),
        }
        .map(|node| node.unwrap_or(std::ptr::null()));
        self.outcome.finish_lookup(lookup, result)
    }
    pub unsafe fn at_index(&mut self, node: Link, index: i32) -> Result<Link, Error> {
        let mut lookup = Lookup::default();
        let result = lookup
            .at_index(node, index, self)
            .map(|node| node.unwrap_or(std::ptr::null()));
        self.outcome.finish_lookup(lookup, result)
    }
    pub unsafe fn all_items(
        &mut self,
        node: Link,
        path: &[u16],
        context: *mut c_void,
        sink: native_icu_resource_bundle_abi::Sink,
    ) -> Result<Link, Error> {
        let mut lookup = Lookup::default();
        let result = lookup.all_items(node, path, context, sink, self);
        self.outcome.finish_lookup(lookup, result)
    }
    unsafe fn locale_view(&mut self, result: *mut c_void) -> Result<locale::View, Error> {
        // Own even the failed result before reading any borrowed payload.
        self.outcome.own_locale(result);
        let mut view = MaybeUninit::uninit();
        locale::native_icu_ulocale_view(result, view.as_mut_ptr());
        let view = view.assume_init();
        if view.code != 0 {
            Err(Error::ULocale(result))
        } else {
            Ok(view)
        }
    }
    pub unsafe fn open(
        &mut self,
        base: &[u16],
        name: &[u16],
        open: OpenType,
    ) -> Result<Link, Error> {
        let name = field(name, locale::native_icu_ulocale_base_name)?;
        let default_id = if open == OpenType::LocaleDefaultRoot {
            let view = self.locale_view(locale::native_icu_ulocale_default())?;
            let name = copy(view.name);
            Some(field(&name, locale::native_icu_ulocale_base_name)?)
        } else {
            None
        };
        let mut lookup = Lookup::default();
        let result = lookup.instantiate(base, &name, None, default_id.as_deref(), open, self);
        // Null remains an ordinary cache entry internally, but the public
        // getBundleInstance entry throws the original MissingResourceException.
        let result = match result {
            Ok(node) if node.is_null() => {
                let mut message = text("Could not find the bundle ");
                message.extend_from_slice(base);
                message.push(47);
                message.extend_from_slice(&name);
                message.extend(text(".res"));
                Err(Error::Missing {
                    message,
                    class_name: Vec::new(),
                    key: Some(Vec::new()),
                })
            }
            other => other,
        };
        self.outcome.finish_lookup(lookup, result)
    }
    pub unsafe fn get(&mut self, node: Link, key: &[u16]) -> Result<Link, Error> {
        let mut lookup = Lookup::default();
        let result = lookup.get_key(node, key, self);
        self.outcome.finish_lookup(lookup, result)
    }
    pub unsafe fn index(&mut self, node: Link, index: i32) -> Result<Link, Error> {
        let mut lookup = Lookup::default();
        let result = lookup.get_index(node, index, self);
        self.outcome.finish_lookup(lookup, result)
    }
    pub unsafe fn get_path(&mut self, node: Link, path: &[u16]) -> Result<Link, Error> {
        let mut lookup = Lookup::default();
        let result = lookup.get_path(node, path, self);
        self.outcome.finish_lookup(lookup, result)
    }
    pub unsafe fn string_path(
        &mut self,
        node: Link,
        path: &[u16],
        required: bool,
    ) -> Result<Option<Vec<u16>>, Error> {
        let mut lookup = Lookup::default();
        let result = lookup.string_path(node, path, required, self);
        self.outcome.finish_text_lookup(lookup, result)
    }
}
impl Loader for BundleLoader<'_> {
    fn get_bundle_instance(&mut self, base: &[u16], name: &[u16]) -> Result<Link, Error> {
        // Every item/%%ALIAS loads with a fresh original default, not its parent's snapshot.
        unsafe { self.open(base, name, OpenType::LocaleDefaultRoot) }
    }
    fn create_bundle(&mut self, base: &[u16], name: &[u16]) -> Result<Link, Error> {
        unsafe {
            let opened = reader::native_icu_resource_reader_acquire_in(
                base.as_ptr(),
                base.len(),
                name.as_ptr(),
                name.len(),
            );
            self.outcome.own_open(opened);
            let mut lookup = Lookup::default();
            let result = lookup.create_from_reader(opened, base, name, self);
            self.outcome.finish_lookup(lookup, result)
        }
    }
    fn parent_locale(
        &mut self,
        name: &[u16],
        original: &[u16],
        open: OpenType,
    ) -> Result<Option<Vec<u16>>, Error> {
        let variant = if name.last() == Some(&95) {
            Vec::new()
        } else {
            field(name, locale::native_icu_ulocale_raw_variant)?
        };
        if let Some(parent) = parent_locale::variant_parent(name, &variant) {
            return Ok(parent);
        }
        unsafe {
            let result = locale::native_icu_ulocale_create(name.as_ptr(), name.len());
            let view = self.locale_view(result)?;
            let language = copy(view.language);
            let script = copy(view.script);
            let region = copy(view.region);
            if open == OpenType::LocaleDefaultRoot {
                if let Some(parent) = parent_locale::explicit_parent(name) {
                    return Ok(parent);
                }
            }
            // Only the region-without-script branch calls the raw origName getter.
            let original_script = if script.is_empty() && !region.is_empty() {
                field(original, locale::native_icu_ulocale_raw_script)?
            } else {
                Vec::new()
            };
            Ok(parent_locale::parent(
                &language,
                &script,
                &region,
                &original_script,
                open,
            ))
        }
    }
}

pub(super) fn base() -> Vec<u16> {
    text(ICU_BASE)
}

pub(super) fn open_type(kind: u8) -> OpenType {
    match kind {
        0 => OpenType::LocaleDefaultRoot,
        1 => OpenType::LocaleRoot,
        2 => OpenType::LocaleOnly,
        3 => OpenType::Direct,
        _ => unreachable!("original OpenType contract"),
    }
}
