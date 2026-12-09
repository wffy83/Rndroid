// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/FontListParser.java
// Copyright (C) 2014 The Android Open Source Project

//! Original FontListParser/FontCustomizationParser preinstalled configuration path.
//! Updated-font substitution is deliberately not part of this startup-only receiver.
#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

#[cfg(not(native_framework_libcore))]
extern crate self as native_font_list_parser;
#[cfg(not(native_framework_libcore))]
extern crate native_xml;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod failure;
pub use failure::Failure;
use native_file_path_client::{FilePath, OperationError};
use crate::native_font_config::{Alias, Axis, Font, FontConfig, FontFamily, NamedFamilyList};
use native_handler_runtime::CallbackFailure;
use crate::native_xml::{Element, Event, FileInputStream, ResolvedReader};
use std::sync::Arc;

type Result<T> = std::result::Result<T, Failure>;

fn illegal(message: &str) -> Failure {
    Failure::uncaught(native_throwable_sdk::illegal_argument_message(
        Some(&message.to_utf16_vec())))
}
fn unpaired(message: &str) -> Failure {
    Failure::uncaught(CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Unsupported, message.to_owned())))
}
fn parser_error(message: &str) -> Failure { Failure::io(crate::native_xml::xml_parser_exception(message)) }

fn next(parser: &mut ResolvedReader) -> Result<Event> {
    parser.next_event().map_err(Failure::io)
}

// FontListParser requires a start tag after nextTag, not a search for any later familyset.
fn first_tag(parser: &mut ResolvedReader, name: &str) -> Result<()> {
    loop {
        match next(parser)? {
            Event::Start(element) if element.name == name => return Ok(()),
            Event::Text(text) if text.chars().all(|c| matches!(c, ' ' | '\n' | '\r' | '\t')) => {},
            _ => return Err(parser_error(&format!("Expected {name} start tag"))),
        }
    }
}

fn skip(parser: &mut ResolvedReader) -> Result<()> {
    let mut depth = 1usize;
    while depth != 0 {
        match next(parser)? {
            Event::Start(_) => depth += 1,
            Event::End { .. } => depth -= 1,
            Event::EndDocument => return Ok(()),
            _ => {},
        }
    }
    Ok(())
}

fn integer(value: Option<String>, default: i32) -> Result<i32> {
    let Some(value) = value else { return Ok(default); };
    native_decimal_parse::i32_from_utf16(&value.to_utf16_vec())
        .ok_or_else(|| Failure::uncaught(native_throwable_sdk::number_format_message(
            Some(&format!("For input string: \"{value}\"").to_utf16_vec()))))
}

fn forbidden(element: &Element, attributes: &[&str]) -> Result<()> {
    for name in attributes {
        if element.string(name).is_some() {
            return Err(illegal(&format!("{name} cannot be used in FontFamily inside  \
                family or family-list with name attribute.")));
        }
    }
    Ok(())
}

fn axis(element: &Element, parser: &mut ResolvedReader) -> Result<Axis> {
    let tag = element.string("tag");
    let value = element.string("stylevalue");
    // Original readAxis consumes the empty element before parseFloat or tag validation.
    skip(parser)?;
    let value = value.ok_or_else(|| Failure::uncaught(
        native_throwable_sdk::null_pointer_message(None)))?;
    let value = native_float_client::parse(&value).map_err(|error| Failure::uncaught(
        native_throwable_sdk::number_format_message(
            Some(&error.to_string().to_utf16_vec()))))?;
    let units = tag.as_deref().unwrap_or_default().as_bytes();
    if units.len() != 4 || !units.iter().all(|unit| (0x20..=0x7e).contains(unit)) {
        return Err(illegal(&format!("Illegal tag pattern: {}", tag.as_deref().unwrap_or("null"))));
    }
    Ok(Axis { tag: u32::from_be_bytes([units[0], units[1], units[2], units[3]]), value })
}

