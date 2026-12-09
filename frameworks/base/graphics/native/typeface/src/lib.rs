// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Typeface.java
// Copyright (C) 2006 The Android Open Source Project

//! Original process-shared Typeface map, default fields and style caches.
//! HWUI remains the allocator of the underlying immutable native Typeface/FontCollection.
#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_graphics_typeface;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_font_family;
#[cfg(not(native_framework_libcore))]
extern crate native_shared_memory;
#[cfg(not(native_framework_libcore))]
extern crate native_system_fonts;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub mod leaky_storage;
mod font_map;
pub use font_map::{serialize_font_map, serialize_system_font_map, set_system_font_map_from_bind_memory};
#[cfg(native_framework_libcore)]
mod preload;
#[cfg(native_framework_libcore)]
pub(crate) use preload::preload_system_fonts;

use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use parking_lot::ReentrantMutex;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    ffi::c_void,
    ptr::NonNull,
    sync::{Arc, Mutex},
};

/// Original constructor's native handle and immediate nativeGetStyle/nativeGetWeight values.
#[repr(C)]
pub struct NativeTypefaceResult {
    /// One owned HWUI Typeface, or null at the original constructor failure point.
    pub native: *mut c_void,
    /// Original fAPIStyle copied while that same native Typeface is live.
    pub style: i32,
    /// Original fStyle.weight copied while that same native Typeface is live.
    pub weight: i32,
}

extern "C" {
    // ABI-INTEROP: Typeface_createFromTypefaceWithVariation
    fn native_hwui_typeface_create_variation(base: *const c_void, tags: *const u32,
        values: *const f32, count: usize) -> NativeTypefaceResult;
    // ABI-INTEROP: Typeface_getSupportedAxes
    fn native_hwui_typeface_supported_axis_count(face: *const c_void) -> usize;
    // ABI-INTEROP: Typeface_getSupportedAxes
    fn native_hwui_typeface_supported_axes(face: *const c_void, axes: *mut i32);
    fn native_hwui_typeface_create_relative(
        base: *const c_void,
        style: i32,
    ) -> NativeTypefaceResult;
    fn native_hwui_typeface_create_weighted(
        base: *const c_void,
        weight: i32,
        italic: bool,
    ) -> NativeTypefaceResult;
    fn native_hwui_typeface_destroy(face: *mut c_void);
    // Original Rust/C++ language boundary. HWUI retains its mature Typeface and
    // Minikin default/generic owners; these calls do not create another font map.
    fn native_hwui_typeface_create_from_families(
        families: *const *const c_void,
        count: usize,
    ) -> NativeTypefaceResult;
    fn native_hwui_typeface_create_weight_alias(
        base: *const c_void,
        weight: i32,
    ) -> NativeTypefaceResult;
    fn native_hwui_typeface_set_default(face: *const c_void);
    fn native_hwui_typeface_register_generic_family(
        name: *const u8,
        length: usize,
        face: *const c_void,
    );
}

struct NativeFace(NonNull<c_void>);
// The original Typeface is immutable after allocation. Its FontCollection has the original
// Minikin synchronization; this does not make the mutable system-map fields lock-free.
unsafe impl Send for NativeFace {}
unsafe impl Sync for NativeFace {}
impl Drop for NativeFace {
    fn drop(&mut self) {
        unsafe { native_hwui_typeface_destroy(self.0.as_ptr()) };
    }
}

/// Same original Java Typeface allocation, with its immutable native face and instance fields.
pub struct Typeface {
    native: NativeFace,
    style: i32,
    weight: i32,
    family_name: Option<Vec<u16>>,
    // Original per-Typeface mSupportedAxes monitor/lazy field, not another font cache.
    supported_axes: std::sync::Mutex<Option<Vec<i32>>>,
}

fn native_boundary(message: &str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        message.to_owned(),
    ))
}
fn null_family(field: &str) -> CallbackFailure {
    native_throwable_sdk::null_pointer_message(Some(
        &format!("Attempt to read from field '{field}' on a null object reference")
            .to_utf16_vec(),
    ))
}

