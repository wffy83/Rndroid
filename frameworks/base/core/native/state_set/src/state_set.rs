// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/StateSet.java
//   Copyright (C) 2007 The Android Open Source Project

//! android.util.StateSet.java. The one class-owned cache and its real fixed
//! writable int[] objects remain here; View and Drawable retain those same arrays.
use super::resource_ids as r;
#[cfg(target_os = "android")]
use std::sync::atomic::AtomicI32;
use std::{
    fmt,
    ops::{Deref, DerefMut},
    sync::{Arc, LockResult, Mutex, MutexGuard, OnceLock, PoisonError},
};
/// Window-focused flag in the original StateSet mask.
pub const VIEW_STATE_WINDOW_FOCUSED: i32 = 1;
/// Selected flag in the original StateSet mask.
pub const VIEW_STATE_SELECTED: i32 = 1 << 1;
/// Focused flag in the original StateSet mask.
pub const VIEW_STATE_FOCUSED: i32 = 1 << 2;
/// Enabled flag in the original StateSet mask.
pub const VIEW_STATE_ENABLED: i32 = 1 << 3;
/// Pressed flag in the original StateSet mask.
pub const VIEW_STATE_PRESSED: i32 = 1 << 4;
/// Activated flag in the original StateSet mask.
pub const VIEW_STATE_ACTIVATED: i32 = 1 << 5;
/// Accelerated flag in the original StateSet mask.
pub const VIEW_STATE_ACCELERATED: i32 = 1 << 6;
/// Hovered flag in the original StateSet mask.
pub const VIEW_STATE_HOVERED: i32 = 1 << 7;
/// Drag-can-accept flag in the original StateSet mask.
pub const VIEW_STATE_DRAG_CAN_ACCEPT: i32 = 1 << 8;
/// Drag-hovered flag in the original StateSet mask.
pub const VIEW_STATE_DRAG_HOVERED: i32 = 1 << 9;
/// Same original fixed primitive-array object. Both the member storage and its
/// Core Object lazy hash slot belong to this allocation, never to an Arc alias.
/// Holding table: values / member / original fixed int[] cells / last array hold.
pub struct DrawableStateArray {
    values: Mutex<Box<[u32]>>,
    #[cfg(target_os = "android")]
    identity_hash: AtomicI32,
}
/// A short primitive-cell borrow. The slice can be written, while the physical
/// array allocation and its fixed length cannot be replaced through an alias.
pub struct DrawableStateGuard<'a>(MutexGuard<'a, Box<[u32]>>);
impl Deref for DrawableStateGuard<'_> {
    type Target = [u32];
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl DerefMut for DrawableStateGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
impl DrawableStateGuard<'_> {
    /// Borrows the original fixed cells without retaining the guard past a callback.
    pub fn as_slice(&self) -> &[u32] {
        self
    }
}
impl DrawableStateArray {
    /// Borrows this same fixed array's cells. No cell guard may span foreign or
    /// virtual callbacks; releasing it never runs an object-value destructor.
    pub fn lock(&self) -> LockResult<DrawableStateGuard<'_>> {
        self.values
            .lock()
            .map(DrawableStateGuard)
            .map_err(|error| PoisonError::new(DrawableStateGuard(error.into_inner())))
    }
    #[cfg(target_os = "android")]
    pub(super) fn hash_slot(&self) -> &AtomicI32 {
        &self.identity_hash
    }
}
/// An independent hold on the same original writable drawable-state int[].
pub type DrawableState = Arc<DrawableStateArray>;
/// Original array producer. Moving its fresh cells constructs ONE array identity;
/// Arc cloning and returning the same array never reconstruct its header/hash slot.
pub fn new_drawable_state(values: Vec<u32>) -> DrawableState {
    Arc::new(DrawableStateArray {
        values: Mutex::new(values.into_boxed_slice()),
        #[cfg(target_os = "android")]
        identity_hash: AtomicI32::new(0),
    })
}
/// StateSet is a stateless utility instance; the original hidden constructor is empty.
pub struct StateSet;
impl StateSet {
    /// Original empty hidden constructor; all arrays remain class owned.
    pub fn new() -> Self {
        let _ = native_arrays();
        Self
    }
}
impl Default for StateSet {
    fn default() -> Self {
        Self::new()
    }
}
/// Original initialization/lookup errors, with no guessed native error strings.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GetError {
    /// Generated VIEW_STATE_IDS disagrees with the same framework-res styleable.
    StyleableLength,
    /// Original explicit mask >= array.length IllegalArgumentException.
    InvalidMask,
    /// Original negative physical index, retaining the actual index for AIOOBE.
    NegativeMask(i32),
    /// Original primitive/reference-array allocation failed before class publication.
    Allocation,
}
impl fmt::Display for GetError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StyleableLength => out.write_str(
                "VIEW_STATE_IDs array length does not match ViewDrawableStates style array",
            ),
            Self::InvalidMask => out.write_str("Invalid state set mask"),
            Self::NegativeMask(index) => write!(out, "length=1024; index={index}"),
            Self::Allocation => out.write_str("StateSet array allocation failed"),
        }
    }
}
impl std::error::Error for GetError {}
// All four fields are original class members, not returned-value caches.
// Their holds end with the boot-class process; callers own independent Arc loans.
struct ClassArrays {
    // member / original VIEW_STATE_IDS array / process class lifetime.
    view_ids: DrawableState,
    // member / original VIEW_STATE_SETS outer array and its fixed arrays / process class lifetime.
    sets: Vec<DrawableState>,
    // member / original WILD_CARD array / process class lifetime.
    wildcard: DrawableState,
    // member / original NOTHING array / process class lifetime.
    nothing: DrawableState,
}
// Each slot points to one actual original array. No array registration/global
// identity index exists; all arrays retire with this original process class.
static ARRAYS: OnceLock<Result<ClassArrays, GetError>> = OnceLock::new();
fn allocate<T: Default>(length: usize) -> Result<Vec<T>, GetError> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(length)
        .map_err(|_| GetError::Allocation)?;
    values.resize_with(length, T::default);
    Ok(values)
}
fn build() -> Result<ClassArrays, GetError> {
    let ids = [
        r::STATE_WINDOW_FOCUSED,
        VIEW_STATE_WINDOW_FOCUSED as u32,
        r::STATE_SELECTED,
        VIEW_STATE_SELECTED as u32,
        r::STATE_FOCUSED,
        VIEW_STATE_FOCUSED as u32,
        r::STATE_ENABLED,
        VIEW_STATE_ENABLED as u32,
        r::STATE_PRESSED,
        VIEW_STATE_PRESSED as u32,
        r::STATE_ACTIVATED,
        VIEW_STATE_ACTIVATED as u32,
        r::STATE_ACCELERATED,
        VIEW_STATE_ACCELERATED as u32,
        r::STATE_HOVERED,
        VIEW_STATE_HOVERED as u32,
        r::STATE_DRAG_CAN_ACCEPT,
        VIEW_STATE_DRAG_CAN_ACCEPT as u32,
        r::STATE_DRAG_HOVERED,
        VIEW_STATE_DRAG_HOVERED as u32,
    ];
    let mut view_ids = allocate(ids.len())?;
    view_ids.copy_from_slice(&ids);
    let view_ids = new_drawable_state(view_ids);
    if ids.len() / 2 != r::VIEWDRAWABLESTATES.len() {
        return Err(GetError::StyleableLength);
    }
    let mut ordered = allocate::<u32>(ids.len())?;
    for (i, &state) in r::VIEWDRAWABLESTATES.iter().enumerate() {
        for pair in ids.chunks_exact(2) {
            if pair[0] == state {
                ordered[i * 2] = state;
                ordered[i * 2 + 1] = pair[1];
            }
        }
    }
    let mut sets = Vec::new();
    sets.try_reserve_exact(1 << (ids.len() / 2))
        .map_err(|_| GetError::Allocation)?;
    for mask in 0_i32..(1 << (ids.len() / 2)) {
        let mut values = allocate::<u32>(mask.count_ones() as usize)?;
        let mut pos = 0;
        for pair in ordered.chunks_exact(2) {
            if mask as u32 & pair[1] != 0 {
                values[pos] = pair[0];
                pos += 1;
            }
        }
        sets.push(new_drawable_state(values));
    }
    // These fields initialize AFTER the original static block. They are distinct
    // from each other and from the empty array in VIEW_STATE_SETS[0].
    let wildcard = new_drawable_state(Vec::new());
    let mut nothing = allocate::<u32>(1)?;
    nothing[0] = 0;
    Ok(ClassArrays {
        view_ids,
        sets,
        wildcard,
        nothing: new_drawable_state(nothing),
    })
}
fn arrays() -> Result<&'static ClassArrays, GetError> {
    match ARRAYS.get_or_init(build) {
        Ok(v) => Ok(v),
        Err(e) => Err(*e),
    }
}
fn native_arrays() -> &'static ClassArrays {
    match arrays() {
        Ok(v) => v,
        Err(GetError::Allocation) => {
            std::alloc::handle_alloc_error(std::alloc::Layout::new::<u32>())
        }
        Err(error) => panic!("immutable StateSet framework-res initialization: {error}"),
    }
}
/// Original shared WILD_CARD field; existing pure native facades retain their
/// allocation-fatal policy, while Android API callers use the fallible SDK path.
pub fn wild_card() -> DrawableState {
    native_arrays().wildcard.clone()
}
/// Original shared NOTHING field, whose actual zero cell remains writable.
pub fn nothing() -> DrawableState {
    native_arrays().nothing.clone()
}
/// Original package-owned VIEW_STATE_IDS, retaining the same array after initialization.
pub fn view_state_ids() -> DrawableState {
    native_arrays().view_ids.clone()
}
/// Original hidden get, including explicit upper and physical negative errors.
pub fn get(mask: i32) -> Result<DrawableState, GetError> {
    let arrays = arrays()?;
    if mask >= arrays.sets.len() as i32 {
        return Err(GetError::InvalidMask);
    }
    if mask < 0 {
        return Err(GetError::NegativeMask(mask));
    }
    Ok(arrays.sets[mask as usize].clone())
}
/// Original containsAttribute: a null row ends the outer array; zero in a row
/// is an ordinary value for this method, and negation retains Java int overflow.
pub fn contains_attribute<S: AsRef<[i32]>>(specs: Option<&[Option<S>]>, attr: i32) -> bool {
    let _ = native_arrays();
    if let Some(specs) = specs {
        for spec in specs {
            let Some(spec) = spec else {
                break;
            };
            for &value in spec.as_ref() {
                if value == attr || value.wrapping_neg() == attr {
                    return true;
                }
            }
        }
    }
    false
}
/// Same generated focus attribute; no copied or consumer-private resource IDs.
pub fn contains_focus_attribute<S: AsRef<[i32]>>(specs: Option<&[Option<S>]>) -> bool {
    contains_attribute(specs, r::STATE_FOCUSED as i32)
}
pub(super) fn matches_read<E>(
    spec_len: usize,
    mut spec: impl FnMut(usize) -> Result<i32, E>,
    state_len: usize,
    mut state: impl FnMut(usize) -> Result<i32, E>,
) -> Result<bool, E> {
    for i in 0..spec_len {
        let required = spec(i)?;
        if required == 0 {
            return Ok(true);
        }
        let must = required > 0;
        let wanted = if must {
            required
        } else {
            required.wrapping_neg()
        };
        let mut found = false;
        for j in 0..state_len {
            let value = state(j)?;
            if value == 0 {
                if must {
                    return Ok(false);
                }
                break;
            }
            if value == wanted {
                if !must {
                    return Ok(false);
                }
                found = true;
                break;
            }
        }
        if must && !found {
            return Ok(false);
        }
    }
    Ok(true)
}
#[cfg(target_os = "android")]
pub(super) fn matches_one_read<E>(
    length: usize,
    mut spec: impl FnMut(usize) -> Result<i32, E>,
    state: i32,
) -> Result<bool, E> {
    for i in 0..length {
        let required = spec(i)?;
        if required == 0 {
            return Ok(true);
        }
        if if required > 0 {
            state != required
        } else {
            state == required.wrapping_neg()
        } {
            return Ok(false);
        }
    }
    Ok(true)
}
/// Original nonnull-spec native facade. Android SDK overloads additionally
/// preserve nullable-spec errors and use the same matcher above.
pub fn matches(spec: &[i32], states: Option<&[u32]>) -> bool {
    let _ = native_arrays();
    let Some(states) = states else {
        return spec.is_empty() || spec[0] == 0;
    };
    let result: Result<bool, std::convert::Infallible> = matches_read(
        spec.len(),
        |i| Ok(spec[i]),
        states.len(),
        |i| Ok(states[i] as i32),
    );
    match result {
        Ok(v) => v,
        Err(never) => match never {},
    }
}
#[cfg(target_os = "android")]
pub(super) fn class_wildcard() -> Result<DrawableState, GetError> {
    Ok(arrays()?.wildcard.clone())
}
#[cfg(target_os = "android")]
pub(super) fn class_nothing() -> Result<DrawableState, GetError> {
    Ok(arrays()?.nothing.clone())
}
#[cfg(target_os = "android")]
pub(super) fn initialize() -> Result<(), GetError> {
    arrays().map(|_| ())
}
/// Same generated ID used by original dump's letter dispatch.
#[cfg(target_os = "android")]
pub(super) fn dump_letter(state: i32) -> Option<u16> {
    match state as u32 {
        r::STATE_WINDOW_FOCUSED => Some(87),
        r::STATE_PRESSED => Some(80),
        r::STATE_SELECTED => Some(83),
        r::STATE_FOCUSED => Some(70),
        r::STATE_ENABLED => Some(69),
        r::STATE_CHECKED => Some(67),
        r::STATE_ACTIVATED => Some(65),
        _ => None,
    }
}
