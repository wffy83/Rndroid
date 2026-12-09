// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Paint.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Paint text appearance fields and synchronous mature HWUI methods.
//! These are same-artifact Rust calls, not another public SDK or Paint object.
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_float_parse_sdk_owner::parse_float;
#[cfg(not(native_framework_libcore))]
use native_float_parse_client::parse_float;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_handler_runtime::CallbackFailure;
use native_throwable_sdk as throwable;

extern "C" {
    // ABI-INTEROP: PaintGlue::ascent
    fn native_hwui_paint_ascent(paint: *mut c_void) -> f32;
    // ABI-INTEROP: PaintGlue::getStyle
    fn native_hwui_paint_get_style(paint: *const c_void) -> i32;
    // ABI-INTEROP: PaintGlue::getTextScaleX
    fn native_hwui_paint_get_text_scale_x(paint: *const c_void) -> f32;
    // ABI-INTEROP: PaintGlue::getFlags
    fn native_hwui_paint_get_flags(paint: *const c_void) -> u32;
    // ABI-INTEROP: PaintGlue::getFlags
    fn native_hwui_paint_set_flags(paint: *mut c_void, flags: u32);
    // ABI-INTEROP: PaintGlue::isElegantTextHeight
    fn native_hwui_paint_get_elegant(paint: *const c_void) -> bool;
    // ABI-INTEROP: PaintGlue::isElegantTextHeight
    fn native_hwui_paint_set_elegant(paint: *mut c_void, elegant: bool);
    // ABI-INTEROP: PaintGlue::getLetterSpacing
    fn native_hwui_paint_get_letter_spacing(paint: *const c_void) -> f32;
    // ABI-INTEROP: PaintGlue::getLetterSpacing
    fn native_hwui_paint_set_letter_spacing(paint: *mut c_void, spacing: f32);
    // ABI-INTEROP: PaintGlue::setFontFeatureSettings
    fn native_hwui_paint_set_font_features(paint: *mut c_void, settings: *const u8, length: usize);
    // ABI-INTEROP: PaintGlue::setShadowLayer
    fn native_hwui_paint_set_shadow(paint: *mut c_void, radius: f32, dx: f32, dy: f32,
        color: *const f32, color_space: *const c_void);
    // ABI-INTEROP: PaintGlue::hasShadowLayer
    fn native_hwui_paint_has_shadow_layer(paint: *const c_void) -> bool;
    // ABI-INTEROP: PaintGlue::doTextAdvances
    fn native_hwui_paint_text_run_advances(paint: *const c_void, context: *const u16,
        start: i32, count: i32, context_count: i32, rtl: bool, advances: *mut f32) -> f32;
}

fn iae(message: &str) -> CallbackFailure {
    throwable::illegal_argument_message(Some(&message.to_utf16_vec()))
}

/// Original Paint shadow class fields, copied by setClassVariablesFrom.
#[derive(Clone, Copy, Default)]
pub struct ShadowLayer {
    /// Original blur radius, including negative or NaN values.
    pub radius: f32,
    /// Original horizontal offset.
    pub dx: f32,
    /// Original vertical offset.
    pub dy: f32,
    /// Original ColorLong field, not a Skia-derived approximation.
    pub color: u64,
}

/// Same actual original mLocales; cloning retains its immutable allocation.
/// # Safety
/// Live serialized Paint API handle, not its HWUI pointer.
pub unsafe fn text_locales(paint: *const c_void) -> Option<LocaleList> {
    lock_paint(paint).locales.clone()
}

/// Original setTextLocales null/empty/equality checks followed by mLocales
/// prefix commit and synchronization with the one original Minikin-id cache.
/// # Safety
/// Exclusively borrowed live Paint API handle, rooted through the call.
pub unsafe fn set_text_locales(paint: *mut c_void, locales: Option<LocaleList>)
    -> Result<(), CallbackFailure> {
    let locales = locales.filter(|value| !value.is_empty())
        .ok_or_else(|| iae("locales cannot be null or empty"))?;
    let mut paint = lock_paint(paint);
    if paint.locales.as_ref() == Some(&locales) { return Ok(()); }
    paint.locales = Some(locales);
    sync_locales(&mut paint)
}