impl Typeface {
    /// Adopts the original constructor outcome without replacing a null face with Skia default.
    /// # Safety
    /// The result must transfer exactly one new native Typeface from the same libhwui allocator.
    pub unsafe fn from_native(
        result: NativeTypefaceResult,
        family_name: Option<Vec<u16>>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let native = NonNull::new(result.native).ok_or_else(|| {
            native_throwable_sdk::runtime_exception_message(Some(
                &"native typeface cannot be made"
                    .to_utf16_vec(),
            ))
        })?;
        Ok(Arc::new(Self {
            native: NativeFace(native),
            style: result.style,
            weight: result.weight,
            family_name,
            supported_axes: std::sync::Mutex::new(None),
        }))
    }
    /// Same original native_instance, borrowed through this object's strong root.
    pub fn native_instance(&self) -> *const c_void {
        self.native.0.as_ptr()
    }
    /// Original immutable mStyle.
    pub fn style(&self) -> i32 {
        self.style
    }
    /// Original immutable mWeight.
    pub fn weight(&self) -> i32 {
        self.weight
    }
    /// Original public isItalic bit test.
    pub fn is_italic(&self) -> bool {
        self.style & 2 != 0
    }
    /// Original lazy mSupportedAxes, sorted by the mature Typeface JNI reader.
    /// The empty collection is cached on this same object, not inferred by Paint.
    pub fn is_supported_axis(&self, tag: i32) -> Result<bool, CallbackFailure> {
        let mut axes = self.supported_axes.lock().unwrap();
        if axes.is_none() {
            let count = unsafe { native_hwui_typeface_supported_axis_count(self.native_instance()) };
            let mut value = Vec::new();
            value.try_reserve_exact(count).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            value.resize(count, 0);
            if count != 0 {
                unsafe { native_hwui_typeface_supported_axes(self.native_instance(), value.as_mut_ptr()) };
            }
            *axes = Some(value);
        }
        Ok(axes.as_ref().unwrap().binary_search(&tag).is_ok())
    }
}

