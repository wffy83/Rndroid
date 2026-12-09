// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! ICU LanguageTag.parse -> InternalLocaleBuilder -> BaseLocale/LocaleExtensions.
//! Not the libcore parser: ICU sorts/deduplicates variants, accepts legacy tag
//! prefixes, and Unicode keys require an alphabetic second character.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

pub(super) struct Tag {
    pub base: Vec<u16>,
    pub has_variant: bool,
    pub extensions: BTreeMap<u8, String>,
    pub attributes: BTreeSet<String>,
    pub keywords: BTreeMap<String, String>,
}

const LEGACY: &[(&str, &str)] = &[
    ("art-lojban", "jbo"),
    ("cel-gaulish", "xtg"),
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

fn ascii(c: u16) -> Option<u8> {
    u8::try_from(c).ok().filter(u8::is_ascii)
}
fn alpha(c: &u16) -> bool {
    ascii(*c).map_or(false, |c| c.is_ascii_alphabetic())
}
fn digit(c: &u16) -> bool {
    ascii(*c).map_or(false, |c| c.is_ascii_digit())
}
fn alnum(c: &u16) -> bool {
    alpha(c) || digit(c)
}
fn equal(value: &[u16], text: &str) -> bool {
    value.len() == text.len()
        && value
            .iter()
            .zip(text.bytes())
            .all(|(a, b)| ascii(*a).map_or(false, |a| a.eq_ignore_ascii_case(&b)))
}
fn text(value: &[u16]) -> String {
    // Only already-validated ASCII tokens reach BaseLocale/LocaleExtensions.
    value.iter().map(|c| char::from(*c as u8)).collect()
}
fn legacy(input: &[u16]) -> Cow<'_, [u16]> {
    let find = |prefix: &[u16]| LEGACY.iter().find(|(key, _)| equal(prefix, key));
    if let Some((_, replacement)) = find(input) {
        return Cow::Owned(replacement.to_utf16_vec());
    }
    // Original scan starts searching for '-' at index 3, then tries successively
    // longer prefixes. A legacy prefix may itself add a private-use sequence.
    for end in 3..input.len() {
        if input[end] == 45 {
            if let Some((_, replacement)) = find(&input[..end]) {
                let mut mapped: Vec<u16> = replacement.to_utf16_vec();
                mapped.extend_from_slice(&input[end..]);
                return Cow::Owned(mapped);
            }
        }
    }
    Cow::Borrowed(input)
}
fn unicode(value: &str) -> (BTreeSet<String>, BTreeMap<String, String>) {
    let tokens: Vec<&str> = value.split('-').collect();
    let mut at = 0;
    let mut attributes = BTreeSet::new();
    while at < tokens.len() && tokens[at].len() >= 3 {
        attributes.insert(tokens[at].to_owned());
        at += 1;
    }
    let is_key = |s: &str| s.len() == 2 && s.as_bytes()[1].is_ascii_alphabetic();
    let mut keywords = BTreeMap::new();
    while at < tokens.len() {
        if !is_key(tokens[at]) {
            at += 1;
            continue;
        }
        let key = tokens[at];
        at += 1;
        let start = at;
        while at < tokens.len() && !is_key(tokens[at]) {
            at += 1;
        }
        keywords
            .entry(key.to_owned())
            .or_insert_with(|| tokens[start..at].join("-"));
    }
    (attributes, keywords)
}

