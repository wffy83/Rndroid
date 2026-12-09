// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! android.view.InsetsState's two independent default instances in DisplayContent.
//! Subsequent InsetsSource and DisplayFrames mutations remain at their original call sites.

#[cfg(not(native_framework_libcore))]
extern crate self as native_insets_state;
#[cfg(not(native_framework_libcore))]
extern crate native_display_geometry;
#[cfg(not(native_framework_libcore))]
extern crate native_display_geometry_value_client;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_insets;
#[cfg(not(native_framework_libcore))]
extern crate native_insets_source;
#[cfg(not(native_framework_libcore))]
extern crate native_insets_source_client;
#[cfg(not(native_framework_libcore))]
extern crate native_privacy_indicator_bounds;
#[cfg(not(native_framework_libcore))]
extern crate native_rect;
#[cfg(not(native_framework_libcore))]
extern crate native_window_configuration;
#[cfg(not(native_framework_libcore))]
extern crate native_window_insets;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_display_geometry_value_client::{DefaultCutoutWrapper, Geometry};
use crate::native_insets_source_client::InsetsSource;
use crate::native_privacy_indicator_bounds::PrivacyIndicatorBounds;
use crate::native_rect::Rect;
use std::sync::{Arc,Mutex};
use native_handler_runtime::CallbackFailure;
use crate::native_graphics_insets::Insets;
use crate::native_window_insets::{InsetsMap, WindowInsets, WindowInsetsArguments};
use std::collections::BTreeMap;
mod parcel;
mod sdk_owner;
pub use sdk_owner::InsetsStateObject;

/// Original call-site scalars of the full calculateInsets overload. This is a
/// temporary argument carrier, not cached policy or a second Insets authority.
#[derive(Clone, Copy, Default)]
pub struct WindowInsetsCalculation {
    /// Original display shape's round-screen flag.
    pub is_screen_round: bool,
    /// Original add/relayout result's always-consume-system-bars flag.
    pub always_consume_system_bars: bool,
    /// Original window's soft-input mode used for compatibility insets.
    pub legacy_soft_input_mode: i32,
    /// Original LayoutParams flags used for compatibility insets.
    pub legacy_window_flags: i32,
    /// Original legacy system-UI visibility flags.
    pub legacy_system_ui_flags: i32,
    /// Original LayoutParams window type.
    pub window_type: i32,
    /// Original WindowConfiguration windowing mode.
    pub windowing_mode: i32,
}

// WindowLayout.java's package-private static final int coordinates are
// compile-time inlined at this original InsetsState consumer, not shared state.
const MIN_X: i32 = -100_000;
const MIN_Y: i32 = -100_000;
const MAX_X: i32 = 100_000;
const MAX_Y: i32 = 100_000;

/// One mutable InsetsState object. Its field initializers run in the Java source order;
/// references to the three static display-geometry defaults come from their shared owner.
#[allow(dead_code)] // The first field reads occur in DisplayFrames.update after base info.
pub struct InsetsState {
    display_frame: Rect,
    display_cutout: DefaultCutoutWrapper,
    rounded_corner_frame: Rect,
    rounded_corners: Option<Geometry>,
    privacy_indicator_bounds: Option<Arc<PrivacyIndicatorBounds>>,
    display_shape: Option<Geometry>,
    // SparseArray is initially empty. A source only enters through the later
    // InsetsSource getOrCreate path; no source or visibility is manufactured here.
    sources: Vec<(i32, InsetsSource)>,
}

impl InsetsState {
    /// Original scale, in field order, then descending source-ID order. Cutout
    /// and shape always replace their immutable values; corners/privacy retain
    /// identity at one. No geometry parser or default value is sampled here.
    pub fn scale(&mut self, scale: f32) -> Result<(), CallbackFailure> {
        self.display_frame.scale(scale);
        let cutout = unsafe { crate::native_display_geometry::display_cutout_scale(
            self.display_cutout.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .as_owner_handle(), scale) };
        self.display_cutout.set_inner(unsafe {
            crate::native_display_geometry_value_client::DefaultCutout::adopt(cutout)
        });
        let corners = unsafe { crate::native_display_geometry::rounded_corners_scale(
            self.rounded_corners.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .as_owner_handle(), scale) }?;
        self.rounded_corners = Some(unsafe { Geometry::adopt(corners.cast_mut(), 1) }
            .expect("RoundedCorners.scale owner allocation"));
        self.rounded_corner_frame.scale(scale);
        self.privacy_indicator_bounds = Some(self.privacy_indicator_bounds.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.scale(scale)?);
        let shape = unsafe { crate::native_display_geometry::display_shape_set_scale(
            self.display_shape.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .as_owner_handle(), scale) };
        self.display_shape = Some(unsafe { Geometry::adopt(shape.cast_mut(), 0) }
            .expect("DisplayShape.setScale owner allocation"));
        for (_, source) in self.sources.iter().rev() {
            unsafe { crate::native_insets_source::source_scale_frames(source.as_handle(), scale); }
        }
        Ok(())
    }

