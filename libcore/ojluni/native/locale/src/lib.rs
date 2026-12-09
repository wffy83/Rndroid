// Copyright (c) 2010, 2020, Oracle and/or its affiliates. All rights reserved.
// Copyright (C) 2010, International Business Machines Corporation and others.
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
// Native translation of Locale.forLanguageTag/toLanguageTag, LanguageTag and the reached
// InternalLocaleBuilder/BaseLocale/LocaleExtensions branches in libcore/ojluni/src/main/java/.

//! Original libcore Locale value semantics, without Java class or builder compatibility objects.

#![deny(missing_docs)]
#![deny(warnings)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::collections::{BTreeMap, BTreeSet};

/// Parsed locale identity. Variant case is significant; ordinary extensions are canonicalized.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Locale {
    base: [Vec<u16>; 4],
    extensions: BTreeMap<char, String>,
}

/// Original immutable Locale extension fields, in LocaleExtensions key order.
pub enum ExtensionField<'a> {
    /// A non-Unicode extension's singleton and value.
    Other {
        /// Original lower-case extension singleton.
        key: char,
        /// Original canonical extension value (not a language tag).
        value: &'a str,
    },
    /// One Unicode locale attribute, before Unicode keyword fields.
    Attribute(&'a str),
    /// One Unicode locale key and type; an empty type is present, not missing.
    Keyword {
        /// Original lower-case, two-character Unicode locale key.
        key: &'a str,
        /// Original type, possibly empty or composed of several subtags.
        value: &'a str,
    },
}

#[derive(Clone, Debug, Default)]
struct TagLocale {
    language: String,
    script: String,
    region: String,
    variants: Vec<String>,
    extensions: BTreeMap<char, String>,
}

/// Uncaught bounds failure from InternalLocaleBuilder's first bare extension.
#[derive(Clone, Copy, Debug)]
pub struct DefaultPropertyError {
    /// Original substring start, retained across the Native owner boundary.
    pub substring_start: i32,
}

const LEGACY: &[(&str, &str)] = &[
    ("art-lojban", "jbo"),
    ("cel-gaulish", "xtg-x-cel-gaulish"),
    ("en-GB-oed", "en-GB-x-oed"),
    ("i-ami", "ami"),
    ("i-bnn", "bnn"),
    ("i-default", "en-x-i-default"),
    ("i-enochian", "und-x-i-enochian"),
    ("i-hak", "hak"),
    ("i-klingon", "tlh"),
    ("i-lux", "lb"),
    ("i-mingo", "see-x-i-mingo"),
    ("i-navajo", "nv"),
    ("i-pwn", "pwn"),
    ("i-tao", "tao"),
    ("i-tay", "tay"),
    ("i-tsu", "tsu"),
    ("no-bok", "nb"),
    ("no-nyn", "nn"),
    ("sgn-BE-FR", "sfb"),
    ("sgn-BE-NL", "vgt"),
    ("sgn-CH-DE", "sgg"),
    ("zh-guoyu", "cmn"),
    ("zh-hakka", "hak"),
    ("zh-min", "nan-x-zh-min"),
    ("zh-min-nan", "nan"),
    ("zh-xiang", "hsn"),
];

fn alpha(value: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_alphabetic())
}