/// The non-throwing forLanguageTag parse keeps the valid prefix, including when
/// an incomplete extension prevents parsing private use. No Java Builder API is
/// introduced; these are only the original internal operations of this caller.
pub(super) fn parse(input: &[u16]) -> Tag {
    let input = legacy(input);
    let tokens: Vec<&[u16]> = input.split(|c| *c == 45).collect();
    let mut at = 0;
    let current = |at: usize| tokens.get(at).copied().unwrap_or(&[]);
    let mut language = String::new();
    let mut has_extlang = false;
    let mut script = String::new();
    let mut region = String::new();
    let mut variants = BTreeSet::new();
    let mut extensions = BTreeMap::new();
    let mut incomplete = false;
    let part = current(at);
    if (2..=8).contains(&part.len()) && part.iter().all(alpha) {
        language = text(part);
        at += 1;
        if part.len() <= 3 {
            for i in 0..3 {
                let part = current(at);
                if part.len() != 3 || !part.iter().all(alpha) {
                    break;
                }
                if i == 0 {
                    language = text(part);
                    has_extlang = true;
                }
                at += 1;
            }
        }
        let part = current(at);
        if part.len() == 4 && part.iter().all(alpha) {
            script = text(part).to_ascii_lowercase();
            script[..1].make_ascii_uppercase();
            at += 1;
        }
        let part = current(at);
        if (part.len() == 2 && part.iter().all(alpha))
            || (part.len() == 3 && part.iter().all(digit))
        {
            region = text(part).to_ascii_uppercase();
            at += 1;
        }
        loop {
            let part = current(at);
            if !((5..=8).contains(&part.len()) || (part.len() == 4 && digit(&part[0])))
                || !part.iter().all(alnum)
            {
                break;
            }
            variants.insert(text(part).to_ascii_uppercase());
            at += 1;
        }
        loop {
            let part = current(at);
            if part.len() != 1 || !alnum(&part[0]) || equal(part, "x") {
                break;
            }
            let key = (part[0] as u8).to_ascii_lowercase();
            at += 1;
            let start = at;
            while (2..=8).contains(&current(at).len()) && current(at).iter().all(alnum) {
                at += 1;
            }
            if at == start {
                incomplete = true;
                break;
            }
            extensions.entry(key).or_insert_with(|| {
                tokens[start..at]
                    .iter()
                    .map(|v| text(v).to_ascii_lowercase())
                    .collect::<Vec<_>>()
                    .join("-")
            });
        }
    }
    if !incomplete && equal(current(at), "x") {
        at += 1;
        let start = at;
        while (1..=8).contains(&current(at).len()) && current(at).iter().all(alnum) {
            at += 1;
        }
        if at > start {
            extensions.insert(
                b'x',
                tokens[start..at]
                    .iter()
                    .map(|v| text(v).to_ascii_lowercase())
                    .collect::<Vec<_>>()
                    .join("-"),
            );
        }
    }
    // ICU BaseLocale uses modern language codes and upper-case variant text.
    if !has_extlang && language == "und" {
        language.clear();
    }
    language.make_ascii_lowercase();
    let mut variant = variants.into_iter().collect::<Vec<_>>().join("_");
    if let Some(private) = extensions.get(&b'x') {
        let tokens: Vec<&str> = private.split('-').collect();
        if let Some(prefix) = tokens.iter().position(|token| *token == "lvariant") {
            if prefix + 1 < tokens.len() {
                if !variant.is_empty() {
                    variant.push('_');
                }
                variant.push_str(&tokens[prefix + 1..].join("_").to_ascii_uppercase());
                let remaining = tokens[..prefix].join("-");
                if remaining.is_empty() {
                    extensions.remove(&b'x');
                } else {
                    extensions.insert(b'x', remaining);
                }
            }
        }
    }
    let mut base = language;
    for field in [&script, &region] {
        if !field.is_empty() {
            base.push('_');
            base.push_str(field);
        }
    }
    if !variant.is_empty() {
        if region.is_empty() {
            base.push('_');
        }
        base.push('_');
        base.push_str(&variant);
    }
    let (attributes, keywords) = extensions
        .remove(&b'u')
        .map(|v| unicode(&v))
        .unwrap_or_default();
    Tag {
        base: base.to_utf16_vec(),
        has_variant: !variant.is_empty(),
        extensions,
        attributes,
        keywords,
    }
}
