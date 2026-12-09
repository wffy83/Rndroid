// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/WindowInsets.java
// Copyright (C) 2014 The Android Open Source Project

//! Original WindowInsets values returned by this Root's InsetsController. The
//! ten public-type slots, null/consumed distinction and original shared geometry
//! references are retained; this owner has no Source/Controller authority.

#[cfg(not(native_framework_libcore))]
extern crate self as native_window_insets;
#[cfg(not(native_framework_libcore))]
extern crate native_display_geometry_value_client;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_insets;
#[cfg(not(native_framework_libcore))]
extern crate native_privacy_indicator_bounds;
#[cfg(not(native_framework_libcore))]
extern crate native_rect;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_display_geometry_value_client::{DefaultCutout, Geometry};
use crate::native_graphics_insets::Insets;
use native_handler_runtime::CallbackFailure;
use crate::native_privacy_indicator_bounds::PrivacyIndicatorBounds;
use once_cell::sync::Lazy;
use std::sync::{Arc, Mutex};
pub mod sdk;
pub mod builder;

/// Number of original public WindowInsets.Type slots, through system overlays.
pub const TYPE_SIZE: usize = 10;
/// Original per-type Insets[] values, including nullable elements.
pub type InsetsMap = [Option<Arc<Insets>>; TYPE_SIZE];
/// Same original boolean[] reference. Constructor/copy/consume/inset do NOT
/// clone it, unlike the two Insets[] maps. Short borrows never span callbacks.
pub type VisibilityMap = Arc<Mutex<[bool; TYPE_SIZE]>>;
/// Creates the original empty per-type map with every element null.
pub fn empty_map() -> InsetsMap { std::array::from_fn(|_| None) }

/// Original constructor arguments, folded only at this internal typed boundary.
/// No new state, object authority or APP ABI is carried by this temporary value.
pub struct WindowInsetsArguments<'a> {
    /// Current per-type values; null marks the system-window insets consumed.
    pub insets: Option<&'a InsetsMap>,
    /// Maximum per-type values; null marks the stable insets consumed.
    pub max_insets: Option<&'a InsetsMap>,
    /// Same original visibility array, shared rather than copied.
    pub visibility: VisibilityMap,
    /// Whether the original window belongs to a round display.
    pub is_round: bool,
    /// Original policy flag requiring unconditional system-bar consumption.
    pub always_consume_system_bars: bool,
    /// Original type mask for which the framework should suppress scrims.
    pub suppress_scrim_types: i32,
    /// Original cutout reference; null and an empty cutout have distinct consumption state.
    pub cutout: Option<DefaultCutout>,
    /// Original rounded-corners reference.
    pub corners: Option<Geometry>,
    /// Original privacy-indicator bounds reference.
    pub privacy: Option<Arc<PrivacyIndicatorBounds>>,
    /// Original display-shape reference.
    pub shape: Option<Geometry>,
    /// Type mask used by the deprecated system-window inset queries.
    pub compat_types: i32,
    /// Whether those compatibility queries use maximum rather than visible values.
    pub compat_ignore_visibility: bool,
}

