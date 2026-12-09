// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ColorStateList value ownership and valueOf weak cache, shared across consumer images.
//! ResourcesImpl retains complex-color cache authority; XML inflation owns retained theme attrs.
#![deny(warnings)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_color_state_list;
#[cfg(not(native_framework_libcore))]
extern crate native_internal_graphics_color_utils;
#[cfg(not(native_framework_libcore))]
extern crate native_state_set;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
mod color_state_list_abi;
mod color_state_list_inflate;
mod color_state_list_parcel;
pub use color_state_list_parcel::{create_from_parcel, write_to_parcel};
pub use color_state_list_parcel::{read_fields_from_parcel, write_fields_to_parcel};
#[cfg(not(native_framework_libcore))]
pub use color_state_list_inflate::{inflate_complex_from_borrowed_source, inflate_from_borrowed_source};
#[cfg(native_framework_libcore)]
pub(crate) use color_state_list_inflate::inflate_complex;
use color_state_list_abi::{NativeColorEntry, NativeColorFacts};
use native_framework_resources::{typed_array, PackageResourcesError, StyledResourceValue};
use std::sync::LazyLock;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, Weak};

type StateSpecs = Arc<[Option<Vec<i32>>]>;

// ColorStateList.EMPTY is shared by every valueOf result, independently of the weak cache.
static EMPTY: LazyLock<StateSpecs> = LazyLock::new(|| vec![Some(Vec::new())].into());
static CACHE: Mutex<BTreeMap<i32, Weak<ColorStateList>>> = Mutex::new(BTreeMap::new());

/// Same original ColorStateList instance. Its fields and shared valueOf cache stay
/// in this owner; in-platform Rust consumers borrow it directly instead of its C SDK.
pub struct ColorStateList {
    states: StateSpecs,
    colors: Option<Vec<u32>>,
    default_color: u32,
    is_opaque: bool,
    // Java's private copy clones only the int[][] outer array. extractThemeAttrs(scrap)
    // may reuse/mutate an inner int[]; keep that exact alias without holding a Rust data
    // guard across a Theme/Resources callback.
    theme_attrs: Option<Vec<Option<Arc<Mutex<Vec<u32>>>>>>,
    changing_configurations: u32,
    base_changing_configurations: AtomicU32,
}

impl ColorStateList {
    /// Original getColors view, for synchronous in-platform callers. Nullable
    /// malformed input stays null; no second colour array is allocated here.
    pub fn colors(&self) -> Option<&[u32]> { self.colors.as_deref() }
    fn new(states: StateSpecs, colors: Vec<u32>) -> Self {
        // Only the original inflation/valueOf/entry-pair constructors use this
        // private fast constructor; each supplies N nonnull rows and N colours.
        Self::new_original(states, Some(colors)).expect("original resource state/color pairs")
    }
    fn new_original(states: StateSpecs, colors: Option<Vec<u32>>)
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        let mut result = Self {
            states,
            colors,
            default_color: 0xffff_0000,
            is_opaque: true,
            theme_attrs: None,
            changing_configurations: 0,
            base_changing_configurations: AtomicU32::new(0),
        };
        result.on_colors_changed()?;
        Ok(result)
    }

    fn on_colors_changed(&mut self) -> Result<(), native_handler_runtime::CallbackFailure> {
        // onColorsChanged: empty lists use RED; otherwise the first color, overridden by the
        // last empty state specification. A zero-terminated nonempty spec is not an empty spec.
        let mut default_color = 0xffff_0000;
        let mut is_opaque = true;
        if !self.states.is_empty() {
            default_color = self.color_at(0)?;
            for index in (1..self.states.len()).rev() {
                if self.states[index].as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_empty() {
                    default_color = self.color_at(index)?;
                    break;
                }
            }
            for index in 0..self.states.len() {
                if self.color_at(index)? >> 24 != 0xff { is_opaque = false; break; }
            }
        }
        self.default_color = default_color;
        self.is_opaque = is_opaque;
        Ok(())
    }

    fn value_of(color: u32) -> Arc<Self> {
        // This lock and weak map exist only in the ColorStateList owner image, never clients.
        let mut cache = CACHE.lock().unwrap_or_else(|poison| poison.into_inner());
        if let Some(value) = cache.get(&(color as i32)).and_then(Weak::upgrade) {
            return value;
        }
        cache.remove(&(color as i32));
        // Weak-value pruning removes only expired entries, not live list instances.
        cache.retain(|_, value| value.strong_count() != 0);
        let value = Arc::new(Self::new(Arc::clone(&EMPTY), vec![color]));
        cache.insert(color as i32, Arc::downgrade(&value));
        value
    }

    fn color_at(&self, index: usize) -> Result<u32, native_handler_runtime::CallbackFailure> {
        let colors = self.colors.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        colors.get(index).copied().ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(Some(
            &format!("length={}; index={index}", colors.len()).to_utf16_vec())))
    }
    fn is_stateful(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        if self.states.is_empty() { return Ok(false); }
        Ok(!self.states[0].as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_empty())
    }
    fn color_for_state(&self, states: Option<&[u32]>, fallback: u32)
        -> Result<u32, native_handler_runtime::CallbackFailure> {
        for (index, spec) in self.states.iter().enumerate() {
            let matched = match spec {
                None if states.is_none() => true,
                None => return Err(native_throwable_sdk::null_pointer_failure()),
                Some(spec) => crate::native_state_set::matches(spec, states),
            };
            if matched {
                return self.color_at(index);
            }
        }
        Ok(fallback)
    }
}