    /// Original copy constructor. A shallow copy retains each same source,
    /// whereas copySources=true creates distinct source allocations.
    pub fn copy_of(other: &Self, copy_sources: bool) -> Self {
        let mut state = Self::new();
        state.set(other, copy_sources);
        state
    }

    /// Original sourceSize on this state's SparseArray.
    pub fn source_size(&self) -> usize { self.sources.len() }

    /// Retains the actual source at the caller's already-checked live index.
    /// It is not a source copy; current callers hold the enclosing Android lock.
    pub fn source_at(&self, index: usize) -> InsetsSource { self.sources[index].1.clone() }

    /// Original removeSourceAt; the caller has checked the current source index.
    pub fn remove_source_at(&mut self, index: usize) { self.sources.remove(index); }

    /// Original addSource uses the source's own retained ID, not its type or
    /// an ID reconstructed at the caller. Replacing a key retains this exact object.
    pub fn add_source(&mut self, source: InsetsSource) {
        let id = unsafe { crate::native_insets_source::source_id(source.as_handle()) };
        match self.sources.binary_search_by_key(&id, |(id, _)| *id) {
            Ok(index) => self.sources[index] = (id, source),
            Err(index) => self.sources.insert(index, (id, source)),
        }
    }

    /// Original set(other, types). Geometry always changes; zero types leaves
    /// existing sources alone, and nonselected source types are not cleared.
    pub fn set_for_types(&mut self, other: &Self, types: i32) {
        self.display_frame = other.display_frame;
        self.display_cutout.set(&other.display_cutout);
        self.rounded_corners = other.rounded_corners.clone();
        self.rounded_corner_frame = other.rounded_corner_frame;
        self.privacy_indicator_bounds = other.privacy_indicator_bounds.clone();
        self.display_shape = other.display_shape.clone();
        if types == 0 { return; }
        for index in (0..self.sources.len()).rev() {
            if self.sources[index].1.source_type() & types != 0 { self.sources.remove(index); }
        }
        for (_, source) in other.sources.iter().rev() {
            if source.source_type() & types != 0 { self.add_source(source.clone()); }
        }
    }

    /// Original rounded-corner frame Rect, independent of mDisplayFrame.
    pub fn set_rounded_corner_frame(&mut self, frame: Rect) { self.rounded_corner_frame = frame; }