/// Original createFromTypefaceWithVariation; no style cache is consulted.
/// Each pair is the original OpenType tag/value, retaining the same base until
/// native creation and the constructor's null-result check have completed.
pub fn create_with_variation(base: Option<&Arc<Typeface>>, axes: &[(u32, f32)])
    -> Result<Arc<Typeface>, CallbackFailure> {
    let base = base.cloned().or_else(|| standard_face(StandardFace::Default))
        .ok_or_else(|| null_family("long android.graphics.Typeface.native_instance"))?;
    let mut tags = Vec::new();
    let mut values = Vec::new();
    tags.try_reserve_exact(axes.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    values.try_reserve_exact(axes.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for &(tag, value) in axes { tags.push(tag); values.push(value); }
    let result = unsafe { native_hwui_typeface_create_variation(base.native_instance(),
        tags.as_ptr(), values.as_ptr(), axes.len()) };
    unsafe { Typeface::from_native(result, base.family_name.clone()) }
}

/// The original already-published public static Typeface object fields.
#[derive(Clone, Copy)]
pub enum StandardFace {
    /// Typeface.DEFAULT, not the separate internal sDefaultTypeface.
    Default,
    /// Typeface.DEFAULT_BOLD.
    DefaultBold,
    /// Typeface.SANS_SERIF.
    SansSerif,
    /// Typeface.SERIF.
    Serif,
    /// Typeface.MONOSPACE.
    Monospace,
}
/// Reads that same static object allocation. No create-by-name/new object,
/// lazy-loader substitution or forced default is performed on an absent field.
pub fn standard_face(field: StandardFace) -> Option<Arc<Typeface>> {
    let guard = SYSTEM_FONT_MAP.lock();
    let fields = guard.borrow();
    match field {
        StandardFace::Default => &fields.default_normal,
        StandardFace::DefaultBold => &fields.default_bold,
        StandardFace::SansSerif => &fields.sans_serif,
        StandardFace::Serif => &fields.serif,
        StandardFace::Monospace => &fields.monospace,
    }.clone()
}

#[derive(Default)]
struct SystemMap {
    // ArrayMap preserves Java String hash order; null keys have hash zero.
    map: Vec<(Option<Vec<u16>>, Arc<Typeface>)>,
    default: Option<Arc<Typeface>>,
    default_normal: Option<Arc<Typeface>>,
    default_bold: Option<Arc<Typeface>>,
    sans_serif: Option<Arc<Typeface>>,
    serif: Option<Arc<Typeface>>,
    monospace: Option<Arc<Typeface>>,
    defaults: Option<[Arc<Typeface>; 4]>,
}
static SYSTEM_FONT_MAP: ReentrantMutex<RefCell<SystemMap>> =
    parking_lot::const_reentrant_mutex(RefCell::new(SystemMap {
        map: Vec::new(),
        default: None,
        default_normal: None,
        default_bold: None,
        sans_serif: None,
        serif: None,
        monospace: None,
        defaults: None,
    }));
type StyleCache = BTreeMap<usize, BTreeMap<i32, Arc<Typeface>>>;
static STYLED_CACHE: Mutex<StyleCache> = Mutex::new(BTreeMap::new());
static WEIGHT_CACHE: Mutex<StyleCache> = Mutex::new(BTreeMap::new());

fn hash(name: Option<&[u16]>) -> i32 {
    name.unwrap_or_default().iter().fold(0i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(*unit))
    })
}
fn put(
    map: &mut Vec<(Option<Vec<u16>>, Arc<Typeface>)>,
    name: Option<Vec<u16>>,
    value: Arc<Typeface>,
) {
    if let Some(row) = map.iter_mut().find(|row| row.0 == name) {
        row.1 = value;
        return;
    }
    let value_hash = hash(name.as_deref());
    let index = map
        .iter()
        .position(|row| hash(row.0.as_deref()) > value_hash)
        .unwrap_or(map.len());
    map.insert(index, (name, value));
}
fn system_default(name: Option<&[u16]>) -> Option<Arc<Typeface>> {
    let guard = SYSTEM_FONT_MAP.lock();
    let state = guard.borrow();
    state
        .map
        .iter()
        .find(|row| row.0.as_deref() == name)
        .map(|row| row.1.clone())
        .or_else(|| state.default_normal.clone())
}
fn current_default() -> Option<Arc<Typeface>> {
    SYSTEM_FONT_MAP.lock().borrow().default.clone()
}

/// Original Typeface.create(String,int), including the real system-map lookup and fallback.
pub fn create_named(name: Option<&[u16]>, style: i32) -> Result<Arc<Typeface>, CallbackFailure> {
    create_relative(system_default(name).as_ref(), style)
}

/// Original Typeface.create(Typeface,int). Cache hits and same-style calls return the same object.
pub fn create_relative(
    family: Option<&Arc<Typeface>>,
    style: i32,
) -> Result<Arc<Typeface>, CallbackFailure> {
    let style = if style & !3 != 0 { 0 } else { style };
    let family = family
        .cloned()
        .or_else(current_default)
        .ok_or_else(|| null_family("int android.graphics.Typeface.mStyle"))?;
    if family.style == style {
        return Ok(family);
    }
    let key = family.native_instance() as usize;
    let mut cache = STYLED_CACHE.lock().unwrap();
    let styles = cache.entry(key).or_default();
    if let Some(face) = styles.get(&style) {
        return Ok(face.clone());
    }
    let result = unsafe { native_hwui_typeface_create_relative(family.native_instance(), style) };
    let face = unsafe { Typeface::from_native(result, family.family_name.clone()) }?;
    styles.insert(style, face.clone());
    Ok(face)
}