fn sync_locales(paint: &mut PaintState) -> Result<(), CallbackFailure> {
    // Original toLanguageTags returns the constructor's same cached String:
    // input-index comma placement is not reconstructible from deduped locales.
    let language_tags = crate::native_locale_list::cached_language_tags(
        paint.locales.as_ref().expect("setTextLocales prefix"));
    let cached = {
        let mut cache = LOCALE_IDS.lock().unwrap();
        match cache.get(&language_tags) {
            Some(id) => Some(*id),
            None => {
                // Locale.toLanguageTag's original canonical ASCII output has
                // neither NUL nor isolated surrogates. Allocate ScopedUtfChars
                // only inside the cache miss, under the original sCacheLock.
                let mut bytes = Vec::new();
                bytes.try_reserve_exact(language_tags.len().saturating_add(1))
                    .map_err(|_| throwable::out_of_memory_failure())?;
                bytes.extend(language_tags.iter().map(|unit| *unit as u8));
                bytes.push(0);
                let tags = unsafe { CString::from_vec_with_nul_unchecked(bytes) };
                let id = unsafe { native_hwui_paint_register_locales(paint.native.0.as_ptr(), tags.as_ptr()) };
                cache.insert(language_tags, id);
                None
            }
        }
    };
    if let Some(id) = cached {
        unsafe { native_hwui_paint_set_locale_id(paint.native.0.as_ptr(), id) };
    }
    Ok(())
}

/// Original Paint flags, read from this same HWUI receiver.
/// # Safety
/// Live serialized Paint API handle.
pub unsafe fn flags(paint: *const c_void) -> u32 {
    native_hwui_paint_get_flags(lock_paint(paint).native.0.as_ptr())
}
/// Original Paint.setFlags on the same native receiver.
/// # Safety
/// Live exclusively borrowed Paint API handle.
pub unsafe fn set_flags(paint: *mut c_void, flags: u32) {
    native_hwui_paint_set_flags(lock_paint(paint).native.0.as_ptr(), flags);
}
/// Original float Paint.ascent, before FontMetricsInt's unrelated rounding.
/// # Safety
/// Same serialized mutable Paint API handle through the temporary SkFont fakery.
pub unsafe fn ascent(paint: *mut c_void) -> f32 {
    native_hwui_paint_ascent(lock_paint(paint).native.0.as_ptr())
}
/// Original Paint.Style ordinal from the same native Paint.
/// # Safety
/// Same serialized live Paint API handle.
pub unsafe fn style(paint: *const c_void) -> i32 {
    native_hwui_paint_get_style(lock_paint(paint).native.0.as_ptr())
}
/// Original Paint.setStyle native operation, not a style-span-local field.
/// # Safety
/// Same exclusively borrowed Paint; value is an original nonnull Style ordinal.
pub unsafe fn set_style(paint: *mut c_void, value: i32) {
    super::native_hwui_paint_set_style(lock_paint(paint).native.0.as_ptr(), value);
}
/// Original unscaled text-scale-X field from SkFont.
/// # Safety
/// Same serialized live Paint API handle.
pub unsafe fn text_scale_x(paint: *const c_void) -> f32 {
    native_hwui_paint_get_text_scale_x(lock_paint(paint).native.0.as_ptr())
}
/// Original isElegantTextHeight comparison against Minikin ELEGANT.
/// # Safety
/// Live serialized Paint API handle.
pub unsafe fn elegant_text_height(paint: *const c_void) -> bool {
    native_hwui_paint_get_elegant(lock_paint(paint).native.0.as_ptr())
}
/// Original setElegantTextHeight selects ELEGANT or DEFAULT.
/// # Safety
/// Live exclusively borrowed Paint API handle.
pub unsafe fn set_elegant_text_height(paint: *mut c_void, elegant: bool) {
    native_hwui_paint_set_elegant(lock_paint(paint).native.0.as_ptr(), elegant);
}
/// Original letter spacing, without multiplying by text size in this owner.
/// # Safety
/// Live serialized Paint API handle.
pub unsafe fn letter_spacing(paint: *const c_void) -> f32 {
    native_hwui_paint_get_letter_spacing(lock_paint(paint).native.0.as_ptr())
}
/// Original letter-spacing setter, preserving the original float argument.
/// # Safety
/// Live exclusively borrowed Paint API handle.
pub unsafe fn set_letter_spacing(paint: *mut c_void, value: f32) {
    native_hwui_paint_set_letter_spacing(lock_paint(paint).native.0.as_ptr(), value);
}
/// Original nullable mFontFeatureSettings reference, retaining the same immutable
/// allocation for actual identity comparisons and public getter escape.
/// # Safety
/// Same serialized live Paint API handle; the returned Arc retains that String.
pub unsafe fn font_feature_settings_value(paint: *const c_void) -> Option<Arc<Vec<u16>>> {
    lock_paint(paint).font_features.clone()
}
/// Original empty-to-null/equality/prefix ordering, then ScopedUtfChars' modified
/// UTF-8: embedded NUL and isolated surrogates are not lost through Rust String.
/// # Safety
/// Live exclusively borrowed Paint API handle; settings survive the call.
pub unsafe fn set_font_feature_settings(paint: *mut c_void, settings: Option<Arc<Vec<u16>>>)
    -> Result<(), CallbackFailure> {
    let settings = settings.filter(|value| !value.is_empty());
    let mut paint = lock_paint(paint);
    if paint.font_features.as_ref().map(|value| value.as_slice())
        == settings.as_ref().map(|value| value.as_slice()) { return Ok(()); }
    paint.font_features = settings;
    let mut bytes = Vec::new();
    if let Some(settings) = paint.font_features.as_ref() {
        let capacity = settings.len().checked_mul(3).ok_or_else(throwable::out_of_memory_failure)?;
        bytes.try_reserve_exact(capacity).map_err(|_| throwable::out_of_memory_failure())?;
        for &unit in settings.iter() {
            if unit == 0 { bytes.extend_from_slice(&[0xc0, 0x80]); }
            else if unit < 0x80 { bytes.push(unit as u8); }
            else if unit < 0x800 {
                bytes.extend_from_slice(&[(0xc0 | (unit >> 6)) as u8, (0x80 | (unit & 0x3f)) as u8]);
            } else {
                bytes.extend_from_slice(&[(0xe0 | (unit >> 12)) as u8,
                    (0x80 | ((unit >> 6) & 0x3f)) as u8, (0x80 | (unit & 0x3f)) as u8]);
            }
        }
    }
    native_hwui_paint_set_font_features(paint.native.0.as_ptr(), bytes.as_ptr(), bytes.len());
    Ok(())
}

