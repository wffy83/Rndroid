// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/FontConfig.java
// Copyright (C) 2017 The Android Open Source Project

//! Immutable android.text.FontConfig values used by the original system-font bootstrap.
#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_font_config;

use native_file_path_client::FilePath;
use native_locale_list_client::LocaleList;
use std::sync::Arc;

/// One original FontVariationAxis, after tag and Float.parseFloat validation.
#[derive(Clone, Copy)]
pub struct Axis {
    /// Original four printable ASCII code units, packed in OpenType order.
    pub tag: u32,
    /// Original floating-point style value, not a parsed Skia default.
    pub value: f32,
}

/// FontConfig.Font's preinstalled-font fields. No updated-font substitution occurs here.
pub struct Font {
    /// Same original File selected by the parser's File.isFile filter.
    pub file: FilePath,
    /// Original PostScript name, explicit or derived from the filename.
    pub postscript_name: Vec<u16>,
    /// Validated FontStyle weight in the original inclusive range 1..=1000.
    pub weight: i32,
    /// Original FontStyle slant, false for upright and true for italic.
    pub italic: bool,
    /// Original signed collection index; the parser does not clamp it.
    pub ttc_index: i32,
    /// Same ordered XML axes, before the SystemFonts variation-settings round trip.
    pub axes: Vec<Axis>,
    /// Nullable original fallbackFor family name.
    pub fallback_for: Option<String>,
}

/// Same FontConfig.FontFamily allocation shared by the named and fallback lists.
pub struct FontFamily {
    /// Original XML font order, including its weight/style tie-break ordering.
    pub fonts: Vec<Font>,
    /// Original LocaleList.forLanguageTags value; never process-default locales.
    pub locales: LocaleList,
    /// Original VARIANT_DEFAULT=0, COMPACT=1 or ELEGANT=2.
    pub variant: i32,
}

/// A named family-list, including the original nullable name for malformed input.
pub struct NamedFamilyList {
    /// Original name attribute; OEM validation requires this to be non-null.
    pub name: Option<String>,
    /// Same family allocations, not copies of the first default fallback family.
    pub families: Vec<Arc<FontFamily>>,
}

/// Original alias entry, kept in parse order until Typeface resolves it.
pub struct Alias {
    /// Nullable name attribute; no component-name or font-name substitution.
    pub name: Option<String>,
    /// Nullable original target family name.
    pub original: Option<String>,
    /// Original parsed weight, with missing attribute defaulting to 400.
    pub weight: i32,
}

/// Original preinstalled FontConfig result, including legitimate empty parse fallback.
#[derive(Default)]
pub struct FontConfig {
    /// Original unnamed fallback families and the same first named family allocation.
    pub families: Vec<Arc<FontFamily>>,
    /// Only aliases whose original target exists in the completed named-family list.
    pub aliases: Vec<Alias>,
    /// Original system order followed by the OEM HashMap values order.
    pub named_families: Vec<NamedFamilyList>,
    /// Original getSystemPreinstalledFontConfig lastModifiedDate, always zero.
    pub last_modified_date: i64,
    /// Original getSystemPreinstalledFontConfig configVersion, always zero.
    pub config_version: i32,
}
