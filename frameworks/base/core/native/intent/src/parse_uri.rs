// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/Intent.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Intent.parseUri over the same Intent fields, with Java String units,
//! the original Uri object and the original mutable Bundle retained by the owner.
#[cfg(native_framework_libcore)]
use crate::native_integer;
#[cfg(not(native_framework_libcore))]
use native_integer_client as native_integer;
#[cfg(native_framework_libcore)]
use crate::native_long_sdk_owner as native_long_sdk;
#[cfg(native_framework_libcore)]
use crate::{
    native_byte_parse_owner::parse_byte,
    native_core_oj::native_float_parse_sdk_owner::{parse_double, parse_float},
    native_short_parse_owner::parse_short,
};
#[cfg(not(native_framework_libcore))]
use crate::{
    native_byte_parse_client::parse_byte,
    native_float_parse_client::{parse_double, parse_float},
    native_short_parse_client::parse_short,
};

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_intent::{component_reference::ComponentReference,ComponentName, Intent, ParcelledIntent};
use crate::native_bundle::OriginalScalarValue;
use crate::native_bundle_object::BundleReference;
use native_handler_runtime::CallbackFailure;
use native_throwable_sdk::CatchMembership;
use crate::native_uri::Uri;
use std::sync::Arc;

/// The original Intent object for lossless Android API String inputs. The
/// default scalar specialization remains the existing resolver's projection;
/// this specialization retains its actual Uri, ComponentName and Bundle objects.
pub type Utf16Intent = ParcelledIntent<Vec<u16>, BundleReference, Arc<Uri>,
    ComponentReference, Utf16Categories>;

/// Intent's actual nullable mCategories. The sole nonnull collection remains
/// the shared original ArraySet; null is not collapsed into an allocated empty
/// set when the selected caller asks getCategories before another getter.
#[derive(Clone,Debug,Default,Eq,PartialEq)]
pub struct Utf16Categories(Option<crate::native_array_set::Utf16StringSet>);
#[path="sdk_copy_categories.rs"] mod copy_categories;
impl Utf16Categories {
    /// Original addCategory allocates mCategories before String.intern can fail.
    pub fn ensure_allocated(&mut self){
        self.0.get_or_insert_with(crate::native_array_set::Utf16StringSet::new);
    }
    /// Original lazily allocated ArraySet.add.
    pub fn add(&mut self,value:Vec<u16>)->bool{
        self.0.get_or_insert_with(crate::native_array_set::Utf16StringSet::new).add(value)
    }
    /// Same add with the original failure carrier for Android API/caller paths.
    pub fn try_add(&mut self,value:Vec<u16>)->Result<bool,CallbackFailure>{
        self.0.get_or_insert_with(crate::native_array_set::Utf16StringSet::new).try_add(value)
    }
    /// Original nullable field presence, not the set's element count.
    pub fn is_present(&self)->bool{self.0.is_some()}
    /// Same ArraySet membership; a null field has no categories.
    pub fn contains(&self,value:&[u16])->bool{self.0.as_ref().map_or(false,|set|set.contains(value))}
    /// Same signed-hash/collision iteration order whenever nonnull.
    pub fn iter(&self)->impl Iterator<Item=&[u16]>{self.0.iter().flat_map(|set|set.iter())}
    /// Null and empty both contain zero entries in the original Parcel layout.
    pub fn len(&self)->usize{self.0.as_ref().map_or(0,|set|set.len())}
    /// Whether this nullable field contains no entries.
    pub fn is_empty(&self)->bool{self.len()==0}
}