/// Original exact-weight public overload and the separate sWeightTypefaceCache.
pub fn create_weighted(
    family: Option<&Arc<Typeface>>,
    weight: i32,
    italic: bool,
) -> Result<Arc<Typeface>, CallbackFailure> {
    if !(0..=1000).contains(&weight) {
        return Err(native_boundary(
            "Typeface weight range error's FORMAT-locale message is not yet paired",
        ));
    }
    let family = family
        .cloned()
        .or_else(current_default)
        .ok_or_else(|| null_family("long android.graphics.Typeface.native_instance"))?;
    let key = family.native_instance() as usize;
    let style = (weight << 1) | i32::from(italic);
    let mut cache = WEIGHT_CACHE.lock().unwrap();
    let styles = cache.entry(key).or_default();
    if let Some(face) = styles.get(&style) {
        return Ok(face.clone());
    }
    let result =
        unsafe { native_hwui_typeface_create_weighted(family.native_instance(), weight, italic) };
    let face = unsafe { Typeface::from_native(result, family.family_name.clone()) }?;
    styles.insert(style, face.clone());
    Ok(face)
}

/// Original defaultFromStyle reads the actual sDefaults object under the original monitor.
pub fn default_from_style(style: i32) -> Result<Arc<Typeface>, CallbackFailure> {
    let guard = SYSTEM_FONT_MAP.lock();
    let state = guard.borrow();
    let defaults = state.defaults.as_ref().ok_or_else(|| {
        native_throwable_sdk::null_pointer_message(Some(
            &"Attempt to read from null array"
                .to_utf16_vec(),
        ))
    })?;
    if !(0..4).contains(&style) {
        return Err(native_boundary(
            "Typeface.defaultFromStyle array-access bounds Throwable producer is not paired",
        ));
    }
    Ok(defaults[style as usize].clone())
}

/// Original alias construction: weight=400 returns the same object; other weights alter
/// fBaseWeight through the original alias receiver, never public createAbsolute.
pub fn create_weight_alias(
    base: &Arc<Typeface>,
    weight: i32,
    name: Option<Vec<u16>>,
) -> Result<Arc<Typeface>, CallbackFailure> {
    if weight == 400 {
        return Ok(base.clone());
    }
    let result =
        unsafe { native_hwui_typeface_create_weight_alias(base.native_instance(), weight) };
    unsafe { Typeface::from_native(result, name) }
}

/// Original createFromFamilies passes only these live wrappers, null fallback and both
/// RESOLVE_BY_FONT_TABLE arguments to HWUI; the collection retains the same native families.
pub fn create_from_families(
    name: Option<Vec<u16>>,
    families: &[Arc<crate::native_graphics_font_family::FontFamily>],
) -> Result<Arc<Typeface>, CallbackFailure> {
    let pointers = families
        .iter()
        .map(|family| family.native_ptr())
        .collect::<Vec<_>>();
    let result =
        unsafe { native_hwui_typeface_create_from_families(pointers.as_ptr(), pointers.len()) };
    unsafe { Typeface::from_native(result, name) }
}

/// Original named families precede aliases, and a missing target is legitimately skipped.
pub fn init_system_default_typefaces(
    fallbacks: &crate::native_system_fonts::FallbackMap,
    aliases: &[crate::native_font_config::Alias],
    output: &mut Vec<(Option<Vec<u16>>, Arc<Typeface>)>,
) -> Result<(), CallbackFailure> {
    for (name, families) in fallbacks {
        let face = create_from_families(name.clone(), families)?;
        put(output, name.clone(), face);
    }
    for alias in aliases {
        let name = alias
            .name
            .as_ref()
            .map(|name| name.to_utf16_vec());
        if output.iter().any(|row| row.0 == name) {
            continue;
        }
        let original = alias
            .original
            .as_ref()
            .map(|name| name.to_utf16_vec());
        let base = output
            .iter()
            .find(|row| row.0 == original)
            .map(|row| row.1.clone());
        let Some(base) = base else { continue; };
        let face = create_weight_alias(&base, alias.weight, name.clone())?;
        put(output, name, face);
    }
    Ok(())
}

/// Original early SystemServer entry, before IMMS or any HWUI default-font consumer.
pub fn load_preinstalled_system_font_map(
    advice: crate::native_system_fonts::FontPageAdvice,
) -> Result<(), CallbackFailure> {
    let config = crate::native_system_fonts::preinstalled_configuration()?;
    crate::native_system_fonts::with_preinstalled_fallback(&config, advice, |fallback| {
        let typefaces = crate::native_system_fonts::build_system_typefaces(
            &config,
            &fallback,
            init_system_default_typefaces,
        )?;
        set_system_font_map(typefaces)
    })
}