    /// Original equals(other, false, false), including SparseArray key/value comparison.
    pub fn equals(&self, other: &Self) -> Result<bool, CallbackFailure> {
        self.equals_excluding(other, false, false)
    }
    /// Original equals flags: preserve its two independent source cursors and
    /// tail conditions, not a filtered-vector comparison that changes empty tails.
    pub fn equals_excluding(&self, other: &Self, excluding_caption: bool,
        exclude_invisible_ime: bool) -> Result<bool, CallbackFailure> {
        if std::ptr::eq(self, other) { return Ok(true); }
        if self.display_frame != other.display_frame { return Ok(false); }
        let cutout = self.display_cutout.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if Some(cutout) != other.display_cutout.get() { return Ok(false); }
        let corners = self.rounded_corners.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if Some(corners) != other.rounded_corners.as_ref() { return Ok(false); }
        if self.rounded_corner_frame != other.rounded_corner_frame { return Ok(false); }
        let privacy = self.privacy_indicator_bounds.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if Some(privacy) != other.privacy_indicator_bounds.as_ref() { return Ok(false); }
        let shape = self.display_shape.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if Some(shape) != other.display_shape.as_ref() { return Ok(false); }
        if !excluding_caption && !exclude_invisible_ime {
            return Ok(self.sources.len() == other.sources.len()
            && self.sources.iter().zip(&other.sources)
                .all(|((id, source), (other_id, other_source))|
                    id == other_id && source.equals(other_source)));
        }
        let first_size = self.sources.len();
        let second_size = other.sources.len();
        let (mut first_index, mut second_index) = (0, 0);
        let excluded = |source: &InsetsSource| excluding_caption && source.source_type() == 4
            || exclude_invisible_ime && source.source_type() == 8
                && !unsafe { crate::native_insets_source::source_is_visible(source.as_handle()) };
        while first_index < first_size && second_index < second_size {
            let mut first = self.sources.get(first_index).map(|(_, source)| source);
            while first.map_or(false, excluded) {
                first_index += 1;
                first = self.sources.get(first_index).map(|(_, source)| source);
            }
            let mut second = other.sources.get(second_index).map(|(_, source)| source);
            while second.map_or(false, excluded) {
                second_index += 1;
                second = other.sources.get(second_index).map(|(_, source)| source);
            }
            let equal = match (first, second) {
                (None, None) => true,
                (Some(first), Some(second)) => first.equals(second),
                _ => false,
            };
            if !equal { return Ok(false); }
            first_index += 1;
            second_index += 1;
        }
        Ok(first_index >= first_size && second_index >= second_size)
    }

    /// Original set(other, copySources) between independent InsetsState objects. Geometry
    /// and privacy values retain the same object; sources either retain or deep-copy as requested.
    /// The existing wrapper/Rect fields are updated in Java order, before clearing sources.
    pub fn set(&mut self, other: &Self, copy_sources: bool) {
        self.display_frame = other.display_frame;
        self.display_cutout.set(&other.display_cutout);
        self.rounded_corners = other.rounded_corners.clone();
        self.rounded_corner_frame = other.rounded_corner_frame;
        self.privacy_indicator_bounds = other.privacy_indicator_bounds.clone();
        self.display_shape = other.display_shape.clone();
        self.sources.clear();
        for (id, source) in &other.sources {
            self.sources.push((*id, if copy_sources { source.copy() } else { source.clone() }));
        }
    }

    /// Runs the original no-argument constructor after all six field initializers.
    pub fn new() -> Self {
        let display_frame = Rect::default();
        let display_cutout = DefaultCutoutWrapper::new();
        let rounded_corner_frame = Rect::default();
        let rounded_corners = Some(Geometry::no_rounded_corners());
        let privacy_indicator_bounds = Some(Arc::new(PrivacyIndicatorBounds::new()));
        let display_shape = Some(Geometry::none_shape());
        let sources = Vec::new();
        Self { display_frame, display_cutout, rounded_corner_frame, rounded_corners,
            privacy_indicator_bounds, display_shape, sources }
    }

    /// Returns the same default cutout identity currently held by this state.
    pub fn display_cutout(&self) -> Option<&crate::native_display_geometry_value_client::DefaultCutout> {
        self.display_cutout.get()
    }

    /// Returns the current rounded-corners object, not a resource reread.
    pub fn rounded_corners(&self) -> Option<&Geometry> { self.rounded_corners.as_ref() }

    /// Retains the current privacy bounds object.
    pub fn privacy_indicator_bounds(&self) -> Option<Arc<PrivacyIndicatorBounds>> {
        self.privacy_indicator_bounds.clone()
    }

    /// Mutates the original independent mDisplayFrame Rect.
    pub fn set_display_frame(&mut self, frame: Rect) { self.display_frame = frame; }

    /// InsetsState.getDisplayFrame returns this object's retained Rect value.
    pub fn display_frame(&self) -> Rect { self.display_frame }

    /// API-34 InsetsState.calculateInsets(frame, types, ignoreVisibility), retaining the
    /// SparseArray's descending-ID traversal and per-side Insets.max fold. The current
    /// DisplayFrames producer creates display-cutout sources on this same state object.
    pub fn calculate_insets(&self, frame: Rect, types: i32,
        ignore_visibility: bool) -> [i32; 4] {
        let mut insets = [0_i32; 4];
        let relative = [frame.left, frame.top, frame.right, frame.bottom];
        for (_, source) in self.sources.iter().rev() {
            if source.source_type() & types == 0 { continue; }
            let contribution = source.calculate_insets(relative, ignore_visibility);
            for (value, candidate) in insets.iter_mut().zip(contribution) {
                *value = (*value).max(candidate);
            }
        }
        insets
    }