fn retain(value: Arc<ColorStateList>) -> *mut c_void {
    Box::into_raw(Box::new(value)).cast()
}

/// Original ColorStateList object identity across two distinct retention handles.
/// No comparison of list contents or retention-wrapper addresses replaces reference identity.
///
/// # Safety
/// Both handles belong to this owner and their real leases remain alive for the call.
pub unsafe fn same_instance_borrowed(left: *const c_void, right: *const c_void) -> bool {
    Arc::ptr_eq(&*left.cast::<Arc<ColorStateList>>(), &*right.cast::<Arc<ColorStateList>>())
}

/// Original ColorStateList.hasFocusStateSpecified over this SAME immutable
/// state-spec object. No cache, scalar metadata or reconstructed list replaces it.
/// # Safety
/// value is this owner's retained ColorStateList handle, live throughout.
pub unsafe fn has_focus_state_specified_borrowed(value: *const c_void) -> bool {
    let value = &*value.cast::<Arc<ColorStateList>>();
    crate::native_state_set::contains_focus_attribute(Some(value.states.as_ref()))
}

/// ConstantState.newInstance(Resources, Theme) on this original ColorStateList owner.
/// The caller supplies the same Theme's original resolveAttributes and ResourcesImpl loader;
/// no Theme state, cache, or ColorStateList layout crosses this same-platform Rust boundary.
///
/// # Safety
/// `value` borrows a live retention handle produced by this owner for the whole call. The
/// returned handle is one independently owned reference and must be adopted/released once.
pub unsafe fn obtain_for_theme_borrowed(
    value: *const c_void,
    mut resolve: impl FnMut(&[u32], &[u32]) -> Result<Vec<StyledResourceValue>, PackageResourcesError>,
    mut load_color: impl FnMut(&StyledResourceValue) -> Result<u32, PackageResourcesError>,
) -> Result<*mut c_void, PackageResourcesError> {
    let original = &*value.cast::<Arc<ColorStateList>>();
    let Some(original_attributes) = original.theme_attrs.as_ref() else {
        return Ok(retain(original.clone()));
    };
    // The private Java copy constructor shares state specifications and inner attr arrays,
    // clones the colors and outer attr array, and copies only the list configuration mask.
    let mut copy = ColorStateList::new(original.states.clone(), original.colors.as_ref()
        .expect("original themed XML colors are nonnull").clone());
    copy.changing_configurations = original.changing_configurations;
    copy.theme_attrs = Some(original_attributes.clone());
    let attributes = copy.theme_attrs.as_mut().expect("copied theme attributes");
    let mut unresolved = false;
    for (index, row) in attributes.iter_mut().enumerate() {
        let Some(scrap) = row.as_ref().cloned() else { continue };
        let previous = scrap.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let styled = resolve(&previous, &[0x010101a5, 0x0101031f, 0x01010647])?;
        if styled.len() != 3 || previous.len() != 3 {
            return Err(PackageResourcesError::Bridge(
                "ColorStateList theme attribute count mismatch".to_owned(),
            ));
        }
        let default_alpha = if previous[0] != 0 {
            (copy.colors.as_ref().expect("themed XML colors")[index] >> 24) as f32 / 255.0_f32
        } else {
            1.0_f32
        };
        let mut values: Vec<_> = styled
            .iter()
            .map(|value| typed_array::AttributeValue {
                data_type: u32::from(value.data_type()),
                data: value.data(),
                native_configurations: value.changing_configurations(),
            })
            .collect();
        *row = typed_array::extract_theme_attrs(&mut values).map(|values| {
            // Original extractThemeAttrs reuses the shared same-length int[] only when an
            // unresolved nonzero attribute exists; null does not clear the original array.
            scrap
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .copy_from_slice(&values);
            scrap
        });
        unresolved |= row.is_some();
        // Extraction precedes getters, exactly as in the original applyTheme.
        let base =
            typed_array::get_color(values[0], copy.colors.as_ref().expect("themed XML colors")[index], || load_color(&styled[0]))?;
        let alpha = typed_array::get_float(values[1], default_alpha)?;
        let l_star = typed_array::get_float(values[2], -1.0_f32)?;
        copy.colors.as_mut().expect("themed XML colors")[index] = color_state_list_inflate::modulate(base, alpha, l_star);
        copy.changing_configurations |= typed_array::changing_configurations(&values);
    }
    if !unresolved {
        copy.theme_attrs = None;
    }
    // onColorsChanged runs only after all rows succeeded. Colors remain independent on
    // failure; any earlier extractThemeAttrs mutation of a shared scrap row remains, as Java.
    copy.on_colors_changed().expect("original themed XML paired arrays");
    Ok(retain(Arc::new(copy)))
}