/// Original shadow fields, not reconstructed from the current native looper.
/// # Safety
/// Live serialized Paint API handle.
pub unsafe fn shadow_layer(paint: *const c_void) -> ShadowLayer { lock_paint(paint).shadow }
/// Original Paint.hasShadowLayer reads the actual mature HWUI looper, not the
/// cached Java shadow radius/color fields or an inferred setter outcome.
/// # Safety
/// Live serialized Paint API handle, retained through this synchronous read.
pub unsafe fn has_shadow_layer(paint: *const c_void) -> bool {
    native_hwui_paint_has_shadow_layer(lock_paint(paint).native.0.as_ptr())
}
/// Original ColorLong overload: resolve its actual ColorSpace/native instance
/// before creating the mature looper, then commit all four class fields.
/// # Safety
/// Live exclusively borrowed Paint API handle.
pub unsafe fn set_shadow_layer(paint: *mut c_void, value: ShadowLayer) -> Result<(), CallbackFailure> {
    let color_space = crate::native_color_space::color_space_for_id((value.color & 0x3f) as i32)?;
    let native_space = color_space.native_instance()?;
    let components = crate::native_color_space::components_for_long(value.color);
    let mut paint = lock_paint(paint);
    native_hwui_paint_set_shadow(paint.native.0.as_ptr(), value.radius, value.dx, value.dy,
        components.as_ptr(), native_space);
    paint.shadow = value;
    Ok(())
}

