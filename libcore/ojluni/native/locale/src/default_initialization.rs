// Copyright (c) 2010, 2020, Oracle and/or its affiliates. All rights reserved.
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Locale.initDefault, called only by the original NoImagePreloadHolder default query.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_locale_value;
use native_locale_value::Locale;
#[cfg(not(native_framework_libcore))]
use native_system_property_object_abi as system;

#[cfg_attr(not(native_icu_date_core), derive(Clone, Copy))]
pub(super) struct Error {
    pub code: i32,
    pub detail: i32,
    #[cfg(native_icu_date_core)]
    pub original: native_block_guard_abi::Failure,
}

impl Error {
    fn access(detail: i32) -> Self {
        Self { code: 1, detail,
            #[cfg(native_icu_date_core)]
            original: match detail {
                // These are producer-declared conditions, never a diagnostic-text catch.
                3 => native_throwable_reference_sdk::null_pointer()
                    .map_or_else(|e| e.into_original(), |e| e.into_original()),
                5 => native_throwable_reference_sdk::out_of_memory()
                    .map_or_else(|e| e.into_original(), |e| e.into_original()),
                _ => native_block_guard_abi::Failure::success(),
            },
        }
    }
}

fn copy(units: &[u16]) -> Result<Vec<u16>, Error> {
    #[cfg(not(native_icu_date_core))]
    { Ok(units.to_vec()) }
    #[cfg(native_icu_date_core)]
    {
    let mut result = Vec::new();
    result.try_reserve(units.len()).map_err(|_| Error::access(5))?;
    result.extend_from_slice(units);
    Ok(result)
    }
}

#[cfg(native_framework_libcore)]
fn get(name: &str, default: Option<&str>) -> Result<Option<Vec<u16>>, Error> {
    let key: Vec<u16> = name.to_utf16_vec();
    crate::native_system_property_object::with_property(&key, |units| match units {
        Some(units) => copy(units).map(Some),
        None => Ok(default.map(|value| value.to_utf16_vec())),
    }).map_err(Error::access)?
}

#[cfg(not(native_framework_libcore))]
fn get(name: &str, default: Option<&str>) -> Result<Option<Vec<u16>>, Error> {
    let key: Vec<u16> = name.to_utf16_vec();
    let result = unsafe { system::native_system_get_property(key.as_ptr(), key.len()) };
    #[cfg(native_icu_date_core)]
    if result.code != 0 {
        unsafe { native_properties_abi::native_properties_value_release(result.value) };
        return Err(Error::access(result.code));
    }
    let value = if result.value.reference.is_null() {
        Ok(default.map(|s| s.to_utf16_vec()))
    } else {
        let units = if result.value.length == 0 { &[][..] } else {
            unsafe { std::slice::from_raw_parts(result.value.units, result.value.length) }
        };
        copy(units).map(Some)
    };
    unsafe { native_properties_abi::native_properties_value_release(result.value) };
    #[cfg(not(native_icu_date_core))]
    if result.code != 0 { return Err(Error::access(result.code)); }
    value
}

pub(super) fn initialize() -> Result<Locale, Error> {
    let tag = get("user.locale", Some(""))?.unwrap();
    if !tag.is_empty() {
        return Ok(super::parse_language_tag(&tag));
    }
    let language = get("user.language", Some("en"))?.unwrap();
    let region = get("user.region", None)?;
    let (script, country, variant) = match region {
        Some(region) => {
            let split = region.iter().position(|&c| c == 95);
            match split {
                Some(i) => (Vec::new(), copy(&region[..i])?, copy(&region[i + 1..])?),
                None => (Vec::new(), region, Vec::new()),
            }
        }
        None => (
            get("user.script", Some(""))?.unwrap(),
            get("user.country", Some(""))?.unwrap(),
            get("user.variant", Some(""))?.unwrap(),
        ),
    };
    let extensions = get("user.extensions", Some(""))?.unwrap();
    Locale::from_default_properties([language, script, country, variant], &extensions).map_err(
        |error| Error {
            code: 2,
            detail: error.substring_start,
            #[cfg(native_icu_date_core)]
            original: native_throwable_reference_sdk::string_index_out_of_bounds(
                error.substring_start).map_or_else(|e| e.into_original(), |e| e.into_original()),
        },
    )
}

// Android Locale.initDefault(Category) explicitly passes null extensions, unlike
// the commented upstream JDK path. Read each live property in argument order.
pub(super) fn category(category: u8, default: &Locale) -> Result<Locale, Error> {
    let suffix = match category {
        0 => "display",
        1 => "format",
        _ => unreachable!("Locale category contract"),
    };
    #[cfg(native_icu_date_core)]
    let mut fields = Vec::new();
    #[cfg(not(native_icu_date_core))]
    let mut fields = Vec::with_capacity(4);
    #[cfg(native_icu_date_core)]
    fields.try_reserve(4).map_err(|_| Error::access(5))?;
    for (name, fallback) in [
        ("language", default.language()),
        ("script", default.script()),
        ("country", default.country()),
        ("variant", default.variant()),
    ] {
        fields.push(match get(&format!("user.{name}.{suffix}"), None)? {
            Some(value) => value, None => copy(fallback)?,
        });
    }
    // The shared value constructor also preserves ja_JP_JP/th_TH_TH compatibility.
    Ok(
        Locale::from_default_properties(fields.try_into().unwrap(), &[])
            .expect("empty extensions have no substring operation"),
    )
}