/// Returns an owned reference to ColorStateList.valueOf's original shared instance.
#[no_mangle]
pub extern "C" fn native_color_state_list_value_of(color: u32) -> *mut c_void {
    retain(ColorStateList::value_of(color))
}

/// Constructs a list from ordered state/color pairs, with no caller-supplied default override.
///
/// # Safety
/// Entries and each state array must span their counts for this call (null allowed at count zero).
/// The caller must release the returned reference exactly once.
#[no_mangle]
pub unsafe extern "C" fn native_color_state_list_create(
    entries: *const NativeColorEntry,
    count: usize,
) -> *mut c_void {
    let entries = if count == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(entries, count)
    };
    let mut states = Vec::with_capacity(count);
    let mut colors = Vec::with_capacity(count);
    for entry in entries {
        states.push(Some(if entry.state_count == 0 {
            Vec::new()
        } else {
            std::slice::from_raw_parts(entry.states, entry.state_count).to_vec()
        }));
        colors.push(entry.color);
    }
    retain(Arc::new(ColorStateList::new(states.into(), colors)))
}

/// Retains the same list instance, as an unthemed ConstantState.newInstance does.
///
/// # Safety
/// Value must be a live owner reference; the new reference must be released independently.
#[no_mangle]
pub unsafe extern "C" fn native_color_state_list_clone(value: *const c_void) -> *mut c_void {
    retain(Arc::clone(&*value.cast::<Arc<ColorStateList>>()))
}

/// Releases one list reference without turning the valueOf weak cache into a strong root.
///
/// # Safety
/// Value must be an owned reference returned by this owner and not previously released.
#[no_mangle]
pub unsafe extern "C" fn native_color_state_list_release(value: *mut c_void) {
    drop(Box::from_raw(value.cast::<Arc<ColorStateList>>()));
}