    /// Original full InsetsState.calculateInsets. Sparse sources are visited
    /// descending by ID, with visibility overwrite (not OR) and mandatory/
    /// caption public-type aliases. Max insets never include IME.
    pub fn calculate_window_insets(&self, frame: Rect, ignoring_visibility: Option<&Self>,
        calculation: WindowInsetsCalculation, mut id_side_map: Option<&mut BTreeMap<i32, i32>>)
        -> Result<WindowInsets, CallbackFailure> {
        let mut map = crate::native_window_insets::empty_map();
        let mut max_map = crate::native_window_insets::empty_map();
        let mut visible = [false; crate::native_window_insets::TYPE_SIZE];
        let mut suppress_scrim_types = 0;
        for (_, source) in self.sources.iter().rev() {
            if unsafe { crate::native_insets_source::source_flags(source.as_handle()) } & 1 != 0 {
                suppress_scrim_types |= source.source_type();
            }
            Self::process_source(source, frame, false, &mut map,
                id_side_map.as_deref_mut(), Some(&mut visible))?;
            if source.source_type() != 8 {
                let max_source = match ignoring_visibility {
                    Some(state) => state.peek_source(unsafe { crate::native_insets_source::source_id(source.as_handle()) }),
                    None => Some(source),
                };
                let Some(max_source) = max_source else { continue; };
                Self::process_source(max_source, frame, true, &mut max_map, None, None)?;
            }
        }
        let mut compat_types = 519 | 128;
        if calculation.legacy_soft_input_mode & 0xf0 == 0x10 { compat_types |= 8; }
        if calculation.legacy_window_flags & 0x400 != 0 { compat_types &= !1; }
        if Self::clears_compat_insets(calculation.window_type, calculation.legacy_window_flags,
            calculation.windowing_mode) && !calculation.always_consume_system_bars {
            compat_types = 0;
        }
        // Java new initializes the WindowInsets class before evaluating the
        // geometry constructor arguments; its one CONSUMED reference remains shared.
        let _class = WindowInsets::consumed();
        let cutout = self.calculate_relative_cutout(Some(frame))?;
        let corners = self.calculate_relative_rounded_corners(Some(frame))?;
        let privacy = self.calculate_relative_privacy_bounds(Some(frame))?;
        let shape = self.calculate_relative_display_shape(Some(frame))?;
        Ok(WindowInsets::new(WindowInsetsArguments { insets: Some(&map), max_insets: Some(&max_map),
            visibility: Arc::new(std::sync::Mutex::new(visible)),
            is_round: calculation.is_screen_round,
            always_consume_system_bars: calculation.always_consume_system_bars,
            suppress_scrim_types, cutout, corners, privacy, shape, compat_types,
            compat_ignore_visibility: calculation.legacy_system_ui_flags & 0x100 != 0 }))
    }
    fn process_source(source: &InsetsSource, frame: Rect, ignore_visibility: bool,
        map: &mut InsetsMap, mut sides: Option<&mut BTreeMap<i32, i32>>,
        mut visible: Option<&mut [bool; crate::native_window_insets::TYPE_SIZE]>)
        -> Result<(), CallbackFailure> {
        let insets = Insets::of_array(source.calculate_insets(
            [frame.left, frame.top, frame.right, frame.bottom], ignore_visibility));
        let kind = source.source_type();
        Self::process_public_type(source, kind, &insets, map,
            sides.as_deref_mut(), visible.as_deref_mut())?;
        if kind == 32 {
            Self::process_public_type(source, 16, &insets, map,
                sides.as_deref_mut(), visible.as_deref_mut())?;
        }
        if kind == 4 {
            for kind in [16, 32, 64] {
                Self::process_public_type(source, kind, &insets, map,
                    sides.as_deref_mut(), visible.as_deref_mut())?;
            }
        }
        Ok(())
    }
    fn process_public_type(source: &InsetsSource, kind: i32, insets: &Arc<Insets>,
        map: &mut InsetsMap, sides: Option<&mut BTreeMap<i32, i32>>,
        visible: Option<&mut [bool; crate::native_window_insets::TYPE_SIZE]>)
        -> Result<(), CallbackFailure> {
        let index = crate::native_window_insets::type_index(kind)?;
        map[index] = Some(match &map[index] {
            None => insets.clone(), Some(old) => Insets::max(old, insets),
        });
        if let Some(visible) = visible {
            visible[index] = unsafe { crate::native_insets_source::source_is_visible(source.as_handle()) };
        }
        if let Some(sides) = sides {
            let side = if insets.as_ref() == Insets::none().as_ref() { 4 }
                else if insets.left != 0 { 0 } else if insets.top != 0 { 1 }
                else if insets.right != 0 { 2 } else if insets.bottom != 0 { 3 } else { 5 };
            if side != 5 { sides.insert(unsafe { crate::native_insets_source::source_id(source.as_handle()) }, side); }
        }
        Ok(())
    }
    fn relative_insets(&self, frame: Rect) -> [i32; 4] {
        [frame.left.wrapping_sub(self.display_frame.left), frame.top.wrapping_sub(self.display_frame.top),
            self.display_frame.right.wrapping_sub(frame.right), self.display_frame.bottom.wrapping_sub(frame.bottom)]
    }
    fn calculate_relative_cutout(&self, frame: Option<Rect>)
        -> Result<Option<crate::native_display_geometry_value_client::DefaultCutout>, CallbackFailure> {
        let raw = self.display_cutout.get();
        if frame == Some(self.display_frame) { return Ok(raw.cloned()); }
        let Some(frame) = frame else { return Ok(Some(Default::default())); };
        let insets = self.relative_insets(frame);
        let raw = raw.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if insets.iter().zip(raw.safe_insets()).all(|(inset, safe)| *inset >= safe) {
            return Ok(Some(Default::default()));
        }
        Ok(Some(raw.inset(insets)))
    }
    fn calculate_relative_rounded_corners(&self, frame: Option<Rect>)
        -> Result<Option<Geometry>, CallbackFailure> {
        let Some(frame) = frame else { return Ok(Some(Geometry::no_rounded_corners())); };
        let mut corner_frame = self.rounded_corner_frame;
        for (_, source) in self.sources.iter().rev() {
            if unsafe { crate::native_insets_source::source_rounded_corner_frame(source.as_handle()) } {
                corner_frame.inset(source.calculate_insets(
                    [corner_frame.left, corner_frame.top, corner_frame.right, corner_frame.bottom], false));
            }
        }
        if !corner_frame.is_empty() && corner_frame != self.display_frame {
            let corners = self.rounded_corners.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            return Ok(Some(corners.inset_corners_with_frame(frame, corner_frame)?));
        }
        if self.display_frame == frame { return Ok(self.rounded_corners.clone()); }
        let corners = self.rounded_corners.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Some(corners.inset_corners(self.relative_insets(frame))?))
    }
    fn calculate_relative_privacy_bounds(&self, frame: Option<Rect>)
        -> Result<Option<Arc<PrivacyIndicatorBounds>>, CallbackFailure> {
        if frame == Some(self.display_frame) { return Ok(self.privacy_indicator_bounds.clone()); }
        let Some(frame) = frame else { return Ok(None); };
        let privacy = self.privacy_indicator_bounds.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Some(privacy.inset(self.relative_insets(frame))?))
    }
    fn calculate_relative_display_shape(&self, frame: Option<Rect>)
        -> Result<Option<Geometry>, CallbackFailure> {
        if frame == Some(self.display_frame) { return Ok(self.display_shape.clone()); }
        let Some(frame) = frame else { return Ok(Some(Geometry::none_shape())); };
        let shape = self.display_shape.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Some(shape.set_shape_offset(frame.left.wrapping_neg(), frame.top.wrapping_neg())))
    }
    /// Original frame controllability uses complete source width/height, not
    /// source type, visibility, containment or positive-insets approximations.
    pub fn calculate_uncontrollable_insets_from_frame(&self, frame: Rect) -> i32 {
        let mut blocked = 0;
        for (_, source) in self.sources.iter().rev() {
            let insets = source.calculate_insets([frame.left, frame.top, frame.right, frame.bottom], true);
            let source_frame = unsafe { crate::native_insets_source::source_frame(source.as_handle()) };
            let width = source_frame[2].wrapping_sub(source_frame[0]);
            let height = source_frame[3].wrapping_sub(source_frame[1]);
            if !(insets[0] == width || insets[2] == width || insets[1] == height || insets[3] == height) {
                blocked |= source.source_type();
            }
        }
        blocked
    }
    /// Original compatibility-insets exclusion for layout-no-limits windows,
    /// except wallpaper, system-error and multi-window configurations.
    pub fn clears_compat_insets(window_type: i32, window_flags: i32, windowing_mode: i32) -> bool {
        window_flags & 0x200 != 0 && window_type != 2013 && window_type != 2010
            && !crate::native_window_configuration::WindowConfiguration::in_multi_window_mode(windowing_mode)
    }
    /// Original visible-insets overload, including its early clear-compat
    /// return before source reads and per-source nullable visible-frame choice.
    pub fn calculate_visible_insets(&self, frame: Rect, window_type: i32, windowing_mode: i32,
        soft_input_mode: i32, window_flags: i32) -> Arc<Insets> {
        if Self::clears_compat_insets(window_type, window_flags, windowing_mode) { return Insets::none(); }
        let types = if soft_input_mode & 0xf0 != 0x30 { 519 | 8 } else { 519 };
        let mut insets = Insets::none();
        for (_, source) in self.sources.iter().rev() {
            if source.source_type() & types == 0 { continue; }
            let contribution = unsafe { crate::native_insets_source::source_calculate_visible_insets(
                source.as_handle(), [frame.left, frame.top, frame.right, frame.bottom]) };
            insets = Insets::max(&Insets::of_array(contribution), &insets);
        }
        insets
    }

    /// Original requested-visible-types overload. Filtering uses the supplied mask,
    /// not source visibility; each included source is calculated ignoring visibility.
    pub fn calculate_requested_visible_insets(&self, frame: Rect, types: i32,
        requested_visible_types: i32) -> [i32; 4] {
        self.calculate_insets(frame, types & requested_visible_types, true)
    }

    /// Borrows the same InsetsSource mapped at this ID without creating or copying it.
    pub fn peek_source(&self, id: i32) -> Option<&InsetsSource> {
        self.sources.binary_search_by_key(&id, |(source_id, _)| *source_id)
            .ok().map(|index| &self.sources[index].1)
    }

    /// Original source visibility lookup, using defaultVisible only when the ID is absent.
    pub fn is_source_or_default_visible(&self, id: i32, kind: i32) -> bool {
        match self.peek_source(id) {
            Some(source) => unsafe { crate::native_insets_source::source_is_visible(source.as_handle()) },
            None => (kind & !(1 << 3)) != 0,
        }
    }

    /// Mutates the original ParcelableWrapper to the same shared NO_CUTOUT.
    pub fn set_default_display_cutout(&mut self) {
        self.display_cutout.set_default();
    }
    /// Original setDisplayCutout updates this same ParcelableWrapper inner reference.
    pub fn set_display_cutout(&mut self, cutout: crate::native_display_geometry_value_client::DefaultCutout) {
        self.display_cutout.set_inner(cutout);
    }

    /// Assigns the original rounded-corners object.
    pub fn set_rounded_corners(&mut self, corners: Geometry) { self.rounded_corners = Some(corners); }

    /// Assigns the original privacy bounds object.
    pub fn set_privacy_indicator_bounds(&mut self, bounds: Arc<PrivacyIndicatorBounds>) {
        self.privacy_indicator_bounds = Some(bounds);
    }

    /// Assigns the original display-shape object.
    pub fn set_display_shape(&mut self, shape: Geometry) { self.display_shape = Some(shape); }

    /// Original getDisplayCutoutSafe with its initial unbounded Rect followed by
    /// the same immutable safe Insets, including an actual value restored from Parcel.
    pub fn get_default_display_cutout_safe(&self, out: &mut Rect) -> Result<(), CallbackFailure> {
        *out = Rect { left: MIN_X, top: MIN_Y, right: MAX_X, bottom: MAX_Y };
        let cutout = self.display_cutout.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !cutout.is_empty() {
            let [left, top, right, bottom] = cutout.safe_insets();
            if left > 0 { out.left = self.display_frame.left.wrapping_add(left); }
            if top > 0 { out.top = self.display_frame.top.wrapping_add(top); }
            if right > 0 { out.right = self.display_frame.right.wrapping_sub(right); }
            if bottom > 0 { out.bottom = self.display_frame.bottom.wrapping_sub(bottom); }
        }
        Ok(())
    }

    /// Removes an original source ID, if one exists; default displays have none.
    pub fn remove_source(&mut self, id: i32) {
        if let Some(index) = self.sources.iter().position(|(source_id, _)| *source_id == id) {
            self.sources.remove(index);
        }
    }

    /// Original SparseArray getOrCreateSource, preserving ascending ID order.
    pub fn get_or_create_display_cutout_source(&mut self, id: i32) -> &InsetsSource {
        self.get_or_create_source(id, 128)
    }

    /// Same original source map, reached by InsetsStateController.getImeSourceProvider.
    pub fn get_or_create_ime_source(&mut self, id: i32) -> &InsetsSource {
        self.get_or_create_source(id, 8)
    }

    /// Original getOrCreateSource: an existing ID keeps the same source/type.
    pub fn get_or_create_source(&mut self, id: i32, kind: i32) -> &InsetsSource {
        match self.sources.binary_search_by_key(&id, |(source_id, _)| *source_id) {
            Ok(index) => &self.sources[index].1,
            Err(index) => {
                self.sources.insert(index, (id, InsetsSource::new(id, kind)));
                &self.sources[index].1
            }
        }
    }
}