fn alnum(value: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

fn variant(value: &str) -> bool {
    alnum(value, 5, 8) || (alnum(value, 4, 4) && value.as_bytes()[0].is_ascii_digit())
}

fn unicode_extension(parts: &[&str]) -> String {
    let mut attributes = BTreeSet::new();
    let mut keywords = BTreeMap::new();
    let mut index = 0;
    while index < parts.len() && parts[index].len() >= 3 {
        attributes.insert(parts[index].to_ascii_lowercase());
        index += 1;
    }
    while index < parts.len() {
        let key = parts[index].to_ascii_lowercase();
        index += 1;
        let start = index;
        while index < parts.len() && parts[index].len() != 2 {
            index += 1;
        }
        keywords
            .entry(key)
            .or_insert_with(|| parts[start..index].join("-").to_ascii_lowercase());
    }
    let mut result = attributes.into_iter().collect::<Vec<_>>();
    for (key, value) in keywords {
        result.push(key);
        if !value.is_empty() {
            result.push(value);
        }
    }
    result.join("-")
}

fn default_extensions(input: &[u16]) -> Result<BTreeMap<char, String>, DefaultPropertyError> {
    if input.is_empty() {
        return Ok(BTreeMap::new());
    }
    // LocaleUtils/LanguageTag accept ASCII only. Lossy conversion cannot make an invalid
    // code unit into a valid subtag; the original LocaleSyntaxException is ignored as a whole.
    let text = String::from_utf16_lossy(input).replace('_', "-");
    let parts: Vec<_> = text.split('-').collect();
    let mut i = 0;
    let mut bare_first = false;
    while i < parts.len() && alpha(parts[i], 1, 1) && !parts[i].eq_ignore_ascii_case("x") {
        let start = i;
        i += 1;
        let content = i;
        while i < parts.len() && alnum(parts[i], 2, 8) {
            i += 1;
        }
        if i == content {
            // Original parsed=0 / parsed<start allows a bare FIRST extension through,
            // then setExtensions substring(2) throws (not the caught LocaleSyntaxException).
            if start == 0 {
                bare_first = true;
            } else {
                return Ok(BTreeMap::new());
            }
        }
    }
    if i < parts.len() && parts[i].eq_ignore_ascii_case("x") {
        i += 1;
        let start = i;
        while i < parts.len() && alnum(parts[i], 1, 8) {
            i += 1;
        }
        if i == start {
            return Ok(BTreeMap::new());
        }
    }
    if i != parts.len() {
        return Ok(BTreeMap::new());
    }
    if bare_first {
        return Err(DefaultPropertyError { substring_start: 2 });
    }
    // Validation above is strict; reuse the original extension normalization and duplicate
    // handling below. Ignore extracted x-lvariant base variants, as getLocaleExtensions does.
    Ok(TagLocale::for_language_tag(&format!("und-{text}")).extensions)
}

impl Locale {
    /// Original non-null Locale(language, country, variant) constructor. There is no syntax
    /// validation or language-tag round trip; arbitrary UTF-16 variants remain unchanged.
    pub fn from_parts(language: &[u16], country: &[u16], variant: &[u16]) -> Self {
        Self::from_default_properties(
            [language.to_vec(), Vec::new(), country.to_vec(), variant.to_vec()], &[])
            .expect("empty Locale extensions cannot have a bare-extension bounds failure")
    }

    /// Transfers one original Locale Arc into this class's shared-runtime handle shape.
    /// Existing LocaleValue::from_owned adopts it; native_locale_value_destroy consumes it.
    /// This allocation contains no process default/category state and clones no Locale value.
    pub fn into_owned_handle(value: std::sync::Arc<Self>) -> *mut std::ffi::c_void {
        Box::into_raw(Box::new(value)).cast()
    }

    /// Compares the actual immutable Locale allocations, not their separately
    /// owned handle boxes or their equal field values.
    /// # Safety
    /// Both handles are nonnull original Locale loans from this same owner and
    /// remain live through the comparison. No object is retained or created.
    pub unsafe fn same_object_handles(left: *const std::ffi::c_void, right: *const std::ffi::c_void) -> bool {
        std::sync::Arc::ptr_eq(&*left.cast::<std::sync::Arc<Self>>(), &*right.cast::<std::sync::Arc<Self>>())
    }

    /// Original `Locale.hashCode`: BaseLocale's four UTF-16 String hashes, XOR the
    /// LocaleExtensions ID hash. The Java cached hash is only a performance cache.
    pub fn java_hash_code(&self) -> i32 {
        fn string_hash(units: impl IntoIterator<Item = u16>) -> i32 {
            units.into_iter().fold(0_i32, |hash, unit| {
                hash.wrapping_mul(31).wrapping_add(i32::from(unit))
            })
        }
        let mut hash = string_hash(self.base[0].iter().copied());
        for component in self.base.iter().skip(1) {
            hash = hash.wrapping_mul(31)
                .wrapping_add(string_hash(component.iter().copied()));
        }
        if !self.extensions.is_empty() {
            let mut id = String::new();
            // LocaleExtensions.toID writes private use after every other singleton.
            for (&key, value) in self.extensions.iter().filter(|(key, _)| **key != 'x')
                .chain(self.extensions.iter().filter(|(key, _)| **key == 'x')) {
                if !id.is_empty() { id.push('-'); }
                id.push(key);
                id.push('-');
                id.push_str(value);
            }
            hash ^= string_hash(id.encode_utf16());
        }
        hash
    }

    /// Original Locale.toString, distinct from the filtered BCP-47 toLanguageTag form.
    pub fn locale_string(&self) -> Vec<u16> {
        let [language, script, region, variant] = &self.base;
        let (l, s, r, v, e) = (!language.is_empty(), !script.is_empty(), !region.is_empty(),
            !variant.is_empty(), !self.extensions.is_empty());
        let mut result = language.clone();
        if r || (l && (v || s || e)) { result.push(95); result.extend(region); }
        if v && (l || r) { result.push(95); result.extend(variant); }
        if s && (l || r) { result.extend([95, 35]); result.extend(script); }
        if e && (l || r) {
            result.push(95);
            if !s { result.push(35); }
            // LocaleExtensions.toID puts private use last, even after y/z singletons.
            let mut first = true;
            for (&key, value) in self.extensions.iter().filter(|(key, _)| **key != 'x')
                .chain(self.extensions.iter().filter(|(key, _)| **key == 'x')) {
                if !first { result.push(45); }
                first = false;
                result.extend([key as u16, 45]);
                result.extend(value.encode_utf16());
            }
        }
        result
    }

    /// Original Locale.getLanguage: the BaseLocale language, including legacy iw/ji/in codes.
    pub fn language(&self) -> &[u16] {
        &self.base[0]
    }

    /// Original Locale.getScript reads BaseLocale without a language-tag round trip.
    pub fn script(&self) -> &[u16] {
        &self.base[1]
    }

    /// Visits getExtensionKeys/getExtension and the Unicode attributes/keys/types
    /// used by ULocale.forLocale. Decode this owner's canonical extension storage;
    /// do not parse a rendered locale tag, normalize again, or create another cache.
    /// False stops at the caller's first failed copy; no owner lock spans the visitor.
    pub fn visit_extensions(&self, mut visit: impl FnMut(ExtensionField<'_>) -> bool) -> bool {
        fn end(value: &str, start: usize) -> usize {
            value[start..].find('-').map_or(value.len(), |i| start + i)
        }
        for (&singleton, value) in &self.extensions {
            if singleton != 'u' {
                if !visit(ExtensionField::Other {
                    key: singleton,
                    value,
                }) {
                    return false;
                }
                continue;
            }
            // unicode_extension() stores sorted attributes followed by sorted
            // keys/types. All tokens are validated ASCII; two-character tokens
            // are keys, longer tokens are attributes or type subtags.
            let mut cursor = 0;
            while cursor < value.len() {
                let limit = end(value, cursor);
                if limit - cursor == 2 {
                    break;
                }
                if !visit(ExtensionField::Attribute(&value[cursor..limit])) {
                    return false;
                }
                cursor = (limit + 1).min(value.len());
            }
            while cursor < value.len() {
                let key_end = end(value, cursor);
                let key = &value[cursor..key_end];
                let type_start = (key_end + 1).min(value.len());
                cursor = type_start;
                let mut type_end = type_start;
                while cursor < value.len() {
                    let limit = end(value, cursor);
                    if limit - cursor == 2 {
                        break;
                    }
                    type_end = limit;
                    cursor = (limit + 1).min(value.len());
                }
                if !visit(ExtensionField::Keyword {
                    key,
                    value: &value[type_start..type_end],
                }) {
                    return false;
                }
            }
        }
        true
    }

    /// Original Locale.getCountry: BaseLocale region, not a rendered language-tag component.
    pub fn country(&self) -> &[u16] {
        &self.base[2]
    }

    /// Original BaseLocale variant spelling, with '_' separators and preserved case.
    pub fn variant(&self) -> &[u16] {
        &self.base[3]
    }

    /// Original BaseLocale normalization does not validate syntax or discard UTF-16 units.
    /// Error denotes the original first bare extension's substring bounds failure;
    /// LocaleSyntaxException in other malformed extension strings is ignored by initDefault.
    pub fn from_default_properties(
        mut base: [Vec<u16>; 4],
        extensions: &[u16],
    ) -> Result<Self, DefaultPropertyError> {
        let mut extensions = default_extensions(extensions)?;
        if extensions.is_empty() && base[1].is_empty() {
            let equal = |index: usize, value: &str| {
                base[index].len() == value.len()
                    && base[index].iter().zip(value.bytes()).all(|(&left, right)| {
                        if index == 3 {
                            left == u16::from(right)
                        } else {
                            left <= 127 && (left as u8).eq_ignore_ascii_case(&right)
                        }
                    })
            };
            if equal(0, "ja") && equal(2, "JP") && equal(3, "JP") {
                extensions.insert('u', "ca-japanese".to_owned());
            } else if equal(0, "th") && equal(2, "TH") && equal(3, "TH") {
                extensions.insert('u', "nu-thai".to_owned());
            }
        }
        fn lower(c: u16) -> u16 {
            if (65..=90).contains(&c) {
                c + 32
            } else {
                c
            }
        }
        fn upper(c: u16) -> u16 {
            if (97..=122).contains(&c) {
                c - 32
            } else {
                c
            }
        }
        for c in &mut base[0] {
            *c = lower(*c);
        }
        for (old, replacement) in [("he", "iw"), ("yi", "ji"), ("id", "in")] {
            if base[0].iter().copied().eq(old.encode_utf16()) {
                base[0] = replacement.to_utf16_vec();
            }
        }
        for (i, c) in base[1].iter_mut().enumerate() {
            *c = if i == 0 { upper(*c) } else { lower(*c) };
        }
        for c in &mut base[2] {
            *c = upper(*c);
        }
        Ok(Self { base, extensions })
    }

    /// Original forLanguageTag builds a BaseLocale without touching the process default.
    pub fn for_language_tag(input: &str) -> Self {
        let tag = TagLocale::for_language_tag(input);
        Self {
            base: [
                tag.language.to_utf16_vec(),
                tag.script.to_utf16_vec(),
                tag.region.to_utf16_vec(),
                tag.variants.join("_").to_utf16_vec(),
            ],
            extensions: tag.extensions,
        }
    }

    /// Original LanguageTag.parseLocale validates base components before rendering.
    pub fn to_language_tag(&self) -> String {
        let language = String::from_utf16_lossy(&self.base[0]);
        let script = String::from_utf16_lossy(&self.base[1]);
        let region = String::from_utf16_lossy(&self.base[2]);
        let variant = String::from_utf16_lossy(&self.base[3]);
        TagLocale {
            language: if alpha(&language, 2, 8) {
                language
            } else {
                String::new()
            },
            script: if alpha(&script, 4, 4) {
                script
            } else {
                String::new()
            },
            region: if alpha(&region, 2, 2)
                || (region.len() == 3 && region.bytes().all(|c| c.is_ascii_digit()))
            {
                region
            } else {
                String::new()
            },
            variants: if variant.is_empty() {
                Vec::new()
            } else {
                variant.split('_').map(str::to_owned).collect()
            },
            extensions: self.extensions.clone(),
        }
        .to_language_tag()
    }
}

impl TagLocale {
    /// Applies the original permissive parser: invalid suffixes are truncated, not rejected.
    pub fn for_language_tag(input: &str) -> Self {
        let input = LEGACY
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(input))
            .map(|(_, value)| *value)
            .unwrap_or(input);
        let parts = input.split('-').collect::<Vec<_>>();
        let mut result = Self::default();
        let mut index = 0;
        let mut incomplete_extension = false;
        if alpha(parts[0], 2, 8) {
            // InternalLocaleBuilder compares the original spelling to "und" before BaseLocale
            // normalization; do not make that particular comparison case-insensitive.
            let mut language = if parts[0] == "und" { "" } else { parts[0] };
            index += 1;
            let mut extlangs = 0;
            while index < parts.len() && extlangs < 3 && alpha(parts[index], 3, 3) {
                if extlangs == 0 {
                    language = parts[index];
                }
                index += 1;
                extlangs += 1;
            }
            result.language = match language.to_ascii_lowercase().as_str() {
                "he" => "iw".to_owned(),
                "yi" => "ji".to_owned(),
                "id" => "in".to_owned(),
                _ => language.to_ascii_lowercase(),
            };
            if index < parts.len() && alpha(parts[index], 4, 4) {
                let script = parts[index].to_ascii_lowercase();
                result.script = script[..1].to_ascii_uppercase() + &script[1..];
                index += 1;
            }
            if index < parts.len()
                && (alpha(parts[index], 2, 2)
                    || (parts[index].len() == 3
                        && parts[index].bytes().all(|byte| byte.is_ascii_digit())))
            {
                result.region = parts[index].to_ascii_uppercase();
                index += 1;
            }
            while index < parts.len() && variant(parts[index]) {
                result.variants.push(parts[index].to_owned());
                index += 1;
            }
            // API 34's actual isExtensionSingleton uses ALPHA, despite its DIGIT BNF comment.
            while index < parts.len()
                && alpha(parts[index], 1, 1)
                && !parts[index].eq_ignore_ascii_case("x")
            {
                let key = parts[index].as_bytes()[0].to_ascii_lowercase() as char;
                index += 1;
                let start = index;
                while index < parts.len() && alnum(parts[index], 2, 8) {
                    index += 1;
                }
                if index == start {
                    incomplete_extension = true;
                    break;
                }
                result.extensions.entry(key).or_insert_with(|| {
                    if key == 'u' {
                        unicode_extension(&parts[start..index])
                    } else {
                        parts[start..index].join("-").to_ascii_lowercase()
                    }
                });
            }
        }
        if !incomplete_extension && index < parts.len() && parts[index].eq_ignore_ascii_case("x") {
            index += 1;
            let start = index;
            while index < parts.len() && alnum(parts[index], 1, 8) {
                index += 1;
            }
            if index > start {
                let private = &parts[start..index];
                let variant_start = private
                    .iter()
                    .position(|part| part.eq_ignore_ascii_case("lvariant"))
                    .filter(|position| position + 1 < private.len());
                let prefix = if let Some(position) = variant_start {
                    result.variants.extend(
                        private[position + 1..]
                            .iter()
                            .map(|part| (*part).to_owned()),
                    );
                    &private[..position]
                } else {
                    private
                };
                if !prefix.is_empty() {
                    result
                        .extensions
                        .insert('x', prefix.join("-").to_ascii_lowercase());
                }
            }
        }
        if result.extensions.is_empty() && result.script.is_empty() {
            if result.language == "ja" && result.region == "JP" && result.variants == ["JP"] {
                result.extensions.insert('u', "ca-japanese".to_owned());
            } else if result.language == "th" && result.region == "TH" && result.variants == ["TH"]
            {
                result.extensions.insert('u', "nu-thai".to_owned());
            }
        }
        result
    }

    /// Serializes using Locale.toLanguageTag semantics, including case-preserving legacy variants.
    pub fn to_language_tag(&self) -> String {
        let norwegian = self.language == "no" && self.region == "NO" && self.variants == ["NY"];
        let language = if norwegian {
            "nn"
        } else {
            match self.language.as_str() {
                "iw" => "he",
                "ji" => "yi",
                "in" => "id",
                other => other,
            }
        };
        let mut suffix = Vec::new();
        if !self.script.is_empty() {
            suffix.push(self.script.clone());
        }
        if !self.region.is_empty() {
            suffix.push(self.region.clone());
        }
        let variants = if norwegian {
            &[][..]
        } else {
            self.variants.as_slice()
        };
        let valid_count = variants.iter().take_while(|part| variant(part)).count();
        suffix.extend(variants[..valid_count].iter().cloned());
        for (key, value) in &self.extensions {
            if *key != 'x' {
                suffix.push(format!("{key}-{value}"));
            }
        }
        let mut private = self.extensions.get(&'x').cloned();
        let legacy = variants[valid_count..]
            .iter()
            .take_while(|part| alnum(part, 1, 8))
            .cloned()
            .collect::<Vec<_>>();
        if !legacy.is_empty() {
            let tail = format!("lvariant-{}", legacy.join("-"));
            private = Some(match private {
                Some(prefix) => format!("{prefix}-{tail}"),
                None => tail,
            });
        }
        let mut output = Vec::new();
        if !language.is_empty() {
            output.push(language.to_owned());
        } else if !suffix.is_empty() || private.is_none() {
            output.push("und".to_owned());
        }
        output.extend(suffix);
        if let Some(private) = private {
            output.push(format!("x-{private}"));
        }
        output.join("-")
    }
}