/// Original WindowInsets value with copied inset maps and shared visibility/geometry references.
pub struct WindowInsets {
    type_insets: InsetsMap,
    type_max_insets: InsetsMap,
    visibility: VisibilityMap,
    is_round: bool,
    display_cutout: Option<DefaultCutout>,
    rounded_corners: Option<Geometry>,
    privacy_bounds: Option<Arc<PrivacyIndicatorBounds>>,
    display_shape: Option<Geometry>,
    always_consume_system_bars: bool,
    suppress_scrim_types: i32,
    system_window_consumed: bool,
    stable_consumed: bool,
    cutout_consumed: bool,
    compat_types: i32,
    compat_ignore_visibility: bool,
    // Original getSystemWindowInsetsAsRect reuses this one mutable Rect.
    // Its aliases may survive synchronous re-entry; no guard spans callbacks.
    temp_rect: Mutex<Option<Arc<Mutex<crate::native_rect::Rect>>>>,
}
static CONSUMED: Lazy<Arc<WindowInsets>> = Lazy::new(|| Arc::new(WindowInsets::new_inner(
    WindowInsetsArguments { insets: None, max_insets: None,
        visibility: Arc::new(Mutex::new([false; TYPE_SIZE])), is_round: false,
        always_consume_system_bars: false, suppress_scrim_types: 0,
        cutout: None, corners: None, privacy: None, shape: None,
        compat_types: 519, compat_ignore_visibility: false },
)));
impl WindowInsets {
    /// Original toString reads these fields and shared geometry without querying a supplier.
    pub fn diagnostic_text(&self) -> Result<Vec<u16>, CallbackFailure> {
        let visibility = *self.visibility.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut text = "WindowInsets{\n    ".to_utf16_vec();
        for (index, visible) in visibility.iter().copied().enumerate() {
            let insets = &self.type_insets[index];
            let max = &self.type_max_insets[index];
            if insets.as_ref().map_or(true, |v| v.values() != [0; 4])
                || max.as_ref().map_or(true, |v| v.values() != [0; 4]) || visible {
                text.extend(format!("{}={} max={} vis={visible}\n    ", types_to_string(1 << index),
                    insets.as_ref().map_or_else(|| "null".to_owned(), |v| v.to_string()),
                    max.as_ref().map_or_else(|| "null".to_owned(), |v| v.to_string())).encode_utf16());
            }
        }
        if let Some(cutout) = &self.display_cutout {
            text.extend("cutout=".encode_utf16()); text.extend(cutout.diagnostic_text()?);
        }
        text.extend("\n    ".encode_utf16());
        if let Some(corners) = &self.rounded_corners {
            text.extend("roundedCorners=".encode_utf16()); text.extend(corners.diagnostic_text()?);
        }
        text.extend("\n    ".encode_utf16());
        if let Some(privacy) = &self.privacy_bounds {
            text.extend("privacyIndicatorBounds=".encode_utf16()); text.extend(privacy.diagnostic_text()?);
        }
        text.extend("\n    ".encode_utf16());
        if let Some(shape) = &self.display_shape {
            text.extend("displayShape=".encode_utf16()); text.extend(shape.diagnostic_text()?);
        }
        text.extend(format!("\n    suppressScrimTypes={}\n    compatInsetsTypes={}\n    compatIgnoreVisibility={}\n    systemWindowInsetsConsumed={}\n    stableInsetsConsumed={}\n    displayCutoutConsumed={}\n    {}}}",
            types_to_string(self.suppress_scrim_types), types_to_string(self.compat_types), self.compat_ignore_visibility,
            self.system_window_consumed, self.stable_consumed, self.cutout_consumed,
            if self.is_round { "round" } else { "" }).encode_utf16());
        Ok(text)
    }
    /// Returns the original shared fully consumed WindowInsets instance.
    pub fn consumed() -> Arc<Self> { CONSUMED.clone() }
    /// Original constructor clones only the Insets[] arrays. An empty but
    /// nonnull cutout is stored null without setting the consumed flag.
    pub fn new(arguments: WindowInsetsArguments<'_>) -> Self {
        Lazy::force(&CONSUMED);
        Self::new_inner(arguments)
    }
    fn new_inner(arguments: WindowInsetsArguments<'_>) -> Self {
        let WindowInsetsArguments { insets, max_insets, visibility, is_round,
            always_consume_system_bars, suppress_scrim_types, cutout, corners,
            privacy, shape, compat_types, compat_ignore_visibility } = arguments;
        let system_window_consumed = insets.is_none();
        let type_insets = insets.map_or_else(empty_map, Clone::clone);
        let stable_consumed = max_insets.is_none();
        let type_max_insets = max_insets.map_or_else(empty_map, Clone::clone);
        let cutout_consumed = cutout.is_none();
        let display_cutout = cutout.filter(|cutout| !cutout.is_empty());
        Self { type_insets, type_max_insets, visibility, is_round, display_cutout,
            rounded_corners: corners, privacy_bounds: privacy, display_shape: shape,
            always_consume_system_bars, suppress_scrim_types, system_window_consumed,
            stable_consumed, cutout_consumed, compat_types, compat_ignore_visibility,
            temp_rect: Mutex::new(None) }
    }
    /// Original deprecated Rect constructor: status/top and navigation/other
    /// edges are separate type slots; null consumes system-window insets.
    pub fn from_system_window_rect(rect: Option<crate::native_rect::Rect>) -> Self {
        let map = rect.map(|rect| {
            let mut map = empty_map();
            assign_compat_insets(&mut map, rect);
            map
        });
        Self::new(WindowInsetsArguments { insets: map.as_ref(), max_insets: None,
            visibility: Arc::new(Mutex::new([false; TYPE_SIZE])), is_round: false,
            always_consume_system_bars: false, suppress_scrim_types: 0,
            cutout: None, corners: None, privacy: None, shape: None,
            compat_types: 519, compat_ignore_visibility: false })
    }