/// Original map publication and default-field construction, in original evaluation order.
/// This receiver does not serialize, install another map owner or manufacture missing faces.
pub fn set_system_font_map(
    map: Vec<(Option<Vec<u16>>, Arc<Typeface>)>,
) -> Result<(), CallbackFailure> {
    let guard = SYSTEM_FONT_MAP.lock();
    // Keep the old native roots until this entire invocation has finished. Last releases
    // happen outside the logical monitor, never while borrowing the map RefCell.
    let retired = std::mem::take(&mut guard.borrow_mut().map);
    for (name, face) in map {
        put(&mut guard.borrow_mut().map, name, face);
    }
    let sans: Vec<u16> = "sans-serif".to_utf16_vec();
    let selected = guard
        .borrow()
        .map
        .iter()
        .find(|row| row.0.as_deref() == Some(sans.as_slice()))
        .map(|row| row.1.clone());
    let retired_default = if let Some(face) = selected {
        let old = guard.borrow_mut().default.replace(face.clone());
        unsafe { native_hwui_typeface_set_default(face.native_instance()) };
        old
    } else {
        None
    };
    let outcome = (|| {
        let normal = create_relative(current_default().as_ref(), 0)?;
        guard.borrow_mut().default_normal = Some(normal);
        let bold = create_relative(current_default().as_ref(), 1)?;
        guard.borrow_mut().default_bold = Some(bold);
        let sans_face = create_named(Some(&sans), 0)?;
        guard.borrow_mut().sans_serif = Some(sans_face);
        let serif = create_named(Some(&"serif".to_utf16_vec()), 0)?;
        guard.borrow_mut().serif = Some(serif);
        let monospace = create_named(Some(&"monospace".to_utf16_vec()), 0)?;
        guard.borrow_mut().monospace = Some(monospace);
        let normal = guard
            .borrow()
            .default_normal
            .as_ref()
            .expect("same successful DEFAULT")
            .clone();
        let bold = guard
            .borrow()
            .default_bold
            .as_ref()
            .expect("same successful DEFAULT_BOLD")
            .clone();
        let italic = create_named(None, 2)?;
        let bold_italic = create_named(None, 3)?;
        guard.borrow_mut().defaults = Some([normal, bold, italic, bold_italic]);
        for name in [
            "serif",
            "sans-serif",
            "cursive",
            "fantasy",
            "monospace",
            "system-ui",
        ] {
            let units: Vec<u16> = name.to_utf16_vec();
            let face = guard
                .borrow()
                .map
                .iter()
                .find(|row| row.0.as_deref() == Some(units.as_slice()))
                .map(|row| row.1.clone());
            if let Some(face) = face {
                unsafe {
                    native_hwui_typeface_register_generic_family(
                        name.as_ptr(),
                        name.len(),
                        face.native_instance(),
                    )
                };
            }
        }
        Ok(())
    })();
    drop(guard);
    drop(retired_default);
    drop(retired);
    outcome
}