fn font(element: &Element, parser: &mut ResolvedReader, directory: &str) -> Result<Option<Font>> {
    // Original integer parse order precedes any body/name/File access.
    let ttc_index = integer(element.string("index"), 0)?;
    let weight = integer(element.string("weight"), 400)?;
    let italic = element.string("style").as_deref() == Some("italic");
    let fallback_for = element.string("fallbackFor");
    let postscript_name = element.utf16("postScriptName");
    let mut filename = String::new();
    let mut axes = Vec::new();
    loop {
        match next(parser)? {
            Event::End { .. } | Event::EndDocument => break,
            Event::Text(text) => filename.push_str(&text),
            Event::Start(element) if element.name == "axis" => axes.push(axis(&element, parser)?),
            Event::Start(_) => skip(parser)?,
        }
    }
    let filename = filename.trim_matches(|c| matches!(c, ' ' | '\n' | '\r' | '\t'));
    let postscript_name = match postscript_name {
        Some(name) => name,
        None => {
            let units: Vec<u16> = filename.to_utf16_vec();
            if units.len() < 4 {
                // Original String.substring's exact StringIndexOutOfBounds producer is not
                // available here; do not turn it into caught XML/I/O or a fake font name.
                return Err(unpaired("FontListParser short filename String.substring is not paired"));
            }
            units[..units.len() - 4].to_vec()
        },
    };
    let path: Vec<u16> = format!("{directory}{filename}").to_utf16_vec();
    let file = FilePath::new(Some(&path))
        .map_err(|error| Failure::io(OperationError::from(error).into_io()))?;
    // Preinstalled parsing has allowNonExistingFile=false. FontStyle validates after this.
    if !file.is_file().map_err(|error| Failure::io(OperationError::from(error).into_io()))? {
        return Ok(None);
    }
    if !(1..=1000).contains(&weight) { return Err(illegal("weight value must be [1, 1000]")); }
    Ok(Some(Font { file, postscript_name, weight, italic, ttc_index, axes, fallback_for }))
}

fn family(element: &Element, parser: &mut ResolvedReader, directory: &str)
    -> Result<Option<Arc<FontFamily>>> {
    // lang uses namespace="" rather than KXml's namespace-null any-namespace lookup.
    let language = element.attributes.iter().rev()
        .find(|attribute| attribute.name == "lang" && attribute.namespace.is_none())
        .and_then(|attribute| attribute.value.as_string());
    let variant = element.string("variant");
    let ignore = element.string("ignore");
    let mut fonts = Vec::new();
    loop {
        match next(parser)? {
            Event::End { .. } | Event::EndDocument => break,
            Event::Start(element) if element.name == "font" => {
                if let Some(font) = font(&element, parser, directory)? { fonts.push(font); }
            },
            Event::Start(_) => skip(parser)?,
            Event::Text(_) => {},
        }
    }
    let variant = match variant.as_deref() { Some("compact") => 1, Some("elegant") => 2, _ => 0 };
    if matches!(ignore.as_deref(), Some("true" | "1")) || fonts.is_empty() { return Ok(None); }
    Ok(Some(Arc::new(FontFamily { fonts,
        locales: native_locale_list_client::LocaleList::for_language_tags(language.as_deref())
            .map_err(Failure::uncaught)?, variant })))
}

fn named_family(element: &Element, parser: &mut ResolvedReader, directory: &str)
    -> Result<Option<NamedFamilyList>> {
    let name = element.string("name");
    forbidden(element, &["lang", "variant", "ignore"])?;
    Ok(family(element, parser, directory)?.map(|family| NamedFamilyList { name, families: vec![family] }))
}

fn named_list(element: &Element, parser: &mut ResolvedReader, directory: &str)
    -> Result<Option<NamedFamilyList>> {
    let name = element.string("name");
    let mut families = Vec::new();
    loop {
        match next(parser)? {
            Event::End { .. } | Event::EndDocument => break,
            Event::Start(element) if element.name == "family" => {
                forbidden(&element, &["name", "lang", "variant", "ignore"])?;
                if let Some(family) = family(&element, parser, directory)? { families.push(family); }
            },
            Event::Start(_) => skip(parser)?,
            Event::Text(_) => {},
        }
    }
    Ok((!families.is_empty()).then_some(NamedFamilyList { name, families }))
}

fn alias(element: &Element, parser: &mut ResolvedReader) -> Result<Alias> {
    let name = element.string("name");
    let original = element.string("to");
    let weight = integer(element.string("weight"), 400)?;
    skip(parser)?;
    Ok(Alias { name, original, weight })
}

#[derive(Default)]
struct Customization { families: Vec<NamedFamilyList>, aliases: Vec<Alias> }