    pub(crate) fn replace_system_window_insets(self: &Arc<Self>, rect: crate::native_rect::Rect) -> Arc<Self> {
        if self.system_window_consumed { return self.clone(); }
        let mut builder = builder::Builder::from_window_insets(self);
        builder.set_system_window_insets(rect);
        Arc::new(builder.build())
    }
    fn cutout_copy_argument(&self) -> Option<DefaultCutout> {
        if self.cutout_consumed { None }
        else { Some(self.display_cutout.clone().unwrap_or_default()) }
    }
    /// Copies the two inset maps while retaining the original visibility and geometry references.
    pub fn copy(&self) -> Self {
        Self::new(WindowInsetsArguments {
            insets: (!self.system_window_consumed).then_some(&self.type_insets),
            max_insets: (!self.stable_consumed).then_some(&self.type_max_insets),
            visibility: self.visibility.clone(), is_round: self.is_round,
            always_consume_system_bars: self.always_consume_system_bars,
            suppress_scrim_types: self.suppress_scrim_types,
            cutout: self.cutout_copy_argument(), corners: self.rounded_corners.clone(),
            privacy: self.privacy_bounds.clone(), shape: self.display_shape.clone(),
            compat_types: self.compat_types, compat_ignore_visibility: self.compat_ignore_visibility })
    }
    /// Returns the per-side maximum current inset over the requested type mask.
    pub fn get_insets(&self, types: i32) -> Arc<Insets> { map_insets(&self.type_insets, types) }
    /// Queries maximum insets, retaining the original IllegalArgumentException for IME.
    pub fn get_insets_ignoring_visibility(&self, types: i32) -> Result<Arc<Insets>, CallbackFailure> {
        if types & 8 != 0 { return Err(native_throwable_sdk::illegal_argument_message(Some(&
            "Unable to query the maximum insets for IME".to_utf16_vec()))); }
        Ok(map_insets(&self.type_max_insets, types))
    }
    /// Performs the original deprecated system-window query using its compatibility mask.
    pub fn system_window_insets(&self) -> Arc<Insets> {
        let result = if self.compat_ignore_visibility {
            map_insets(&self.type_max_insets, self.compat_types & !8)
        } else { self.get_insets(self.compat_types) };
        if self.compat_types & 8 != 0 && self.compat_ignore_visibility {
            Insets::max(&result, &self.get_insets(8))
        } else { result }
    }
    /// Original borrowed mutable compatibility Rect, reset on every getter.
    /// The same per-object allocation survives reentrant calls and aliases.
    pub fn system_window_insets_rect(&self) -> Arc<Mutex<crate::native_rect::Rect>> {
        let rect = {
            let mut field = self.temp_rect.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            field.get_or_insert_with(|| Arc::new(Mutex::new(crate::native_rect::Rect::default()))).clone()
        };
        let value = self.system_window_insets().to_rect();
        *rect.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = value;
        rect
    }
    /// Original internal compatibility predicate, not all-types isConsumed.
    pub fn is_system_window_insets_consumed(&self) -> bool { self.system_window_consumed }
    /// Returns the original deprecated stable system-bar insets.
    pub fn stable_insets(&self) -> Arc<Insets> { map_insets(&self.type_max_insets, 519) }
    /// Reads the shared visibility array and requires every requested type to be visible.
    pub fn is_visible(&self, types: i32) -> bool {
        let map = self.visibility.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (0..TYPE_SIZE).all(|index| types & (1 << index) == 0 || map[index])
    }
    /// Reports whether system-window, stable and cutout values have all been consumed.
    pub fn is_consumed(&self) -> bool {
        self.system_window_consumed && self.stable_consumed && self.cutout_consumed
    }
    /// Returns the original round-display flag.
    pub fn is_round(&self) -> bool { self.is_round }
    /// Returns the original policy flag for unconditional system-bar consumption.
    pub fn should_always_consume_system_bars(&self) -> bool { self.always_consume_system_bars }
    /// Returns the original scrim-suppression type mask.
    pub fn suppress_scrim_types(&self) -> i32 { self.suppress_scrim_types }
    /// Borrows the original nonempty cutout reference, if present.
    pub fn display_cutout(&self) -> Option<&DefaultCutout> { self.display_cutout.as_ref() }
    /// Borrows the original display-shape reference, if present.
    pub fn display_shape(&self) -> Option<&Geometry> { self.display_shape.as_ref() }
    /// Tests the original current/maximum inset maps, cutout and rounded corners.
    pub fn has_insets(&self) -> bool {
        self.get_insets(-1).as_ref() != Insets::none().as_ref()
            || map_insets(&self.type_max_insets, -1).as_ref() != Insets::none().as_ref()
            || self.display_cutout.is_some() || self.rounded_corners.is_some()
    }
    /// Copies this value with the cutout consumed, retaining the other original references.
    pub fn consume_display_cutout(&self) -> Self {
        Self::new(WindowInsetsArguments {
            insets: (!self.system_window_consumed).then_some(&self.type_insets),
            max_insets: (!self.stable_consumed).then_some(&self.type_max_insets),
            visibility: self.visibility.clone(), is_round: self.is_round,
            always_consume_system_bars: self.always_consume_system_bars,
            suppress_scrim_types: self.suppress_scrim_types, cutout: None,
            corners: self.rounded_corners.clone(), privacy: self.privacy_bounds.clone(),
            shape: self.display_shape.clone(), compat_types: self.compat_types,
            compat_ignore_visibility: self.compat_ignore_visibility })
    }
    /// Consumes both inset maps and consumes the cutout only when selected by the compatibility mask.
    pub fn consume_system_window_insets(&self) -> Self {
        Self::new(WindowInsetsArguments { insets: None, max_insets: None,
            visibility: self.visibility.clone(), is_round: self.is_round,
            always_consume_system_bars: self.always_consume_system_bars,
            suppress_scrim_types: self.suppress_scrim_types,
            cutout: if self.compat_types & 128 != 0 { None } else { self.cutout_copy_argument() },
            corners: self.rounded_corners.clone(), privacy: self.privacy_bounds.clone(),
            shape: self.display_shape.clone(), compat_types: self.compat_types,
            compat_ignore_visibility: self.compat_ignore_visibility })
    }
    /// Original public inset's four ordered nonnegative checks, unlike the
    /// internal insetUnchecked used by Bounds and geometry calculations.
    pub fn inset(&self, insets: [i32; 4]) -> Result<Self, CallbackFailure> {
        for value in insets {
            if value < 0 { return Err(native_throwable_sdk::illegal_argument_message(None)); }
        }
        self.inset_unchecked(insets)
    }
    /// Applies the original internal inset operation without the public nonnegative checks.
    pub fn inset_unchecked(&self, insets: [i32; 4]) -> Result<Self, CallbackFailure> {
        let map = inset_map(&self.type_insets, insets);
        let max_map = inset_map(&self.type_max_insets, insets);
        let cutout = self.cutout_copy_argument().map(|cutout| cutout.inset(insets));
        let corners = Some(match &self.rounded_corners {
            None => Geometry::no_rounded_corners(), Some(corners) => corners.inset_corners(insets)?,
        });
        let privacy = self.privacy_bounds.as_ref().map(|privacy| privacy.inset(insets)).transpose()?;
        Ok(Self::new(WindowInsetsArguments {
            insets: (!self.system_window_consumed).then_some(&map),
            max_insets: (!self.stable_consumed).then_some(&max_map),
            visibility: self.visibility.clone(), is_round: self.is_round,
            always_consume_system_bars: self.always_consume_system_bars,
            suppress_scrim_types: self.suppress_scrim_types, cutout, corners, privacy,
            shape: self.display_shape.clone(), compat_types: self.compat_types,
            compat_ignore_visibility: self.compat_ignore_visibility }))
    }
    /// Original equality intentionally omits the two compatibility fields.
    pub fn equals(&self, other: &Self) -> bool {
        if std::ptr::eq(self, other) { return true; }
        if self.is_round != other.is_round || self.always_consume_system_bars != other.always_consume_system_bars
            || self.suppress_scrim_types != other.suppress_scrim_types
            || self.system_window_consumed != other.system_window_consumed
            || self.stable_consumed != other.stable_consumed || self.cutout_consumed != other.cutout_consumed
            || self.type_insets != other.type_insets || self.type_max_insets != other.type_max_insets { return false; }
        let visibility = *self.visibility.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let other_visibility = *other.visibility.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        visibility == other_visibility && self.display_cutout == other.display_cutout
            && self.rounded_corners == other.rounded_corners && self.privacy_bounds == other.privacy_bounds
            && self.display_shape == other.display_shape
    }
}
/// Maps one original type bit to its slot, preserving the original invalid-type exception.
pub fn type_index(kind: i32) -> Result<usize, CallbackFailure> {
    if kind > 0 && kind <= 512 && kind.count_ones() == 1 { return Ok(kind.trailing_zeros() as usize); }
    Err(native_throwable_sdk::illegal_argument_message(Some(&format!(
        "type needs to be >= FIRST and <= LAST, type={kind}").to_utf16_vec())))
}
/// Original Type.toString's ascending names and ignored unknown bits. Used by
/// the actual Controller's async trace names, not a substituted debug enum.
pub fn types_to_string(types: i32) -> String {
    let names = ["statusBars", "navigationBars", "captionBar", "ime",
        "systemGestures", "mandatorySystemGestures", "tappableElement",
        "displayCutout", "windowDecor", "systemOverlays"];
    let mut result = String::new();
    for (index, name) in names.iter().enumerate() {
        if types & (1 << index) == 0 { continue; }
        if !result.is_empty() { result.push(' '); }
        result.push_str(name);
    }
    result
}
fn map_insets(map: &InsetsMap, types: i32) -> Arc<Insets> {
    let mut result: Option<Arc<Insets>> = None;
    for (index, insets) in map.iter().enumerate() {
        if types & (1 << index) == 0 { continue; }
        let Some(insets) = insets else { continue; };
        result = Some(result.map_or_else(|| insets.clone(), |result| Insets::max(&result, insets)));
    }
    result.unwrap_or_else(Insets::none)
}
fn assign_compat_insets(map: &mut InsetsMap, rect: crate::native_rect::Rect) {
    map[0] = Some(Insets::of(0, rect.top, 0, 0));
    map[1] = Some(Insets::of(rect.left, 0, rect.right, rect.bottom));
}

/// Original insetInsets has this exact comparison to the inset *argument*,
/// rather than the old values. Preserve that Android-14 behavior and identity.
pub fn inset_insets(original: &Arc<Insets>, insets: [i32; 4]) -> Arc<Insets> {
    let result = std::array::from_fn(|index| original.values()[index].wrapping_sub(insets[index]).max(0));
    if result == insets { return original.clone(); }
    Insets::of_array(result)
}
fn inset_map(map: &InsetsMap, insets: [i32; 4]) -> InsetsMap {
    std::array::from_fn(|index| map[index].as_ref().map(|original| inset_insets(original, insets)))
}