impl Default for InsetsState {
    fn default() -> Self { Self::new() }
}

impl InsetsState {
    /// Original dump over the SAME shared mutable State. Each reference is
    /// captured at its original line, then Rust storage is released before
    /// geometry, source formatting or the concrete caller's println. No full
    /// State snapshot, new owner or writer/Record back-edge is introduced.
    pub fn dump_shared_original(state:&Arc<Mutex<Self>>,prefix:&[u16],
        println:&mut dyn FnMut(&[u16])->Result<(),CallbackFailure>)->Result<(),CallbackFailure>{
        fn emit(prefix:&[u16],name:&str,value:&[u16],
            println:&mut dyn FnMut(&[u16])->Result<(),CallbackFailure>)->Result<(),CallbackFailure>{
            let mut text=prefix.to_vec();text.extend(name.encode_utf16());text.extend_from_slice(value);println(&text)
        }
        emit(prefix,"InsetsState",&[],println)?;
        let mut inner=prefix.to_vec();inner.extend("  ".encode_utf16());
        let frame=state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).display_frame;
        emit(&inner,"mDisplayFrame=",&frame.to_string_native().to_utf16_vec(),println)?;
        let cutout=state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).display_cutout.get().cloned();
        let cutout=match cutout{Some(cutout)=>cutout.diagnostic_text()?,None=>"null".to_utf16_vec()};
        emit(&inner,"mDisplayCutout=",&cutout,println)?;
        let corners=state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).rounded_corners.clone();
        let corners=match corners{Some(corners)=>corners.diagnostic_text()?,None=>"null".to_utf16_vec()};
        emit(&inner,"mRoundedCorners=",&corners,println)?;
        let frame=state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).rounded_corner_frame;
        emit(&inner,"mRoundedCornerFrame=",&frame.to_string_native().to_utf16_vec(),println)?;
        let bounds=state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).privacy_indicator_bounds.clone();
        let bounds=match bounds{Some(bounds)=>bounds.diagnostic_text()?,None=>"null".to_utf16_vec()};
        emit(&inner,"mPrivacyIndicatorBounds=",&bounds,println)?;
        let shape=state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).display_shape.clone();
        let shape=match shape{Some(shape)=>shape.diagnostic_text()?,None=>"null".to_utf16_vec()};
        emit(&inner,"mDisplayShape=",&shape,println)?;
        let count=state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).sources.len();
        inner.extend("  ".encode_utf16());
        for index in 0..count{
            let (source,length)={let state=state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (state.sources.get(index).map(|entry|entry.1.clone()),state.sources.len())};
            let source=source.ok_or_else(||native_throwable_sdk::array_index_out_of_bounds_message(Some(
                &format!("length={length}; index={index}").to_utf16_vec())))?;
            // SAFETY: this same retained typed Source is live to the end of the
            // synchronous owner call; no parent/state field loan crosses it.
            let text=unsafe{crate::native_insets_source::source_dump_line(source.as_handle(),&inner)};
            println(&text)?;
        }
        Ok(())
    }
}