/// Original getTextRunAdvances argument family; UTF-16 and float arrays are
/// synchronously borrowed, never copied into a second text object.
pub struct TextRunAdvances<'a> {
    /// Original nullable char array; null is rejected before bounds.
    pub chars: Option<&'a [u16]>,
    /// Original index/count, in UTF-16 units.
    pub run: [i32; 2],
    /// Original contextIndex/contextCount.
    pub context: [i32; 2],
    /// Original BIDI_FORCE_RTL selection.
    pub rtl: bool,
    /// Nullable original output array, with its unchanged outside-run contents.
    pub advances: Option<&'a mut [f32]>,
    /// Original output offset, checked even for null advances.
    pub advances_index: i32,
}
/// Original getTextRunAdvances char[] branch with its Java validation and
/// compatibility-size prefix/native/restore sequence. Measurement directly
/// borrows mNativePaint; it does not evaluate Shader or ColorFilter getters.
/// # Safety
/// Same retained Paint API allocation, exclusively serialized for this call.
pub unsafe fn text_run_advances(paint: *mut c_void, request: TextRunAdvances<'_>)
    -> Result<f32, CallbackFailure> {
    let chars = request.chars.ok_or_else(|| iae("text cannot be null"))?;
    let [index, count] = request.run;
    let [context_index, context_count] = request.context;
    let output_end = request.advances_index.wrapping_add(count);
    let context_end = context_index.wrapping_add(context_count);
    let run_end = index.wrapping_add(count);
    let bad = index | count | context_index | context_count | request.advances_index
        | index.wrapping_sub(context_index) | context_count.wrapping_sub(count)
        | context_end.wrapping_sub(run_end) | (chars.len() as i32).wrapping_sub(context_end)
        | request.advances.as_ref().map_or(0, |values| (values.len() as i32).wrapping_sub(output_end));
    if bad < 0 { return Err(throwable::index_out_of_bounds_failure()); }
    if chars.is_empty() || count == 0 { return Ok(0.0); }
    // No integer-wrap result may authorize a pointer beyond the actual allocation.
    let context_end = usize::try_from(context_index).ok()
        .and_then(|index| index.checked_add(context_count as usize));
    let actual_run_end = usize::try_from(index).ok().and_then(|start| start.checked_add(count as usize));
    if context_end.is_none() || context_end.unwrap() > chars.len()
        || actual_run_end.is_none() || actual_run_end.unwrap() > context_end.unwrap()
        || request.advances.as_ref().map_or(false, |values| output_end as usize > values.len()) {
        return Err(throwable::index_out_of_bounds_failure());
    }
    let paint = lock_paint(paint);
    let old_size = native_hwui_paint_get_text_size(paint.native.0.as_ptr());
    if paint._has_compat_scaling {
        native_hwui_paint_set_text_size(paint.native.0.as_ptr(), old_size * paint._compat_scaling);
    }
    let mut temporary = Vec::new();
    if request.advances.is_some() {
        temporary.try_reserve_exact(count as usize).map_err(|_| throwable::out_of_memory_failure())?;
        temporary.resize(count as usize, 0.0);
    }
    let result = native_hwui_paint_text_run_advances(paint.native.0.as_ptr(),
        chars.as_ptr().add(context_index as usize), index - context_index, count, context_count,
        request.rtl, if request.advances.is_some() { temporary.as_mut_ptr() } else { std::ptr::null_mut() });
    if let Some(values) = request.advances {
        values[request.advances_index as usize..output_end as usize].copy_from_slice(&temporary);
        if paint._has_compat_scaling {
            native_hwui_paint_set_text_size(paint.native.0.as_ptr(), old_size);
            for value in &mut values[request.advances_index as usize..output_end as usize] {
                *value *= paint._inverse_compat_scaling;
            }
        }
    } else if paint._has_compat_scaling {
        native_hwui_paint_set_text_size(paint.native.0.as_ptr(), old_size);
    }
    Ok(if paint._has_compat_scaling { result * paint._inverse_compat_scaling } else { result })
}

/// Original nullable variation-settings String reference; no value snapshot or
/// new allocation is substituted for this Paint field.
/// # Safety
/// Same serialized live Paint API handle; the returned Arc owns its independent lease.
pub unsafe fn font_variation_settings_value(paint: *const c_void) -> Option<Arc<Vec<u16>>> {
    lock_paint(paint).font_variations.clone()
}

fn joined_units(prefix: &str, value: &[u16]) -> Result<Vec<u16>, CallbackFailure> {
    let mut units = Vec::new();
    let length = prefix.encode_utf16().count().checked_add(value.len())
        .ok_or_else(throwable::out_of_memory_failure)?;
    units.try_reserve_exact(length).map_err(|_| throwable::out_of_memory_failure())?;
    units.extend(prefix.encode_utf16());
    units.extend_from_slice(value);
    Ok(units)
}
fn variation_error(prefix: &str, value: &[u16]) -> CallbackFailure {
    match joined_units(prefix, value) {
        Ok(message) => throwable::illegal_argument_message(Some(&message)),
        Err(error) => error,
    }
}
fn float_parse_error(original: CallbackFailure) -> CallbackFailure {
    if !throwable::has_catch_membership(&original, throwable::CatchMembership::NumberFormat) {
        return original;
    }
    let Some(readout) = throwable::borrowed_readout(&original) else { return original; };
    let Some(root) = (unsafe { readout.root() }) else { return original; };
    let Some(description) = (unsafe { root.description.as_ref() }) else { return original; };
    let Ok(message) = description.nullable_message() else { return original; };
    let null = [b'n' as u16, b'u' as u16, b'l' as u16, b'l' as u16];
    // Original catch(NumberFormatException) creates IAE without a cause, while
    // the original e remains owned through its getMessage and replacement ctor.
    variation_error("Failed to parse float string: ", message.unwrap_or(&null))
}

// Original FontVariationAxis.fromFontVariationSettings loop. It returns null
// for all whitespace, not an empty successful list; Paint's subsequent foreach
// then has the original NPE. No regex/Java object mechanism is introduced.
fn variation_axes(settings: &[u16]) -> Result<Option<Vec<(u32, f32)>>, CallbackFailure> {
    let mut axes = Vec::new();
    let mut index = 0;
    while index < settings.len() {
        if crate::native_character_client::is_whitespace_char(settings[index]) { index += 1; continue; }
        let quote = settings[index];
        if (quote != b'\'' as u16 && quote != b'"' as u16)
            || settings.len() - index < 6 || settings[index + 5] != quote {
            return Err(variation_error("Tag should be wrapped with double or single quote: ", settings));
        }
        let tag = &settings[index + 1..index + 5];
        index += 6;
        let end = settings[index..].iter().position(|&unit| unit == b',' as u16)
            .map_or(settings.len(), |offset| index + offset);
        let value = parse_float(Some(&settings[index..end]))
            .map_err(float_parse_error)?;
        if tag.iter().any(|&unit| !(0x20..=0x7e).contains(&unit)) {
            return Err(variation_error("Illegal tag pattern: ", tag));
        }
        let tag = tag.iter().fold(0_u32, |tag, &unit| (tag << 8) | u32::from(unit));
        axes.try_reserve(1).map_err(|_| throwable::out_of_memory_failure())?;
        axes.push((tag, value));
        index = end.saturating_add(1);
    }
    Ok((!axes.is_empty()).then_some(axes))
}

fn assign_typeface(paint: &mut PaintState, face: Arc<Typeface>) {
    unsafe { native_hwui_paint_set_typeface(paint.native.0.as_ptr(), face.native_instance()) };
    paint.typeface = Some(face);
}

/// Original empty-to-null/equality/actual-supported-axis filtering and prefix
/// commits. Typeface allocation and shared default/supported-axis ownership stay
/// in their original owner; unsupported axes do not alter mVariationSettings.
/// # Safety
/// Live exclusively borrowed Paint API handle; UTF-16 settings survive the call.
pub unsafe fn set_font_variation_settings(paint: *mut c_void, settings: Option<Arc<Vec<u16>>>)
    -> Result<bool, CallbackFailure> {
    let settings = settings.filter(|value| !value.is_empty());
    let mut paint = lock_paint(paint);
    if paint.font_variations.as_ref().map(|value| value.as_slice())
        == settings.as_ref().map(|value| value.as_slice()) { return Ok(true); }
    let Some(settings) = settings else {
        paint.font_variations = None;
        let face = crate::native_graphics_typeface::create_with_variation(paint.typeface.as_ref(), &[])?;
        assign_typeface(&mut paint, face);
        return Ok(true);
    };
    let target = paint.typeface.clone()
        .or_else(|| crate::native_graphics_typeface::standard_face(crate::native_graphics_typeface::StandardFace::Default));
    let axes = variation_axes(&settings)?.ok_or_else(throwable::null_pointer_failure)?;
    let mut supported = Vec::new();
    for axis in axes {
        let target = target.as_ref().ok_or_else(throwable::null_pointer_failure)?;
        if target.is_supported_axis(axis.0 as i32)? {
            supported.try_reserve(1).map_err(|_| throwable::out_of_memory_failure())?;
            supported.push(axis);
        }
    }
    if supported.is_empty() { return Ok(false); }
    paint.font_variations = Some(settings);
    let face = crate::native_graphics_typeface::create_with_variation(target.as_ref(), &supported)?;
    assign_typeface(&mut paint, face);
    Ok(true)
}