// FontCustomizationParser's HashMap uses String.hashCode's spread and bucket iteration,
// not Rust randomized hashing or input order. Treeified collision bins remain explicit.
fn hash(value: &str) -> u32 {
    let java = value.encode_utf16().fold(0u32, |value, unit| value.wrapping_mul(31).wrapping_add(u32::from(unit)));
    java ^ (java >> 16)
}
fn customization(parser: &mut ResolvedReader, directory: &str) -> Result<Customization> {
    first_tag(parser, "fonts-modification")?;
    let mut result = Customization::default();
    loop {
        let element = match next(parser)? {
            Event::End { .. } => break,
            Event::Start(element) => element,
            Event::EndDocument => return Err(parser_error("Unexpected end of font customization")),
            Event::Text(_) => continue,
        };
        let family = match element.name.as_str() {
            "family" | "family-list" => {
                let kind = element.string("customizationType")
                    .ok_or_else(|| illegal("customizationType must be specified"))?;
                if kind != "new-named-family" { return Err(illegal(&format!("Unknown customizationType={kind}"))); }
                if element.name == "family" { named_family(&element, parser, directory)? }
                else { named_list(&element, parser, directory)? }
            },
            "alias" => { result.aliases.push(alias(&element, parser)?); None },
            _ => { skip(parser)?; None },
        };
        if let Some(family) = family { result.families.push(family); }
    }
    // Original validateAndTransformToResult runs after the full XML parse.
    for (index, family) in result.families.iter().enumerate() {
        let name = family.name.as_deref().ok_or_else(|| illegal(
            "new-named-family requires name attribute or new-default-fallback-familyrequires fallackTarget attribute"))?;
        if result.families[..index].iter().any(|family| family.name.as_deref() == Some(name)) {
            return Err(illegal("new-named-family requires unique name attribute"));
        }
    }
    let mut capacity = 16usize;
    while result.families.len() > capacity * 3 / 4 { capacity *= 2; }
    let mut bins = vec![0usize; capacity];
    for family in &result.families {
        let bin = hash(family.name.as_deref().expect("validated OEM family")) as usize & (capacity - 1);
        bins[bin] += 1;
        if bins[bin] >= 8 { return Err(unpaired("FontCustomizationParser HashMap treeified collision bin is not paired")); }
    }
    result.families.sort_by_key(|family| hash(family.name.as_deref().expect("validated OEM family")) as usize & (capacity - 1));
    Ok(result)
}

fn system(parser: &mut ResolvedReader, directory: &str, mut customization: Customization)
    -> Result<FontConfig> {
    first_tag(parser, "familyset")?;
    let defaults = FontConfig::default();
    let mut config = FontConfig {
        aliases: std::mem::take(&mut customization.aliases),
        ..defaults
    };
    let mut first_family = true;
    loop {
        let element = match next(parser)? {
            Event::End { .. } | Event::EndDocument => break,
            Event::Start(element) => element,
            Event::Text(_) => continue,
        };
        match element.name.as_str() {
            "family" if element.string("name").is_none() => {
                let Some(family) = family(&element, parser, directory)? else { continue; };
                config.families.push(family);
                first_family = false;
            },
            "family" | "family-list" => {
                let family = if element.name == "family" { named_family(&element, parser, directory)? }
                    else { named_list(&element, parser, directory)? };
                let Some(family) = family else { continue; };
                if first_family { config.families.extend(family.families.iter().cloned()); }
                if !customization.families.iter().any(|oem| oem.name == family.name) {
                    config.named_families.push(family);
                }
                first_family = false;
            },
            "alias" => config.aliases.push(alias(&element, parser)?),
            _ => skip(parser)?,
        }
    }
    config.named_families.extend(customization.families);
    config.aliases.retain(|alias| config.named_families.iter()
        .any(|family| family.name.is_some() && family.name == alias.original));
    Ok(config)
}

// Caller owns close, including suppression when both parse and close fail. The parser only
// retains the same FIS, and is destroyed before close, without closing/reopening that object.
fn with_file<T>(path: &str, body: impl FnOnce(&mut ResolvedReader) -> Result<T>) -> Result<T> {
    let input = FileInputStream::open(&path.to_utf16_vec())
        .map_err(|error| Failure::io(error.into_io()))?;
    let parsed = (|| {
        let mut parser = ResolvedReader::from_xml_stream(&input).map_err(Failure::io)?;
        body(&mut parser)
    })();
    let closed = input.close().map_err(|error| Failure::io(error.into_io()));
    match (parsed, closed) {
        (Ok(value), Ok(())) => Ok(value),
        (Ok(_), Err(close)) => Err(close),
        (Err(primary), Ok(())) => Err(primary),
        (Err(primary), Err(close)) => {
            let readout = native_throwable_sdk::borrowed_readout(&primary.callback)
                .ok_or_else(|| unpaired("FontListParser primary Throwable readout is unavailable"))?;
            let cause = native_throwable_sdk::retained_cause(&close.callback)
                .ok_or_else(|| unpaired("FontListParser close Throwable readout is unavailable"))?;
            unsafe { native_throwable_sdk::add_suppressed(readout, cause) }.map_err(Failure::uncaught)?;
            Err(primary)
        },
    }
}

/// Original preinstalled FontListParser.parse: OEM IOException alone is ignored; XML and
/// runtime failures escape. The caller SystemFonts keeps its own two original checked catches.
pub fn parse_preinstalled() -> Result<FontConfig> {
    let customization = match with_file("/product/etc/fonts_customization.xml", |parser|
        customization(parser, "/product/fonts/")) {
        Ok(customization) => customization,
        Err(error) if error.caught_io => Customization::default(),
        Err(error) => return Err(error),
    };
    with_file("/system/etc/fonts.xml", |parser| system(parser, "/system/fonts/", customization))
}