// Actual public Typeface results retain the same Arc allocation, without an envelope or
// a copied Rust object. The ops check precedes this owner's interpretation of its data.
// API: M:android.graphics.Typeface#create(String,int), M:android.graphics.Typeface#create(android.graphics.Typeface,int), M:android.graphics.Typeface#create(android.graphics.Typeface,int,boolean)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Typeface>());
}
// API: M:android.graphics.Typeface#create(String,int), M:android.graphics.Typeface#create(android.graphics.Typeface,int), M:android.graphics.Typeface#create(android.graphics.Typeface,int,boolean)
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Typeface>()));
}
/// Same-allocator owned reference to this Typeface, for public API result writers.
pub fn reference(face: Arc<Typeface>) -> Reference {
    unsafe { Reference::from_class_parts(
        Arc::into_raw(face).cast(),
        retain,
        release, REFERENCE_CLASS.identity()) }
}
/// Retains the same resident Typeface only after checking its allocating-owner ops.
/// # Safety
/// A nonnull pointer is a live Reference borrowed throughout this synchronous call.
pub unsafe fn from_reference(
    value: *const Reference,
) -> Result<Option<Arc<Typeface>>, CallbackFailure> {
    let Some(value) = value.as_ref() else { return Ok(None); };
    if !value.has_class(REFERENCE_CLASS.identity()) {
        return Err(native_boundary(
            "Typeface reference is not from its original resident allocator",
        ));
    }
    retain(value.as_ptr());
    Ok(Some(Arc::from_raw(value.as_ptr().cast::<Typeface>())))
}
unsafe fn result(
    output: *mut Reference,
    value: Result<Arc<Typeface>, CallbackFailure>,
) -> *mut c_void {
    match value {
        Ok(face) => {
            output.write(reference(face));
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Public create(String,int), borrowing only the actual nullable UTF-16 name.
/// # Safety
/// Present name is readable for length units; output is writable and read only on success.
// API: M:android.graphics.Typeface#create(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_typeface_create_named(
    name: *const u16,
    length: usize,
    present: bool,
    style: i32,
    output: *mut Reference,
) -> *mut c_void {
    let name = if present {
        Some(if length == 0 {
            &[][..]
        } else {
            std::slice::from_raw_parts(name, length)
        })
    } else {
        None
    };
    result(output, create_named(name, style))
}

/// Public create(Typeface,int), including same-object return and the original style cache.
/// # Safety
/// A non-null base is a live original Typeface reference; output is writable through return.
// API: M:android.graphics.Typeface#create(android.graphics.Typeface,int)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_typeface_create_relative(
    base: *const Reference,
    style: i32,
    output: *mut Reference,
) -> *mut c_void {
    result(
        output,
        from_reference(base).and_then(|base| create_relative(base.as_ref(), style)),
    )
}

/// Public exact-weight overload, retaining the same nullable base throughout the call.
/// # Safety
/// A non-null base is a live original Typeface reference; output is writable through return.
// API: M:android.graphics.Typeface#create(android.graphics.Typeface,int,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_typeface_create_weighted(
    base: *const Reference,
    weight: i32,
    italic: bool,
    output: *mut Reference,
) -> *mut c_void {
    result(
        output,
        from_reference(base).and_then(|base| create_weighted(base.as_ref(), weight, italic)),
    )
}

/// Public defaultFromStyle transfers one retention of the actual sDefaults entry.
/// # Safety
/// Output is writable; it is initialized only on successful return.
// API: M:android.graphics.Typeface#defaultFromStyle(int)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_typeface_default_from_style(
    style: i32,
    output: *mut Reference,
) -> *mut c_void {
    result(output, default_from_style(style))
}

/// Public getStyle reads the original same object's mStyle.
/// # Safety
/// Value is a live original Typeface reference for this synchronous call.
// API: M:android.graphics.Typeface#getStyle()
#[no_mangle]
pub unsafe extern "C" fn native_graphics_typeface_get_style(value: *const Reference) -> i32 {
    from_reference(value)
        .expect("valid original Typeface")
        .expect("non-null receiver")
        .style()
}

/// Public getWeight reads the original same object's mWeight.
/// # Safety
/// Value is a live original Typeface reference for this synchronous call.
// API: M:android.graphics.Typeface#getWeight()
#[no_mangle]
pub unsafe extern "C" fn native_graphics_typeface_get_weight(value: *const Reference) -> i32 {
    from_reference(value)
        .expect("valid original Typeface")
        .expect("non-null receiver")
        .weight()
}

/// Public isItalic reads the original same object's style bit.
/// # Safety
/// Value is a live original Typeface reference for this synchronous call.
// API: M:android.graphics.Typeface#isItalic()
#[no_mangle]
pub unsafe extern "C" fn native_graphics_typeface_is_italic(value: *const Reference) -> bool {
    from_reference(value)
        .expect("valid original Typeface")
        .expect("non-null receiver")
        .is_italic()
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