enum ParseFailure { Original(CallbackFailure), Index }
impl From<CallbackFailure> for ParseFailure {
    fn from(cause: CallbackFailure) -> Self { Self::Original(cause) }
}
type Parsed<T> = Result<T, ParseFailure>;
fn text(value: &str) -> Vec<u16> { value.to_utf16_vec() }
fn starts(value: &[u16], offset: i32, prefix: &str) -> bool {
    usize::try_from(offset).ok().and_then(|offset| value.get(offset..))
        .map_or(false, |tail| tail.len() >= prefix.len()
            && tail.iter().copied().take(prefix.len()).eq(prefix.bytes().map(u16::from)))
}
fn find(value: &[u16], unit: u8, offset: i32) -> i32 {
    let offset = offset.max(0) as usize;
    value.get(offset..).and_then(|tail| tail.iter().position(|value| *value == u16::from(unit)))
        .map_or(-1, |relative| (offset + relative) as i32)
}
fn part(value: &[u16], begin: i32, end: i32) -> Parsed<&[u16]> {
    if begin < 0 || end < begin { return Err(ParseFailure::Index); }
    value.get(begin as usize..end as usize).ok_or(ParseFailure::Index)
}
fn unit(value: &[u16], index: i32) -> Parsed<u16> {
    usize::try_from(index).ok().and_then(|index| value.get(index)).copied()
        .ok_or(ParseFailure::Index)
}
fn decode(value: &[u16]) -> Parsed<Vec<u16>> {
    crate::native_uri::decode_utf16(value).map_err(|cause| ParseFailure::Original(
        CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, cause))))
}
fn syntax(input: &[u16], reason: &str, index: i32) -> ParseFailure {
    native_throwable_sdk::uri_syntax_exception(Some(input), Some(&text(reason)), index).into()
}
fn new_intent(action: Option<&str>) -> Utf16Intent {
    Utf16Intent { value: Intent { action: action.map(text), ..Intent::default() },
        ..Utf16Intent::default() }
}
fn set_data(intent: &mut Utf16Intent, value: Vec<u16>) {
    intent.value.data_uri = Some(Arc::new(Uri::parse(&value)));
    intent.value.data.has_uri = true;
}
fn primitive(kind: u16, value: &[u16]) -> Parsed<Option<OriginalScalarValue>> {
    Ok(Some(match kind {
        0x53 => OriginalScalarValue::String(Some(value.to_vec())),
        0x42 => OriginalScalarValue::Boolean(value.len() == 4 && value.iter()
            .zip(b"true").all(|(actual, expected)| *actual == u16::from(*expected)
                || *actual == u16::from(expected.to_ascii_uppercase()))),
        0x62 => OriginalScalarValue::Byte(parse_byte(Some(value))?),
        0x63 => OriginalScalarValue::Character(unit(value, 0)?),
        0x64 => OriginalScalarValue::Double(parse_double(Some(value))?),
        0x66 => OriginalScalarValue::Float(parse_float(Some(value))?),
        0x69 => OriginalScalarValue::Integer(native_integer::parse_int(Some(value))?),
        0x6c => OriginalScalarValue::Long(native_long_sdk::parse_long(Some(value))?),
        0x73 => OriginalScalarValue::Short(parse_short(Some(value))?),
        _ => return Ok(None),
    }))
}
    /// Original Intent.parseUri; LOCAL_FLAG_FROM_URI is committed only after
    /// the entire original parser has returned successfully.
    pub fn parse_uri(input: Option<&[u16]>, flags: i32) -> Result<Utf16Intent, CallbackFailure> {
        let input = input.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut index = 0;
        let result = parse_uri_internal(input, flags, &mut index);
        match result {
            Ok(mut intent) => { intent.local_flags |= 1 << 4; Ok(intent) },
            Err(ParseFailure::Original(cause)) => Err(cause),
            // Java's outer catch discards the IndexOutOfBoundsException and
            // constructs this checked exception with the OUTER parser's index.
            Err(ParseFailure::Index) => Err(native_throwable_sdk::uri_syntax_exception(
                Some(input), Some(&text("illegal Intent URI format")), index)),
        }
    }
    fn parse_uri_internal(input: &[u16], flags: i32, i: &mut i32) -> Parsed<Utf16Intent> {
        let android_app = starts(input, 0, "android-app:");
        if flags & 3 != 0 && !starts(input, 0, "intent:") && !android_app {
            let mut intent = new_intent(Some("android.intent.action.VIEW"));
            set_data(&mut intent, input.to_vec());
            return Ok(intent);
        }
        *i = input.iter().rposition(|value| *value == 0x23).map_or(-1, |i| i as i32);
        if *i == -1 {
            if !android_app {
                let mut intent = new_intent(Some("android.intent.action.VIEW"));
                set_data(&mut intent, input.to_vec());
                return Ok(intent);
            }
        } else if !starts(input, *i, "#Intent;") {
            if !android_app { return get_intent_old(input, flags); }
            *i = -1;
        }
        let mut base = new_intent(Some("android.intent.action.VIEW"));
        let mut selected: Option<Utf16Intent> = None;
        let mut explicit_action = false;
        let mut in_selector = false;
        let mut scheme = None;
        let mut data = if *i >= 0 {
            let data = part(input, 0, *i)?.to_vec();
            *i += 8;
            data
        } else { input.to_vec() };
        while *i >= 0 && !starts(input, *i, "end") {
            let mut eq = find(input, b'=', *i);
            if eq < 0 { eq = *i - 1; }
            let semi = find(input, b';', *i);
            let value = if eq < semi { decode(part(input, eq + 1, semi)?)? } else { Vec::new() };
            let intent = if in_selector { selected.as_mut().expect("same selector") } else { &mut base };
            if starts(input, *i, "action=") {
                intent.value.action = Some(value);
                if !in_selector { explicit_action = true; }
            } else if starts(input, *i, "category=") {
                intent.value.categories.try_add(value)?;
            } else if starts(input, *i, "type=") { intent.value.mime_type = Some(value); }
            else if starts(input, *i, "identifier=") { intent.value.identifier = Some(value); }
            else if starts(input, *i, "launchFlags=") {
                intent.value.flags = native_integer::decode(Some(&value))? as u32;
                if flags & 4 == 0 { intent.value.flags &= !0xc3; }
            } else if starts(input, *i, "package=") { intent.value.package_name = Some(value); }
            else if starts(input, *i, "component=") {
                intent.value.component = ComponentName::unflatten_utf16(&value).map(|value|
                    ComponentReference::from_utf16_component(Arc::new(value)));
            } else if starts(input, *i, "scheme=") {
                if in_selector {
                    let mut data = value;
                    data.push(0x3a);
                    set_data(intent, data);
                } else { scheme = Some(value); }
            } else if starts(input, *i, "sourceBounds=") {
                // The original Rect pattern accepts only ASCII decimal/spaces;
                // a non-scalar String cannot match it and therefore returns null.
                intent.source_bounds = match String::from_utf16(&value) {
                    Ok(value) => crate::native_rect::Rect::unflatten_from_string(Some(&value))?,
                    Err(_) => None,
                };
            } else if semi == *i + 3 && starts(input, *i, "SEL") {
                selected = Some(new_intent(None));
                in_selector = true;
            } else {
                let key = decode(part(input, *i + 2, eq)?)?;
                if intent.extras.is_none() { intent.extras = Some(BundleReference::new()); }
                let kind = unit(input, *i)?;
                let scalar = if unit(input, *i + 1)? == 0x2e {
                    primitive(kind, &value)?
                } else { None };
                let scalar = scalar.ok_or_else(|| syntax(input, "unknown EXTRA type", *i))?;
                intent.extras.as_ref().expect("original allocated Bundle")
                    .put_original_scalar_utf16(Some(&key), scalar)?;
            }
            *i = semi + 1;
        }
        if in_selector && base.value.package_name.is_none() {
            base.selector = selected.map(Box::new);
        }
        if starts(&data, 0, "intent:") {
            data = data[7..].to_vec();
            if let Some(scheme) = scheme { let mut prefix = scheme; prefix.push(0x3a);
                prefix.extend(data); data = prefix; }
        } else if starts(&data, 0, "android-app:") {
            if unit(&data, 12)? == 0x2f && unit(&data, 13)? == 0x2f {
                let mut end = find(&data, b'/', 14);
                if end < 0 {
                    base.value.package_name = Some(part(&data, 14, data.len() as i32)?.to_vec());
                    if !explicit_action { base.value.action = Some(text("android.intent.action.MAIN")); }
                    data.clear();
                } else {
                    let mut authority = None;
                    base.value.package_name = Some(part(&data, 14, end)?.to_vec());
                    if end + 1 < data.len() as i32 {
                        let next = find(&data, b'/', end + 1);
                        if next >= 0 {
                            scheme = Some(part(&data, end + 1, next)?.to_vec());
                            end = next;
                            let next = find(&data, b'/', end + 1);
                            if end < data.len() as i32 && next >= 0 {
                                authority = Some(part(&data, end + 1, next)?.to_vec());
                                end = next;
                            }
                        } else { scheme = Some(part(&data, end + 1, data.len() as i32)?.to_vec()); }
                    }
                    data = match scheme {
                        None => { if !explicit_action { base.value.action = Some(text("android.intent.action.MAIN")); }
                            Vec::new() },
                        Some(mut scheme) => match authority {
                            None => { scheme.push(0x3a); scheme },
                            Some(authority) => { scheme.extend(text("://")); scheme.extend(authority);
                                scheme.extend_from_slice(part(&data, end, data.len() as i32)?); scheme },
                        },
                    };
                }
            } else { data.clear(); }
        }
        if !data.is_empty() { set_data(&mut base, data); }
        Ok(base)
    }
    fn get_intent_old(input: &[u16], flags: i32) -> Parsed<Utf16Intent> {
        let mut i = input.iter().rposition(|value| *value == 0x23).map_or(-1, |i| i as i32);
        if i < 0 {
            let mut intent = new_intent(Some("android.intent.action.VIEW"));
            set_data(&mut intent, input.to_vec());
            return Ok(intent);
        }
        let fragment = i;
        let mut is_intent_fragment = false;
        let mut action = None;
        i += 1;
        if starts(input, i, "action(") {
            is_intent_fragment = true; i += 7;
            let end = find(input, b')', i);
            action = Some(part(input, i, end)?.to_vec()); i = end + 1;
        }
        let mut intent = new_intent(None);
        intent.value.action = action;
        if starts(input, i, "categories(") {
            is_intent_fragment = true; i += 11;
            let end = find(input, b')', i);
            while i < end {
                let mut sep = find(input, b'!', i);
                if sep < 0 || sep > end { sep = end; }
                if i < sep { intent.value.categories.try_add(part(input, i, sep)?.to_vec())?; }
                i = sep + 1;
            }
            i = end + 1;
        }
        if starts(input, i, "type(") {
            is_intent_fragment = true; i += 5;
            let end = find(input, b')', i);
            intent.value.mime_type = Some(part(input, i, end)?.to_vec()); i = end + 1;
        }
        if starts(input, i, "launchFlags(") {
            is_intent_fragment = true; i += 12;
            let end = find(input, b')', i);
            intent.value.flags = native_integer::decode(Some(part(input, i, end)?))? as u32;
            if flags & 4 == 0 { intent.value.flags &= !0xc3; }
            i = end + 1;
        }
        if starts(input, i, "component(") {
            is_intent_fragment = true; i += 10;
            let end = find(input, b')', i);
            let sep = find(input, b'!', i);
            if sep >= 0 && sep < end { intent.value.component = Some(
                ComponentReference::from_utf16_component(Arc::new(
                    ComponentName::from_utf16(part(input, i, sep)?.to_vec(), part(input, sep + 1, end)?.to_vec())))); }
            i = end + 1;
        }
        if starts(input, i, "extras(") {
            is_intent_fragment = true; i += 7;
            let close = find(input, b')', i);
            if close == -1 { return Err(syntax(input, "EXTRA missing trailing ')'", i)); }
            while i < close {
                let mut end = find(input, b'=', i);
                if end <= i + 1 || i >= close { return Err(syntax(input, "EXTRA missing '='", i)); }
                let kind = unit(input, i)?; i += 1;
                let key = part(input, i, end)?.to_vec(); i = end + 1;
                end = find(input, b'!', i);
                if end == -1 || end >= close { end = close; }
                if i >= end { return Err(syntax(input, "EXTRA missing '!'", i)); }
                let value = part(input, i, end)?; i = end;
                if intent.extras.is_none() { intent.extras = Some(BundleReference::new()); }
                let scalar = (|| {
                    if kind == 0x53 { return Ok(Some(OriginalScalarValue::String(Some(decode(value)?)))); }
                    if kind == 0x63 { return Ok(Some(OriginalScalarValue::Character(unit(&decode(value)?, 0)?))); }
                    primitive(kind, value)
                })();
                let scalar = match scalar {
                    Err(ParseFailure::Original(cause)) if native_throwable_sdk::has_catch_membership(
                        &cause, CatchMembership::NumberFormat) =>
                        return Err(syntax(input, "EXTRA value can't be parsed", i)),
                    result => result?,
                }.ok_or_else(|| syntax(input, "EXTRA has unknown type", i))?;
                intent.extras.as_ref().expect("original allocated Bundle")
                    .put_original_scalar_utf16(Some(&key), scalar)?;
                let ch = unit(input, i)?;
                if ch == 0x29 { break; }
                if ch != 0x21 { return Err(syntax(input, "EXTRA missing '!'", i)); }
                i += 1;
            }
        }
        set_data(&mut intent, if is_intent_fragment {
            part(input, 0, fragment)?.to_vec()
        } else { input.to_vec() });
        if intent.value.action.is_none() { intent.value.action = Some(text("android.intent.action.VIEW")); }
        Ok(intent)
    }