/// Creates an independently owned weak ConstantState reference for ThemedResourceCache.
///
/// # Safety
/// Value must remain live for the call. Release the returned weak handle exactly once.
#[no_mangle]
pub unsafe extern "C" fn native_color_state_list_downgrade(value: *const c_void) -> *mut c_void {
    Box::into_raw(Box::new(Arc::downgrade(
        &*value.cast::<Arc<ColorStateList>>(),
    )))
    .cast()
}

/// Upgrades a weak ConstantState reference, or returns null if the instance has expired.
///
/// # Safety
/// Weak must be a live weak handle. A non-null result is a newly owned strong handle.
#[no_mangle]
pub unsafe extern "C" fn native_color_state_list_upgrade(weak: *const c_void) -> *mut c_void {
    (*weak.cast::<Weak<ColorStateList>>())
        .upgrade()
        .map_or(std::ptr::null_mut(), retain)
}

/// Releases a weak ConstantState handle without retaining or destroying a live list instance.
///
/// # Safety
/// Weak must be an independently owned weak handle not previously released.
#[no_mangle]
pub unsafe extern "C" fn native_color_state_list_weak_release(weak: *mut c_void) {
    drop(Box::from_raw(weak.cast::<Weak<ColorStateList>>()));
}

/// Reads cached default/opacity/configuration fields from the retained list.
/// Statefulness is a separate original accessor: it can fail on a null first
/// state row even when the original constructor and cached field reads succeeded.
///
/// # Safety
/// Value must remain a live owner reference for this call.
#[no_mangle]
pub unsafe extern "C" fn native_color_state_list_facts(value: *const c_void) -> NativeColorFacts {
    let value = &*value.cast::<Arc<ColorStateList>>();
    NativeColorFacts {
        default_color: value.default_color,
        is_opaque: value.is_opaque,
        can_apply_theme: value.theme_attrs.is_some(),
        changing_configurations: value.changing_configurations
            | value.base_changing_configurations.load(Ordering::Relaxed),
        factory_changing_configurations: value.changing_configurations,
    }
}

/// Sets ComplexColor's base configuration mask after ResourcesImpl loads an XML color.
///
/// # Safety
/// Value must remain a live owner reference for this call.
#[no_mangle]
pub unsafe extern "C" fn native_color_state_list_set_base_configurations(
    value: *const c_void,
    configurations: u32,
) {
    let value = &*value.cast::<Arc<ColorStateList>>();
    value
        .base_changing_configurations
        .store(configurations, Ordering::Relaxed);
}

/// Returns the first matching color or the caller's explicit fallback.
///
/// # Safety
/// Value must be live. A non-null states array must span count elements; null means a null set.
#[no_mangle]
// API: M:android.content.res.ColorStateList#getColorForState(int[],int)
pub unsafe extern "C" fn native_color_state_list_for_state(
    value: *const c_void,
    states: *const u32,
    count: usize,
    fallback: u32,
    output: *mut u32,
) -> *mut c_void {
    let value = &*value.cast::<Arc<ColorStateList>>();
    let states = if states.is_null() {
        None
    } else {
        Some(std::slice::from_raw_parts(states, count))
    };
    match value.color_for_state(states, fallback) {
        Ok(color) => { output.write(color); std::ptr::null_mut() }
        Err(error) => error.into_owned_handle(),
    }
}

/// Original isStateful, with its real N>=1 short-circuit before first-row length.
/// # Safety
/// value is a live original retained handle; output is read only on success.
// API: M:android.content.res.ColorStateList#isStateful()
#[no_mangle]
pub unsafe extern "C" fn native_color_state_list_is_stateful(value: *const c_void,
    output: *mut bool) -> *mut c_void {
    match (*value.cast::<Arc<ColorStateList>>()).is_stateful() {
        Ok(value) => { output.write(value); std::ptr::null_mut() }
        Err(error) => error.into_owned_handle(),
    }
}
