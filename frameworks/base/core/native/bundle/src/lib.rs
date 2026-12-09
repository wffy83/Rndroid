// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/BaseBundle.java
//   Copyright (C) 2014 The Android Open Source Project

//! Android `Bundle`'s original nullable Parcel envelope and lazy payload.
//!
//! `BaseBundle` keeps a received nonempty Parcel opaque until a consumer requests a value.
//! This owner does the same: it preserves Binder objects and file descriptors with
//! `Parcel::append_from`, so forwarding an Intent never silently loses its extras. Value access
//! is intentionally a separate admitted operation; callers must not treat an opaque payload as
//! an empty map.

#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_sdk;

#[cfg(not(native_framework_libcore))]
extern crate self as native_bundle;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_log_wtf;
#[cfg(not(native_framework_libcore))]
extern crate native_os_exceptions;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{
    binder_impl::{BorrowedParcel, Parcel},
    SpIBinder, StatusCode,
};
use std::sync::{Arc, Mutex};
mod defuse;
pub use defuse::{set_should_defuse, should_defuse, is_bad_parcelable};

/// One already-parsed PackageItemInfo.metaData scalar. Package keeps the manifest/snapshot
/// authority; Bundle alone performs BaseBundle.getInt's boxed-type read and warning behavior.
/// `Resource` is the same boxed Integer that PackageParser put into the original Bundle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectedMetadataValue<'a> {
    /// Key absent from the PackageItemInfo metadata map.
    Absent,
    /// Present null boxed value.
    Null,
    /// Boxed java.lang.String.
    String(&'a str),
    /// Boxed java.lang.Boolean.
    Boolean(bool),
    /// Boxed java.lang.Integer.
    Integer(i32),
    /// Boxed java.lang.Float, retaining original bits.
    FloatBits(u32),
    /// Resource identifier boxed as java.lang.Integer by PackageParser.
    Resource(u32),
}

/// BaseBundle.getInt(key) for the PackageItemInfo metadata already projected from one PM
/// snapshot. This does not manufacture a Bundle instance or move the metadata map to Host.
// Keep the original print failure's owned primary/suppressed payload in LogPrintFailure.
#[allow(clippy::result_large_err)]
pub fn projected_metadata_get_int(
    key: Option<&str>,
    value: ProjectedMetadataValue<'_>,
) -> Result<i32, crate::native_log_wtf::LogPrintFailure> {
    projected_get_int(key, value, 0)
}

// Preserve the original Log failure payload without adding a boxing allocation.
#[allow(clippy::result_large_err)]
fn projected_get_int(key: Option<&str>, value: ProjectedMetadataValue<'_>, default: i32)
    -> Result<i32, crate::native_log_wtf::LogPrintFailure> {
    let actual_class = match value {
        ProjectedMetadataValue::Absent | ProjectedMetadataValue::Null => return Ok(default),
        ProjectedMetadataValue::Integer(value) => return Ok(value),
        ProjectedMetadataValue::Resource(value) => return Ok(value as i32),
        ProjectedMetadataValue::String(_) => "java.lang.String",
        ProjectedMetadataValue::Boolean(_) => "java.lang.Boolean",
        ProjectedMetadataValue::FloatBits(_) => "java.lang.Float",
    };
    int_type_warning(key, actual_class, default)
}

// Both original Log.w calls retain their complete failure and Throwable leases.
#[allow(clippy::result_large_err)]
fn int_type_warning(key: Option<&str>, actual_class: &str, default: i32)
    -> Result<i32, crate::native_log_wtf::LogPrintFailure> {
    metadata_type_warning(key, actual_class, "Integer", || default.to_string())?;
    Ok(default)
}

/// BaseBundle.getBoolean for the same Package metadata projection. A wrong boxed type
/// prints the original warning and returns the supplied default, not a truthy coercion.
#[allow(clippy::result_large_err)]
pub fn projected_metadata_get_boolean(key: Option<&str>, value: ProjectedMetadataValue<'_>,
    default: bool) -> Result<bool, crate::native_log_wtf::LogPrintFailure> {
    match value {
        ProjectedMetadataValue::Absent | ProjectedMetadataValue::Null => return Ok(default),
        ProjectedMetadataValue::Boolean(value) => return Ok(value),
        _ => {}
    }
    metadata_type_warning(key, projected_metadata_class(value), "Boolean",
        || default.to_string())?;
    Ok(default)
}

/// BaseBundle.getFloat for the same Package metadata projection, including an explicit
/// null/absent default and the original boxed-type warning. No parser state moves here.
#[allow(clippy::result_large_err)]
pub fn projected_metadata_get_float(key: Option<&str>, value: ProjectedMetadataValue<'_>,
    default: f32) -> Result<f32, crate::native_log_wtf::LogPrintFailure> {
    match value {
        ProjectedMetadataValue::Absent | ProjectedMetadataValue::Null => return Ok(default),
        ProjectedMetadataValue::FloatBits(bits) => return Ok(f32::from_bits(bits)),
        _ => {}
    }
    // StringBuilder.append(Object) invokes the boxed Float's original toString, not
    // Rust formatting (which differs for -0, exponents, NaN and decimal spelling).
    metadata_type_warning(key, projected_metadata_class(value), "Float",
        || native_float_sdk::to_string(default))?;
    Ok(default)
}

/// BaseBundle.getString returns the same immutable input String, or null after its
/// original warning. The default diagnostic is the literal "<null>", not "null".
#[allow(clippy::result_large_err)]
pub fn projected_metadata_get_string<'a>(key: Option<&str>, value: ProjectedMetadataValue<'a>)
    -> Result<Option<&'a str>, crate::native_log_wtf::LogPrintFailure> {
    match value {
        ProjectedMetadataValue::Absent | ProjectedMetadataValue::Null => return Ok(None),
        ProjectedMetadataValue::String(value) => return Ok(Some(value)),
        _ => {}
    }
    metadata_type_warning(key, projected_metadata_class(value), "String", || "<null>".to_owned())?;
    Ok(None)
}


/// BaseBundle's same original String cast warning, reused by real PersistableBundle getters.
/// The declaring owner preserves its CCE and both Log.w failures; no APP classifies types.
pub fn string_type_warning(key: Option<&str>, actual_class: &str)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    metadata_type_warning(key, actual_class, "String", || "<null>".to_owned())
        .map_err(crate::native_log_wtf::LogPrintFailure::into_callback_failure)
}

/// Original Bundle reference getter's CCE and two typeWarning logs, with null default.
pub fn reference_type_warning(key: Option<&str>, actual_class: &str, expected: &str,
    cast_target: &str) -> Result<(), native_handler_runtime::CallbackFailure> {
    metadata_type_warning_target(key, actual_class, expected, cast_target, || "<null>".to_owned())
        .map_err(crate::native_log_wtf::LogPrintFailure::into_callback_failure)
}
/// The typed BaseBundle.get caller uses Class.cast and the short type warning.
#[cfg(native_framework_libcore)]
pub(crate) fn typed_reference_warning(key: &str, actual_class: &str, expected: &str)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    metadata_type_warning_target_mode(Some(key), actual_class, expected, expected, || "<null>".to_owned(), true)
        .map_err(crate::native_log_wtf::LogPrintFailure::into_callback_failure)
}
/// Original getArrayList(key,String.class) Class.cast catch and the two-argument
/// typeWarning overload (which deliberately omits the actual value in the log).
pub fn string_array_list_type_warning(key: Option<&str>, actual_class: &str)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    metadata_type_warning_target_mode(key, actual_class, "ArrayList<java.lang.String>",
        "java.util.ArrayList", || "<null>".to_owned(), true)
        .map_err(crate::native_log_wtf::LogPrintFailure::into_callback_failure)
}
fn projected_metadata_class(value: ProjectedMetadataValue<'_>) -> &'static str {
    match value {
        ProjectedMetadataValue::String(_) => "java.lang.String",
        ProjectedMetadataValue::Boolean(_) => "java.lang.Boolean",
        ProjectedMetadataValue::Integer(_) | ProjectedMetadataValue::Resource(_) => "java.lang.Integer",
        ProjectedMetadataValue::FloatBits(_) => "java.lang.Float",
        ProjectedMetadataValue::Absent | ProjectedMetadataValue::Null =>
            unreachable!("null/absent returns before boxed type warning"),
    }
}

// Original boxed cast creates its CCE before either Log.w; all metadata readers share
// this owner path. An output failure keeps its owned primary/suppressed Throwable.
#[allow(clippy::result_large_err)]
fn metadata_type_warning(key: Option<&str>, actual_class: &str, expected: &str,
    default: impl FnOnce() -> String) -> Result<(), crate::native_log_wtf::LogPrintFailure> {
    metadata_type_warning_target(key, actual_class, expected,
        &format!("java.lang.{expected}"), default)
}

// Keep Bundle's own original CCE/log producer; android.os.IBinder is not in
// java.lang. The diagnostic expected spelling remains the original "IBinder".
#[allow(clippy::result_large_err)]
fn metadata_type_warning_target(key: Option<&str>, actual_class: &str, expected: &str,
    cast_target: &str, default: impl FnOnce() -> String)
    -> Result<(), crate::native_log_wtf::LogPrintFailure> {
    metadata_type_warning_target_mode(key, actual_class, expected, cast_target, default, false)
}

/// Same original BaseBundle typed-getter warning, shared by its PB subclass.
/// Nullable key, exact expected/cast types and the original default expression
/// remain supplied by that getter, not flattened into a generic mismatch.
pub fn base_bundle_type_warning(key: Option<&str>, actual_class: &str,
    expected: &str, cast_target: &str, default: impl FnOnce() -> String)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    metadata_type_warning_target(key, actual_class, expected, cast_target, default)
        .map_err(crate::native_log_wtf::LogPrintFailure::into_callback_failure)
}

#[allow(clippy::result_large_err)]
fn metadata_type_warning_target_mode(key: Option<&str>, actual_class: &str, expected: &str,
    cast_target: &str, default: impl FnOnce() -> String, class_cast: bool)
    -> Result<(), crate::native_log_wtf::LogPrintFailure> {
    // The original boxed cast created this cause before either Log.w. The leaf and captured
    // trace belong to the shared Throwable owner, not a printable string guessed by Host.
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    struct Cause(*mut std::ffi::c_void);
    impl Drop for Cause {
        fn drop(&mut self) { unsafe {
            native_throwable_print_abi::leaf::native_throwable_leaf_release(self.0);
        } }
    }
    let trace = unsafe { native_stack_trace_capture() };
    let message = if class_cast { format!("Cannot cast {actual_class} to {cast_target}") }
        else { format!("{actual_class} cannot be cast to {cast_target}") };
    let cause = Cause(unsafe { native_throwable_print_abi::leaf::native_throwable_leaf_create(
        native_throwable_text_abi::Description::utf8(
            "java.lang.ClassCastException", Some(&message)), trace,
    ) });
    let key = key.unwrap_or("null");
    let default = default();
    let value = if class_cast { "of a different type".to_owned() } else { format!("a {actual_class}") };
    crate::native_log_output::warning_record(crate::native_log_output::MAIN, "Bundle", &format!(
        "Key {key} expected {expected} but value was {value}.  The default value {default} was returned."
    ));
    let readout = native_throwable_print_abi::LocalExceptionReadout { print_no_args: None,
        describe: Some(native_throwable_print_abi::leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(native_throwable_print_abi::leaf::native_throwable_leaf_print),
        leaf_view: Some(native_throwable_print_abi::leaf::native_throwable_leaf_view),
        root_view: None,
        get_cause: None,
        unknown_host: false,
        dead_system: false,
        thread_death: false,
        runtime_exception: true,
        java_error: false,
    };
    let tag: Vec<u16> = "Bundle".to_utf16_vec();
    let text: Vec<u16> = "Attempt to cast generated internal exception:".to_utf16_vec();
    unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 5, &tag, &text,
        native_throwable_print_abi::BorrowedException {
            context: cause.0,
            operations: readout,
        }) }
        .map_err(crate::native_log_wtf::LogPrintFailure::from)?;
    Ok(())
}

const BUNDLE_MAGIC: i32 = 0x4c44_4e42;
const BUNDLE_MAGIC_NATIVE: i32 = 0x4c44_4e44;

/// Reads Java Parcel's UTF-8 String8 form used by Uri.StringUri. The Intent owner also uses
/// this shared reader for its data URI, so both original Parcel locations reject the same
/// malformed length/encoding instead of independently guessing the value.
pub fn read_string8(parcel: &BorrowedParcel<'_>) -> Result<Option<String>, StatusCode> {
    let start = parcel.get_data_position();
    let length: i32 = parcel.read()?;
    if length == -1 { return Ok(None); }
    if length < 0 || length == i32::MAX { return Err(StatusCode::BAD_VALUE); }
    let padded = length.checked_add(1).and_then(|n| n.checked_add(3))
        .map(|n| n & !3).ok_or(StatusCode::BAD_VALUE)?;
    let end = start.checked_add(4).and_then(|n| n.checked_add(padded))
        .ok_or(StatusCode::BAD_VALUE)?;
    if end > parcel.get_data_size() { return Err(StatusCode::BAD_VALUE); }
    unsafe { parcel.set_data_position(start)?; }
    let bytes: Vec<u8> = parcel.read()?;
    unsafe { parcel.set_data_position(end)?; }
    String::from_utf8(bytes).map(Some).map_err(|_| StatusCode::BAD_VALUE)
}

/// A non-null Android Bundle, retaining an original lazy Parcel payload when nonempty.
#[derive(Clone)]
pub struct Bundle(Arc<Payload>);

mod base_equals;
pub use base_equals::{BaseBundleEquality, base_bundle_kindof_equals};

enum Payload {
    Empty {
        sync_booleans: Mutex<Vec<(String, Option<bool>)>>,
        defusable: std::sync::atomic::AtomicBool,
    },
    Parcelled {
        magic: i32,
        length: i32,
        data: Arc<SourceParcel>,
        has_file_descriptors: bool,
        sync_booleans: Mutex<Vec<(String, Option<bool>)>>,
        defusable: std::sync::atomic::AtomicBool,
    },
}

// One original Parcel object/monitor, shared by its Bundle and every LazyValue
// range. Parcel's native cursor is interior-mutable; only shared Rust views are
// borrowed under this reentrant monitor, never an exclusive storage loan across
// a Parcelable CREATOR or another callback.
/// The same retained original Parcel object and monitor shared by the Bundle
/// and its LazyValue ranges. Its buffer can be recycled while the object lives.
pub struct SourceParcel {
    monitor: native_monitor_client::Monitor,
    parcel: Parcel,
}
// Parcel is owned here until every Bundle/range/guard has finished. All access
// after construction is through enter(); reentry is on the same OS thread and
// does not create mutable references to the Rust Parcel wrapper or its fields.
unsafe impl Send for SourceParcel {}
unsafe impl Sync for SourceParcel {}
struct SourceParcelGuard<'a> {
    source: &'a SourceParcel,
    _monitor: native_monitor_client::Guard<'a>,
}
impl std::ops::Deref for SourceParcelGuard<'_> {
    type Target = Parcel;
    fn deref(&self) -> &Parcel { &self.source.parcel }
}
impl SourceParcel {
    fn new(parcel: Parcel) -> Arc<Self> {
        Arc::new(Self { monitor: native_monitor_client::Monitor::new(), parcel })
    }
    fn enter(&self) -> SourceParcelGuard<'_> {
        SourceParcelGuard { source: self, _monitor: self.monitor.enter() }
    }
    /// Non-consuming inspection helper: saves and restores `Parcel` cursor on exit/error so
    /// subsequent `BaseBundle.unparcel()` reads from the original position instead of EOF.
    fn with_cursor_restored<T>(&self, read: impl FnOnce(&BorrowedParcel<'_>) -> T) -> T {
        let guard = self.enter();
        let parcel = guard.borrowed_ref();
        let saved = parcel.get_data_position();
        struct Restore<'a>(&'a BorrowedParcel<'a>, i32);
        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                let _ = unsafe { self.0.set_data_position(self.1) };
            }
        }
        let _restore = Restore(parcel, saved);
        read(parcel)
    }
    /// Original Parcel.recycle/freeBuffer at BaseBundle's explicit recycle point.
    /// AParcel_reset calls the same mature Parcel::freeData without destroying
    /// the wrapper seen by an old lazy alias or an active reentrant reader.
    pub fn recycle(&self) {
        use binder::unstable_api::AsNative;
        extern "C" { fn AParcel_reset(parcel: *mut std::ffi::c_void) -> i32; }
        let source = self.enter();
        // Same source monitor; no Bundle fields/storage lock is held here.
        // The existing API unconditionally freeData()s and returns STATUS_OK.
        unsafe { AParcel_reset(source.borrowed_ref().as_native().cast_mut().cast()); }
    }
}

impl Payload {
    // Some is the original putBoolean; None is the original remove. Both mutate this same
    // Bundle's map, and serialization/copies carry the mutation, not a consumer-side mask.
    fn sync_booleans(&self) -> &Mutex<Vec<(String, Option<bool>)>> {
        match self {
            Self::Empty { sync_booleans, .. } | Self::Parcelled { sync_booleans, .. } => sync_booleans,
        }
    }

    fn defusable(&self) -> &std::sync::atomic::AtomicBool {
        match self { Self::Empty { defusable, .. } | Self::Parcelled { defusable, .. } => defusable }
    }
}

/// Scalar entries currently consumed by the original ActivityOptions Bundle constructor.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ScalarValue {
    /// `Parcel.VAL_NULL`.
    Null,
    /// `Parcel.VAL_STRING`.
    String(Option<String>),
    /// `Parcel.VAL_INTEGER`.
    Integer(i32),
    /// `Parcel.VAL_LONG`, used by ScheduleConditionProvider's `time` extra.
    Long(i64),
    /// `Parcel.VAL_BOOLEAN`.
    Boolean(bool),
    /// `Parcel.VAL_PARCELABLE` containing a Uri, retaining its original String8 spelling
    /// and Uri.StringUri/OpaqueUri/HierarchicalUri parcel type (1/2/3).
    Uri {
        /// Exact Uri.toString spelling carried by the Parcelable.
        spelling: String,
        /// Original Uri Parcelable subtype ID, 1/2/3.
        parcel_type: i32,
    },
}

/// Original boxed primitives decoded for this same Bundle object's reached
/// mutable ArrayMap. UTF16 strings/keys retain unpaired code units and null.
pub enum OriginalScalarValue {
    /// Parcel.VAL_NULL.
    Null,
    /// Boxed java.lang.Integer.
    Integer(i32),
    /// Original Parcel.VAL_INTARRAY, eagerly read from the same Parcel.
    IntArray(Option<Vec<i32>>),
    /// Boxed java.lang.Short, distinct from an Integer even at the same value.
    Short(i16),
    /// Boxed java.lang.Byte.
    Byte(i8),
    /// Boxed java.lang.Character: exactly one UTF-16 code unit.
    Character(u16),
    /// Nullable java.lang.String with its original UTF16 units.
    String(Option<Vec<u16>>),
    /// Boxed java.lang.Long.
    Long(i64),
    /// Boxed java.lang.Float, retaining raw bits.
    Float(f32),
    /// Boxed java.lang.Double, retaining raw bits.
    Double(f64),
    /// Boxed java.lang.Boolean.
    Boolean(bool),
    /// Parcel.VAL_IBINDER, eagerly retained from the same Parcel object table.
    Binder(Option<SpIBinder>),
    /// Original readBundle result; the nested Bundle retains its own lazy Parcel.
    Bundle(Option<Bundle>),
    /// Original tag25 opaque BaseBundle envelope; the PB subclass owns its map.
    PersistableBundle(Option<Bundle>),
    /// Original length-prefixed object value, decoded only by its reader.
    Lazy(OriginalLazyValue),
}

/// Original Parcel.LazyValue: the SAME source Parcel plus its absolute full
/// value range (including type/length), never a per-value copy of its bytes.
#[derive(Clone)]
pub struct OriginalLazyValue {
    tag: i32,
    source: Arc<SourceParcel>,
    position: i32,
    length: i32,
}
impl OriginalLazyValue {
    /// Original value type tag.
    pub fn tag(&self) -> i32 { self.tag }
    /// Called after this same Parcel's type read. Keep its original full range;
    /// the source monitor is already held by Bundle's readArrayMap operation.
    fn read(tag: i32, source: &Arc<SourceParcel>, parcel: &BorrowedParcel<'_>)
        -> Result<Option<Self>, native_handler_runtime::CallbackFailure> {
        let position = parcel.get_data_position().wrapping_sub(4);
        let length = native_binder_death::proxy::read_int(parcel);
        if length < 0 { return Ok(None); }
        let start = parcel.get_data_position();
        let end = start.checked_add(length).ok_or_else(|| native_throwable_sdk::illegal_argument_message(
            Some(&format!("Addition overflow: {start} + {length}").to_utf16_vec())))?;
        unsafe { parcel.set_data_position(end) }
            .map_err(|error| native_binder_death::failure::status_to_callback_failure(
                native_binder_death::proxy::parcel_write_failure(error as i32)))?;
        Ok(Some(Self { tag, source: source.clone(), position,
            length: end.wrapping_sub(position) }))
    }
    /// Same original source monitor for apply, raw write and range-FD query.
    /// The caller rechecks its own volatile/source-equivalent field only AFTER
    /// entering this guard, and publishes mObject/source-null before releasing it.
    pub fn enter(&self) -> OriginalLazyGuard<'_> {
        OriginalLazyGuard { source: self.source.enter(), position: self.position,
            length: self.length }
    }
}
/// Thread-bound acquisition of the original source Parcel, not a supplier lock.
pub struct OriginalLazyGuard<'a> {
    source: SourceParcelGuard<'a>,
    position: i32,
    length: i32,
}
impl OriginalLazyGuard<'_> {
    /// Original apply try/finally: actual readValue sees the SAME Parcel and
    /// absolute cursor. Restore runs on both success and original owned failure;
    /// a restore failure wins as Java finally does. No exclusive Rust loan spans create.
    pub fn apply<T>(&self, create: impl FnOnce(&BorrowedParcel<'_>)
        -> Result<T, native_handler_runtime::CallbackFailure>)
        -> Result<T, native_handler_runtime::CallbackFailure> {
        let parcel = self.source.borrowed_ref();
        let restore = parcel.get_data_position();
        let result = (|| {
            unsafe { parcel.set_data_position(self.position) }.map_err(|status|
                native_binder_death::failure::status_to_callback_failure(
                    native_binder_death::proxy::parcel_write_failure(status as i32)))?;
            create(parcel)
        })();
        unsafe { parcel.set_data_position(restore) }.map_err(|status|
            native_binder_death::failure::status_to_callback_failure(
                native_binder_death::proxy::parcel_write_failure(status as i32)))?;
        result
    }
    /// Original unresolved write appends the full existing type/length/body range.
    /// This leaves the source cursor unchanged and does not serialize a copy.
    pub fn write_value(&self, destination: &mut BorrowedParcel<'_>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        destination.append_from(self.source.borrowed_ref(), self.position, self.length)
            .map_err(|error| native_binder_death::failure::status_to_callback_failure(
                native_binder_death::proxy::parcel_write_failure(error as i32)))
    }
    /// Original source.hasFileDescriptors(position,length), under this same lock.
    pub fn has_file_descriptors(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        native_binder_death::proxy::has_file_descriptors_in_range(
            self.source.borrowed_ref(), self.position, self.length)
    }
}

/// Value kinds reached by `ActivityOptions.toBundle` for Boot Home. Other BaseBundle value
/// kinds remain unadmitted until a real consumer needs them.
pub enum BundleWriteValue<'a> {
    /// `Bundle.putString`; a null value uses Parcel.VAL_NULL, not a null String payload.
    String(Option<&'a str>),
    /// Same java.lang.String with exact UTF16 units, e.g. a plain Resources
    /// getText result used as Intent's CharSequence title. Parcel tests String
    /// before CharSequence and writes VAL_STRING, not VAL_CHARSEQUENCE.
    StringUtf16(Option<&'a [u16]>),
    /// `Bundle.putStringArrayList`, including null lists and null entries.
    StringList(Option<&'a [Option<String>]>),
    /// `Bundle.putInt` / `Parcel.VAL_INTEGER`.
    Integer(i32),
    /// Sync extras' original boxed primitive kinds; Float is not widened until SyncOperation.
    Long(i64),
    /// `Parcel.VAL_FLOAT`, retained without widening.
    Float(f32),
    /// `Parcel.VAL_DOUBLE`.
    Double(f64),
    /// `Parcel.VAL_BOOLEAN`.
    Boolean(bool),
    /// `Bundle.putBinder` preserves the strong Binder in the Parcel object table.
    Binder(&'a SpIBinder),
    /// Account owns its body, validation and onAccountAccessed side effects. Bundle only
    /// writes Parcel.writeValue's class/length envelope around that owner callback.
    Parcelable {
        /// Original class name preceding the owner-written payload.
        class_name: &'a str,
        /// Synchronous borrowed destination; this callback writes only the Parcelable body.
        write: &'a dyn Fn(&mut BorrowedParcel<'_>) -> Result<(), StatusCode>,
    },
    /// `Bundle.putBundle`, reached by UsageStats' chooser-count map.
    NestedBundle(&'a Bundle),
    /// A Parcelable whose `writeToParcel` writes exactly one strong Binder; the original
    /// class name and `Parcel.writeValue` length prefix are emitted by this Bundle owner.
    BinderParcelable {
        /// Original Parcelable creator class name written before `writeToParcel`'s contents.
        class_name: &'a str,
        /// Strong Binder written by this Parcelable's `writeToParcel` implementation.
        binder: &'a SpIBinder,
    },
}

/// One original `ArrayMap<String,Object>` entry before its hash-order serialization.
pub struct BundleWriteEntry<'a> {
    /// Bundle key as passed to `putInt` or `putParcelable`.
    pub key: &'a str,
    /// The value owned by the original Bundle map.
    pub value: BundleWriteValue<'a>,
}

/// ContentResolver.validateSyncExtrasBundle's admitted values. Account stays in its own
/// owner; its creator is supplied to `sync_entries` and executes outside the Bundle lock.
pub enum SyncValue<A> {
    /// A present null value, distinct from an absent key.
    Null,
    /// String scalar.
    String(String),
    /// Boxed Integer.
    Integer(i32),
    /// Boxed Long.
    Long(i64),
    /// Boxed Float, before SyncOperation widens it for persistence.
    Float(f32),
    /// Boxed Double.
    Double(f64),
    /// Boxed Boolean.
    Boolean(bool),
    /// Value returned by the real Account creator.
    Account(A),
}

/// Keeps Account.CREATOR's actual failure distinct from the enclosing Parcel read status.
#[derive(Debug)]
pub enum SyncReadError<E> {
    /// Bundle/Parcel envelope decoding failed.
    Parcel(StatusCode),
    /// The original Account body creator or its callback failed.
    Account(E),
}

/// Original Bundle scalar unparcel failure or original caught-cast warning output failure.
pub enum SyncIntReadError {
    /// The lazy Parcel failed before a scalar was available.
    Parcel(StatusCode),
    /// Log.w failed while printing the original ClassCastException.
    Output(crate::native_log_wtf::LogPrintFailure),
}
impl<E> From<StatusCode> for SyncReadError<E> {
    fn from(status: StatusCode) -> Self { Self::Parcel(status) }
}

/// Typed `Bundle.getParcelable(key, clazz)` outcome for the reached StorageSession callback.
/// Java warns and returns null for a mismatched value/class; the caller emits that original
/// warning after the Bundle's short Parcel lock has been released.
pub enum StorageSessionParcelable<T> {
    /// Key absent/null or one parsed original `ParcelableException` value.
    Value(Option<T>),
    /// A present value is not assignable to the requested Parcelable class.
    TypeWarning,
}

/// Typed BaseBundle.getStringArrayList result. A type mismatch is the original caught
/// type-warning/null outcome, not malformed wire or a successfully decoded empty list.
#[derive(Debug, Eq, PartialEq)]
pub enum StringArrayListRead {
    /// Missing/null or the actual list, preserving nullable elements.
    Value(Option<Vec<Option<String>>>),
    /// The caller must emit the original Bundle typeWarning before consuming null.
    TypeWarning,
}

fn java_string_hash(value: &str) -> i32 {
    value.encode_utf16().fold(0i32, |hash, unit|
        hash.wrapping_mul(31).wrapping_add(i32::from(unit)))
}

/// The Sync extras' validated `ArrayMap` entries retain their original Parcel spans. A typed
/// Boolean read or mutation must not instantiate an unrelated lazy Account Parcelable merely
/// to find a key; only the Account owner may run its CREATOR at a real Account read.
struct SyncRawEntry {
    key: Option<String>,
    start: i32,
    end: i32,
    tag: i32,
    boolean: Option<bool>,
    integer: Option<i32>,
    is_null: bool,
}

fn scan_sync_value(parcel: &BorrowedParcel<'_>, tag: i32)
    -> Result<(Option<bool>, bool), StatusCode> {
    match tag {
        -1 => Ok((None, true)),
        0 => { let value: Option<String> = parcel.read()?; Ok((None, value.is_none())) },
        1 => { let _: i32 = parcel.read()?; Ok((None, false)) },
        6 => { let _: i64 = parcel.read()?; Ok((None, false)) },
        7 => { let _: f32 = parcel.read()?; Ok((None, false)) },
        8 => { let _: f64 = parcel.read()?; Ok((None, false)) },
        9 => Ok((Some(parcel.read()?), false)),
        15 => {
            let binder = native_binder_death::proxy::read_strong_binder(parcel);
            Ok((None, binder.is_none()))
        },
        2 | 4 | 11 | 12 | 16 | 17 | 21 => {
            let length: i32 = parcel.read()?;
            if length >= 0 {
                let end = parcel.get_data_position().checked_add(length)
                    .filter(|end| *end <= parcel.get_data_size())
                    .ok_or(StatusCode::BAD_VALUE)?;
                unsafe { parcel.set_data_position(end)?; }
            }
            Ok((None, length < 0))
        }
        _ => Err(StatusCode::BAD_TYPE),
    }
}

fn scan_sync_map(parcel: &BorrowedParcel<'_>) -> Result<Vec<SyncRawEntry>, StatusCode> {
    unsafe { parcel.set_data_position(0)?; }
    let count: i32 = parcel.read()?;
    if count < 0 { return Err(StatusCode::BAD_VALUE); }
    let mut entries = Vec::new();
    entries.try_reserve_exact(count as usize).map_err(|_| StatusCode::NO_MEMORY)?;
    for _ in 0..count {
        let start = parcel.get_data_position();
        let key: Option<String> = parcel.read()?;
        let tag: i32 = parcel.read()?;
        let value_start = parcel.get_data_position();
        let (boolean, is_null) = scan_sync_value(parcel, tag)?;
        let end = parcel.get_data_position();
        let integer = if tag == 1 {
            unsafe { parcel.set_data_position(value_start)?; }
            let value = parcel.read()?;
            unsafe { parcel.set_data_position(end)?; }
            Some(value)
        } else { None };
        entries.push(SyncRawEntry {
            key, start, end, tag, boolean, integer, is_null,
        });
    }
    Ok(entries)
}

/// Rewrites only a Sync Bundle after its original `putBoolean` calls. Raw untouched value spans
/// are copied with `Parcel::append_from`, preserving embedded Binder references and FDs; no
/// Account creator or consumer-specific serializer is smuggled into the shared Bundle owner.
fn serialize_sync_boolean_writes(
    original: Option<&BorrowedParcel<'_>>,
    writes: &[(String, Option<bool>)],
) -> Result<Parcel, StatusCode> {
    enum Body { Raw { start: i32, end: i32 }, Boolean(bool) }
    let mut entries: Vec<(Option<String>, Body)> = match original {
        Some(parcel) => scan_sync_map(parcel)?.into_iter()
            .map(|entry| (entry.key, Body::Raw { start: entry.start, end: entry.end }))
            .collect(),
        None => Vec::new(),
    };
    for (key, value) in writes {
        let Some(value) = value else {
            entries.retain(|(candidate, _)| candidate.as_deref() != Some(key.as_str()));
            continue;
        };
        if let Some((_, body)) = entries.iter_mut()
            .find(|(candidate, _)| candidate.as_deref() == Some(key.as_str())) {
            *body = Body::Boolean(*value);
        } else {
            entries.push((Some(key.clone()), Body::Boolean(*value)));
        }
    }
    // BaseBundle.unparcel materializes the ArrayMap before putBoolean; hash ordering is
    // restored on write, with stable order for keys sharing one Java String hash.
    entries.sort_by_key(|(key, _)| key.as_deref().map(java_string_hash).unwrap_or(0));
    let mut result = Parcel::new();
    result.borrowed().write(&i32::try_from(entries.len())
        .map_err(|_| StatusCode::BAD_VALUE)?)?;
    for (key, body) in entries {
        match body {
            Body::Raw { start, end } => result.borrowed().append_from(
                original.ok_or(StatusCode::BAD_VALUE)?, start, end - start)?,
            Body::Boolean(value) => {
                result.borrowed().write(&key)?;
                result.borrowed().write(&9i32)?; // Parcel.VAL_BOOLEAN
                result.borrowed().write(&value)?;
            }
        }
    }
    Ok(result)
}

impl std::fmt::Debug for Bundle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0.as_ref() {
            Payload::Empty { .. } => f.write_str("Bundle(Empty)"),
            Payload::Parcelled { length, .. } => {
                f.debug_tuple("Bundle(Parcelled)").field(length).finish()
            }
        }
    }
}

impl Bundle {
    /// Original Bundle.getSize reads only the existing lazy Parcel, without unparcelling.
    pub fn parcelled_data_size_for_launch(&self) -> i32 {
        match self.0.as_ref() {
            Payload::Empty { .. } => 0,
            Payload::Parcelled { data, .. } => data.enter().get_data_size(),
        }
    }

    /// Original BaseBundle.mWeakParcelledData reference to this same Parcel.
    /// It does not retain a buffer or turn a shallow Bundle copy into its owner.
    pub fn weak_source_parcel(&self) -> Option<std::sync::Weak<SourceParcel>> {
        match self.0.as_ref() { Payload::Empty { .. } => None,
            Payload::Parcelled { data, .. } => Some(Arc::downgrade(data)) }
    }

    /// Original admitted primitive readArrayMap path for a retained Bundle.
    /// Count and each value commit at their original points; this does not
    /// aggregate the map before publication or invoke a foreign creator under
    /// the payload guard. Object CREATOR paths remain explicitly unpaired.
    pub fn unparcel_scalar_map(&self,
        mut count: impl FnMut(i32) -> Result<(), native_handler_runtime::CallbackFailure>,
        entry: impl FnMut(Option<Vec<u16>>, OriginalScalarValue)
            -> Result<(), native_handler_runtime::CallbackFailure>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.unparcel_original_map(false, |size, _sorted| count(size), entry)
    }

    /// Original PersistableBundle/BaseBundle readArrayMap entry: expose the real
    /// sorted=!parcelledByNative fact, not a second PB decoder or copied body.
    pub fn unparcel_persistable_map(&self,
        count: impl FnMut(i32, bool) -> Result<(), native_handler_runtime::CallbackFailure>,
        entry: impl FnMut(Option<Vec<u16>>, OriginalScalarValue)
            -> Result<(), native_handler_runtime::CallbackFailure>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.unparcel_original_map(true, count, entry)
    }

    fn unparcel_original_map(&self, persistable: bool,
        mut count: impl FnMut(i32, bool) -> Result<(), native_handler_runtime::CallbackFailure>,
        mut entry: impl FnMut(Option<Vec<u16>>, OriginalScalarValue)
            -> Result<(), native_handler_runtime::CallbackFailure>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let Payload::Parcelled { data, magic, .. } = self.0.as_ref() else {
            count(0, true)?;
            return Ok(());
        };
        if *magic != BUNDLE_MAGIC && *magic != BUNDLE_MAGIC_NATIVE {
            return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported, "Native Bundle native-map unparcel has not been paired")));
        }
        // BaseBundle consumes the retained Parcel's current cursor. A negative
        // count returns before its try/finally and a later call resumes there;
        // never silently reset the retained Parcel to its initial position.
        use native_binder_death::proxy::{read_int, read_long, read_float, read_string16_original};
        let size = {
            let data = data.enter();
            read_int(data.borrowed_ref())
        };
        count(size, *magic == BUNDLE_MAGIC)?;
        for _ in 0..size {
            let (key, value) = {
                let source = data.enter();
                let parcel = source.borrowed_ref();
                let key = read_string16_original(parcel)?;
                let tag = read_int(parcel);
                let value = match tag {
                    -1 => OriginalScalarValue::Null,
                    0 => OriginalScalarValue::String(read_string16_original(parcel)?),
                    1 => OriginalScalarValue::Integer(read_int(parcel)),
                    5 => OriginalScalarValue::Short(read_int(parcel) as i16),
                    20 => OriginalScalarValue::Byte(read_int(parcel) as i8),
                    29 => OriginalScalarValue::Character(read_int(parcel) as u16),
                    3 => OriginalScalarValue::Bundle(Self::read_nullable_original(parcel)?),
                    25 if persistable => OriginalScalarValue::PersistableBundle(
                        Self::read_nullable_original(parcel)?),
                    4 | 11 | 12 | 16 => OriginalLazyValue::read(tag, data, parcel)?
                        .map_or(OriginalScalarValue::Null, OriginalScalarValue::Lazy),
                    6 => OriginalScalarValue::Long(read_long(parcel)),
                    7 => OriginalScalarValue::Float(read_float(parcel)),
                    // Parcel's aligned eight-byte value is bit-preserving. No
                    // conversion of the floating-point value or NaN is performed.
                    8 => OriginalScalarValue::Double(f64::from_bits(read_long(parcel) as u64)),
                    9 => OriginalScalarValue::Boolean(read_int(parcel) != 0),
                    18 if !persistable => OriginalScalarValue::IntArray(
                        native_binder_death::proxy::create_int_array_classified(parcel)?),
                    15 if !persistable => OriginalScalarValue::Binder(
                        native_binder_death::proxy::read_strong_binder(parcel)),
                    _ => return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::Unsupported,
                        format!("Native Bundle boxed value reader {tag} has not been paired")))),
                };
                (key, value)
            };
            // ArrayMap.append's descending-hash warning can invoke the original
            // Log callback. Do not put a non-reentrant payload guard around it;
            // a reentrant access must observe the same retained Parcel cursor.
            entry(key, value)?;
        }
        Ok(())
    }

    /// Parcel.readBundle/readPersistableBundle nullable envelope, retaining the
    /// constructor's original Runtime/IllegalState errors on a nonnegative body.
    pub fn read_nullable_original(parcel: &BorrowedParcel<'_>)
        -> Result<Option<Self>, native_handler_runtime::CallbackFailure> {
        let start = parcel.get_data_position();
        if native_binder_death::proxy::read_int(parcel) < 0 { return Ok(None); }
        unsafe { parcel.set_data_position(start) }.map_err(|status|
            native_binder_death::failure::status_to_callback_failure(
                native_binder_death::proxy::parcel_write_failure(status as i32)))?;
        Self::read_original_body(parcel).map(Some)
    }

    /// Original BaseBundle constructor body (not nullable Parcel.readBundle).
    pub fn read_original_body(parcel: &BorrowedParcel<'_>)
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        use native_binder_death::proxy::read_int;
        let length = read_int(parcel);
        if length < 0 {
            return Err(native_throwable_sdk::runtime_exception_message(Some(&
                format!("Bad length in parcel: {length}").to_utf16_vec())));
        }
        if length == 0 { return Ok(Self::empty()); }
        if length % 4 != 0 {
            return Err(native_throwable_sdk::illegal_state_message(Some(&
                format!("Bundle length is not aligned by 4: {length}").to_utf16_vec())));
        }
        let magic = read_int(parcel);
        if magic != BUNDLE_MAGIC && magic != BUNDLE_MAGIC_NATIVE {
            return Err(native_throwable_sdk::illegal_state_message(Some(&
                format!("Bad magic number for Bundle: 0x{:x}", magic as u32)
                    .to_utf16_vec())));
        }
        let offset = parcel.get_data_position();
        let end = offset.checked_add(length).ok_or_else(||
            native_throwable_sdk::illegal_argument_message(Some(&
                format!("Addition overflow: {offset} + {length}")
                    .to_utf16_vec())))?;
        unsafe { parcel.set_data_position(end) }.map_err(binder::Status::from)
            .map_err(native_binder_death::failure::status_to_callback_failure)?;
        let mut data = Parcel::new();
        data.borrowed().append_from(parcel, offset, length).map_err(binder::Status::from)
            .map_err(native_binder_death::failure::status_to_callback_failure)?;
        unsafe { data.borrowed_ref().set_data_position(0) }.map_err(binder::Status::from)
            .map_err(native_binder_death::failure::status_to_callback_failure)?;
        let has_file_descriptors = native_binder_death::proxy::has_file_descriptors(data.borrowed_ref());
        Ok(Self(Arc::new(Payload::Parcelled { magic, length, data: SourceParcel::new(data),
            has_file_descriptors, sync_booleans: Mutex::new(Vec::new()),
            defusable: std::sync::atomic::AtomicBool::new(false) })))
    }

    /// Same BaseBundle.getInt caught cast when a retained object-map value is not
    /// an Integer. The original Log.w and captured ClassCastException stay here.
    pub fn get_int_type_warning(name: &str, actual_class: &str, default: i32)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        int_type_warning(Some(name), actual_class, default)
            .map_err(crate::native_log_wtf::LogPrintFailure::into_callback_failure)
    }
    /// BaseBundle.getFloat's caught cast and original boxed default spelling.
    pub fn get_float_type_warning(name: &str, actual_class: &str, default: f32)
        -> Result<f32, native_handler_runtime::CallbackFailure> {
        metadata_type_warning(Some(name), actual_class, "Float", || native_float_sdk::to_string(default))
            .map_err(crate::native_log_wtf::LogPrintFailure::into_callback_failure)?;
        Ok(default)
    }

    /// BaseBundle.getBoolean's same caught ClassCastException and two Log.w calls.
    /// An object-map reader supplies the actual boxed class, not a coerced boolean.
    pub fn get_boolean_type_warning(name: &str, actual_class: &str, default: bool)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        metadata_type_warning(Some(name), actual_class, "Boolean", || default.to_string())
            .map_err(crate::native_log_wtf::LogPrintFailure::into_callback_failure)?;
        Ok(default)
    }

    /// BaseBundle.getLong's boxed Long cast and original two warning calls.
    pub fn get_long_type_warning(name: &str, actual_class: &str, default: i64)
        -> Result<i64, native_handler_runtime::CallbackFailure> {
        metadata_type_warning(Some(name), actual_class, "Long", || default.to_string())
            .map_err(crate::native_log_wtf::LogPrintFailure::into_callback_failure)?;
        Ok(default)
    }

    /// Original keySet of this retained Bundle. No Parcelable creator is called while
    /// collecting the already-framed map's keys, and null keys stay distinct from empty.
    pub fn parcelled_keys(&self) -> Result<Vec<Option<String>>, StatusCode> {
        Ok(self.sync_raw_entries()?.into_iter().map(|entry| entry.key).collect())
    }

    /// `Bundle.getParcelable(key, clazz)`'s retained body after its class check. The
    /// supplied owner invokes the real creator only after this extra field guard has
    /// ended; no copied business object or foreign object-layout cast is returned.
    pub fn parcelable_body_for_class(&self, key: &str, expected_class: &str)
        -> Result<StorageSessionParcelable<Parcel>, StatusCode> {
        let Payload::Parcelled { data, .. } = self.0.as_ref() else {
            return Ok(StorageSessionParcelable::Value(None));
        };
        data.with_cursor_restored(|parcel| {
            let entries = scan_sync_map(parcel)?;
            let Some(entry) = entries.iter().rev().find(|entry| entry.key.as_deref() == Some(key))
                else { return Ok(StorageSessionParcelable::Value(None)); };
            if entry.is_null { return Ok(StorageSessionParcelable::Value(None)); }
            if entry.tag != 4 { return Ok(StorageSessionParcelable::TypeWarning); }
            unsafe { parcel.set_data_position(entry.start)?; }
            let _: Option<String> = parcel.read()?;
            let _: i32 = parcel.read()?;
            let length: i32 = parcel.read()?;
            let start = parcel.get_data_position();
            let end = start.checked_add(length).filter(|end| *end <= entry.end)
                .ok_or(StatusCode::BAD_VALUE)?;
            let class: Option<String> = parcel.read()?;
            if class.as_deref() != Some(expected_class) {
                return Ok(StorageSessionParcelable::TypeWarning);
            }
            let body_start = parcel.get_data_position();
            let body_length = end.checked_sub(body_start).filter(|length| *length >= 0)
                .ok_or(StatusCode::BAD_VALUE)?;
            let mut body = Parcel::new();
            body.append_from(parcel, body_start, body_length)?;
            unsafe { body.set_data_position(0)?; }
            Ok(StorageSessionParcelable::Value(Some(body)))
        })
    }

    fn sync_raw_entries(&self) -> Result<Vec<SyncRawEntry>, StatusCode> {
        let Payload::Parcelled { data, .. } = self.0.as_ref() else {
            return Ok(Vec::new());
        };
        data.with_cursor_restored(scan_sync_map)
    }

    /// Original BaseBundle key lookup, after walking the whole lazy ArrayMap body.
    /// Keeps UTF16 key units and retains object-table entries in this Bundle's Parcel.
    /// Unmigrated eager value kinds remain explicit decode errors, not absent keys.
    pub fn contains_key(&self, key: Option<&str>) -> Result<bool, native_handler_runtime::CallbackFailure> {
        let needle = key.map(|key| key.to_utf16_vec());
        let mut found = false;
        if let Payload::Parcelled { data, .. } = self.0.as_ref() {
            let outcome = data.with_cursor_restored(|parcel| -> Result<Option<bool>, native_handler_runtime::CallbackFailure> {
                unsafe { parcel.set_data_position(0).map_err(binder::Status::from)
                    .map_err(native_binder_death::failure::status_to_callback_failure)?; }
                let count = native_binder_death::proxy::read_int(parcel);
                if count < 0 {
                    return Ok(None);
                }
                let mut hit = false;
                for _ in 0..count {
                    let candidate = native_binder_death::proxy::read_string16(parcel);
                    let tag = native_binder_death::proxy::read_int(parcel);
                    if tag == 15 { // Parcel.VAL_IBINDER, eagerly read as in readValue.
                        let value = native_binder_death::proxy::read_strong_binder(parcel);
                        drop(value);
                    } else {
                        scan_sync_value(parcel, tag).map_err(binder::Status::from)
                            .map_err(native_binder_death::failure::status_to_callback_failure)?;
                    }
                    hit |= candidate == needle;
                }
                Ok(Some(hit))
            })?;
            match outcome {
                None => {
                    // Fresh Bundle(Parcel) has mMap=null. A negative map count leaves it
                    // null in initializeFromParcelLocked; the following containsKey call
                    // throws at that real null receiver rather than returning absent.
                    let message: Vec<u16> = "Attempt to invoke virtual method 'boolean android.util.ArrayMap.containsKey(java.lang.Object)' on a null object reference"
                        .to_utf16_vec();
                    return Err(native_throwable_sdk::null_pointer_message(Some(&message)));
                }
                Some(hit) => found = hit,
            }
        }
        // Materialization precedes lookup even if this key has a pending map mutation.
        if let Some(key) = key {
            if let Some((_, value)) = self.0.sync_booleans().lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter().find(|(candidate, _)| candidate == key) {
                return Ok(value.is_some());
            }
        }
        Ok(found)
    }

    /// `BaseBundle.containsKey` on the original mutable Sync-extras Bundle reference. Parsing
    /// walks validated value envelopes without creating unrelated lazy Account Parcelables.
    pub fn sync_contains_key(&self, key: &str) -> Result<bool, StatusCode> {
        if let Some((_, value)) = self.0.sync_booleans().lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().find(|(candidate, _)| candidate == key) {
            return Ok(value.is_some());
        }
        Ok(self.sync_raw_entries()?.iter().any(|entry| entry.key.as_deref() == Some(key)))
    }

    /// `BaseBundle.getBoolean(key, defaultValue)`. A present null has the default result; a
    /// wrong boxed type logs the original warning category before returning that default.
    pub fn sync_get_boolean(&self, key: &str, default: bool) -> Result<bool, StatusCode> {
        if let Some((_, value)) = self.0.sync_booleans().lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().find(|(candidate, _)| candidate == key) {
            return Ok(value.unwrap_or(default));
        }
        let entries = self.sync_raw_entries()?;
        let Some(entry) = entries.iter().rev().find(|entry| entry.key.as_deref() == Some(key))
        else { return Ok(default); };
        if let Some(value) = entry.boolean { return Ok(value); }
        if entry.is_null { return Ok(default); }
        let actual_type = match entry.tag {
            0 => "java.lang.String", 1 => "java.lang.Integer", 4 => "android.accounts.Account",
            6 => "java.lang.Long", 7 => "java.lang.Float", 8 => "java.lang.Double",
            _ => "a non-Boolean value",
        };
        crate::native_log_output::warning(crate::native_log_output::MAIN, "Bundle", &format!(
            "Key {key} expected Boolean but value was a {actual_type}.  The default value {default} was returned."
        ));
        crate::native_log_output::warning(crate::native_log_output::MAIN, "Bundle",
            "Attempt to cast generated internal exception: java.lang.ClassCastException");
        Ok(default)
    }

    /// `BaseBundle.putBoolean` mutates the same object observed by all retained references.
    /// The original map is validated now, before recording the write, as Java's `unparcel()` is
    /// performed at this call site; non-Boolean values and Binder/FD spans stay in the Bundle.
    pub fn sync_put_boolean(&self, key: &str, value: bool) -> Result<(), StatusCode> {
        self.sync_raw_entries()?;
        let mut writes = self.0.sync_booleans().lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, existing)) = writes.iter_mut().find(|(candidate, _)| candidate == key) {
            *existing = Some(value);
        } else {
            writes.push((key.to_owned(), Some(value)));
        }
        Ok(())
    }

    /// BaseBundle.size for the value kinds admitted by ContentResolver's Sync extras.
    /// Account Parcelable bodies stay lazy here: size must not call Account.CREATOR or
    /// its AccountManager access notification before SyncManager's empty-account return.
    pub fn sync_size(&self) -> Result<usize, StatusCode> {
        let entries = self.sync_raw_entries()?;
        let writes = self.0.sync_booleans().lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(entries.iter().filter(|entry| !writes.iter().any(|(key, value)|
            value.is_none() && entry.key.as_deref() == Some(key))).count()
            + writes.iter().filter(|(key, value)| value.is_some()
                && !entries.iter().any(|entry| entry.key.as_deref() == Some(key))).count())
    }

    /// Original BaseBundle.getInt(key, default), including null/type-default distinctions.
    /// The real caught ClassCastException and Log.w output failure stay owned by Bundle.
    #[allow(clippy::result_large_err)]
    pub fn sync_get_int(&self, key: &str, default: i32) -> Result<i32, SyncIntReadError> {
        let mutation = self.0.sync_booleans().lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().find(|(candidate, _)| candidate == key).map(|(_, value)| *value);
        let value = match mutation {
            Some(None) => ProjectedMetadataValue::Absent,
            Some(Some(value)) => ProjectedMetadataValue::Boolean(value),
            None => {
                let entries = self.sync_raw_entries().map_err(SyncIntReadError::Parcel)?;
                let Some(entry) = entries.iter().rev().find(|entry| entry.key.as_deref() == Some(key))
                    else { return Ok(default); };
                if let Some(value) = entry.integer { return Ok(value); }
                if entry.is_null { return Ok(default); }
                match entry.tag {
                    9 => ProjectedMetadataValue::Boolean(entry.boolean.unwrap_or(false)),
                    7 => ProjectedMetadataValue::FloatBits(0),
                    0 => ProjectedMetadataValue::String(""),
                    // Only the class is used by the original caught cast and warning.
                    _ => return int_type_warning(Some(key), match entry.tag {
                        4 => "android.accounts.Account", 6 => "java.lang.Long",
                        8 => "java.lang.Double", _ => "a non-Integer value",
                    }, default)
                        .map_err(SyncIntReadError::Output),
                }
            }
        };
        projected_get_int(Some(key), value, default).map_err(SyncIntReadError::Output)
    }

    // initializeFromParcelLocked with a negative count leaves a fresh mMap null.
    // The subsequent get() dereference is distinct from containsKey's receiver;
    // construct its original Throwable only after leaving the Parcel field guard.
    fn require_get_map(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        if let Payload::Parcelled { data, .. } = self.0.as_ref() {
            let negative = data.with_cursor_restored(|parcel| -> Result<bool, native_handler_runtime::CallbackFailure> {
                unsafe { parcel.set_data_position(0).map_err(binder::Status::from)
                    .map_err(native_binder_death::failure::status_to_callback_failure)?; }
                Ok(native_binder_death::proxy::read_int(parcel) < 0)
            })?;
            if negative {
                return Err(native_throwable_sdk::null_pointer_message(Some(&
                    "Attempt to invoke virtual method 'java.lang.Object android.util.ArrayMap.get(java.lang.Object)' on a null object reference"
                        .to_utf16_vec())));
            }
        }
        Ok(())
    }

    /// BaseBundle.getInt for an actual Bundle object, preserving the original
    /// fresh negative-map null receiver and owned type-warning/print failures.
    pub fn get_int(&self, key: &str, default: i32)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        self.require_get_map()?;
        self.sync_get_int(key, default).map_err(|error| match error {
            SyncIntReadError::Parcel(status) =>
                native_binder_death::failure::status_to_callback_failure(status.into()),
            SyncIntReadError::Output(error) => error.into_callback_failure(),
        })
    }

    /// Bundle.getBinder on the reached integer/Binder ResultReceiver payload.
    /// The original Parcel's object table retains the same Binder; no consumer
    /// decodes an IBinder from an integer or copies its allocating owner.
    pub fn get_binder(&self, key: &str)
        -> Result<Option<SpIBinder>, native_handler_runtime::CallbackFailure> {
        self.require_get_map()?;
        let mutation = self.0.sync_booleans().lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().find(|(candidate, _)| candidate == key).map(|(_, value)| *value);
        if let Some(mutation) = mutation {
            if mutation.is_none() { return Ok(None); }
            metadata_type_warning_target(Some(key), "java.lang.Boolean", "IBinder",
                "android.os.IBinder", || "<null>".into())
                .map_err(crate::native_log_wtf::LogPrintFailure::into_callback_failure)?;
            return Ok(None);
        }
        let entries = self.sync_raw_entries().map_err(binder::Status::from)
            .map_err(native_binder_death::failure::status_to_callback_failure)?;
        let Some(entry) = entries.iter().rev().find(|entry| entry.key.as_deref() == Some(key))
            else { return Ok(None); };
        if entry.is_null { return Ok(None); }
        if entry.tag == 15 {
            let Payload::Parcelled { data, .. } = self.0.as_ref()
                else { unreachable!("Binder entry belongs to its original Parcel") };
            return data.with_cursor_restored(|parcel| {
                unsafe { parcel.set_data_position(entry.start).map_err(binder::Status::from)
                    .map_err(native_binder_death::failure::status_to_callback_failure)?; }
                let _ = native_binder_death::proxy::read_string16(parcel);
                let _ = native_binder_death::proxy::read_int(parcel);
                Ok(native_binder_death::proxy::read_strong_binder(parcel))
            });
        }
        let class = match entry.tag {
            0 => "java.lang.String", 1 => "java.lang.Integer", 6 => "java.lang.Long",
            7 => "java.lang.Float", 8 => "java.lang.Double", 9 => "java.lang.Boolean",
            // No Parcelable creator or unpaired eager value is replaced by
            // this selected scalar reader; their original owners remain pending.
            _ => return Err(native_binder_death::failure::status_to_callback_failure(
                StatusCode::BAD_TYPE.into())),
        };
        metadata_type_warning_target(Some(key), class, "IBinder",
            "android.os.IBinder", || "<null>".into())
            .map_err(crate::native_log_wtf::LogPrintFailure::into_callback_failure)?;
        Ok(None)
    }

    /// Original BaseBundle.remove on this retained object. Validate/unparcel first, then
    /// erase the key, without invoking an unrelated Account creator or dropping its owner.
    pub fn sync_remove(&self, key: &str) -> Result<(), StatusCode> {
        self.sync_raw_entries()?;
        let mut writes = self.0.sync_booleans().lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, value)) = writes.iter_mut().find(|(candidate, _)| candidate == key) {
            *value = None;
        } else { writes.push((key.to_owned(), None)); }
        Ok(())
    }

    /// Original Sync Bundle map traversal. The owned Parcel snapshot releases the Bundle
    /// lock before Account's creator may call the AccountManager Binder authority.
    pub fn sync_entries<A>(&self,
        read_account: impl Fn(&BorrowedParcel<'_>) -> Result<A, StatusCode>)
        -> Result<Vec<(Option<String>, SyncValue<A>)>, StatusCode> {
        self.sync_entries_typed(read_account).map_err(|failure| match failure {
            SyncReadError::Parcel(status) | SyncReadError::Account(status) => status,
        })
    }

    /// The same original traversal with Account.CREATOR's typed unchecked failure intact.
    /// The callback runs without the Bundle lock and before the decoded entry is published.
    pub fn sync_entries_typed<A, E>(&self,
        read_account: impl Fn(&BorrowedParcel<'_>) -> Result<A, E>)
        -> Result<Vec<(Option<String>, SyncValue<A>)>, SyncReadError<E>> {
        let writes = self.0.sync_booleans().lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Payload::Parcelled { data, .. } = self.0.as_ref() else {
            let mut entries: Vec<_> = writes.into_iter()
                .filter_map(|(key, value)| value.map(|value| (Some(key), SyncValue::Boolean(value)))).collect();
            entries.sort_by_key(|(key, _)| key.as_deref().map(java_string_hash).unwrap_or(0));
            return Ok(entries);
        };
        let mut snapshot = Parcel::new();
        {
            let data = data.enter();
            snapshot.borrowed().append_from(data.borrowed_ref(), 0,
                data.borrowed_ref().get_data_size())?;
        }
        let parcel = snapshot.borrowed_ref();
        unsafe { parcel.set_data_position(0)?; }
        let count: i32 = parcel.read()?;
        if count < 0 { return Err(StatusCode::BAD_VALUE.into()); }
        let mut entries = Vec::new();
        let mut applied = vec![false; writes.len()];
        for _ in 0..count {
            let key: Option<String> = parcel.read()?;
            let tag: i32 = parcel.read()?;
            if let Some((index, (_, replacement))) = writes.iter().enumerate()
                .find(|(_, (candidate, _))| key.as_deref() == Some(candidate.as_str())) {
                // A replaced lazy Account is not read by the original map after putBoolean.
                scan_sync_value(parcel, tag)?;
                applied[index] = true;
                if let Some(replacement) = replacement {
                    entries.push((key, SyncValue::Boolean(*replacement)));
                }
                continue;
            }
            let value = match tag {
                -1 => SyncValue::Null,
                0 => match parcel.read::<Option<String>>()? {
                    None => SyncValue::Null, Some(value) => SyncValue::String(value),
                },
                1 => SyncValue::Integer(parcel.read()?),
                6 => SyncValue::Long(parcel.read()?),
                7 => SyncValue::Float(parcel.read()?),
                8 => SyncValue::Double(parcel.read()?),
                9 => SyncValue::Boolean(parcel.read()?),
                4 => {
                    let length: i32 = parcel.read()?;
                    let start = parcel.get_data_position();
                    if length < 0 || start.checked_add(length)
                        .filter(|end| *end <= parcel.get_data_size()).is_none() {
                        return Err(StatusCode::BAD_VALUE.into());
                    }
                    let class_name: Option<String> = parcel.read()?;
                    if class_name.as_deref() != Some("android.accounts.Account") {
                        return Err(StatusCode::BAD_TYPE.into());
                    }
                    let value = read_account(parcel).map_err(SyncReadError::Account)?;
                    let actual = parcel.get_data_position() - start;
                    if actual != length {
                        crate::native_log_wtf::wtf_stack(crate::native_log_wtf::SYSTEM, "Parcel", &format!(
                            "Unparcelling of Account of type VAL_PARCELABLE consumed {actual} bytes, but {length} expected."));
                    }
                    SyncValue::Account(value)
                },
                _ => return Err(StatusCode::BAD_TYPE.into()),
            };
            entries.push((key, value));
        }
        for (index, (key, value)) in writes.into_iter().enumerate() {
            if !applied[index] {
                if let Some(value) = value { entries.push((Some(key), SyncValue::Boolean(value))); }
            }
        }
        // ArrayMap exposes hash order even for BUNDLE_MAGIC_NATIVE's grouped input.
        entries.sort_by_key(|(key, _)| key.as_deref().map(java_string_hash).unwrap_or(0));
        Ok(entries)
    }

    /// `BaseBundle.getStringArrayList`: first walk the map using Parcel's lazy value
    /// boundaries, then decode only the requested list. Unrelated lazy values do not need
    /// their Parcelable owners loaded. Null lists and null string elements stay distinct.
    pub fn string_array_list(&self, key: &str) -> Result<StringArrayListRead, StatusCode> {
        let Payload::Parcelled { data, .. } = self.0.as_ref() else {
            return Ok(StringArrayListRead::Value(None));
        };
        enum Entry { Null, Other, List { start: i32, length: i32 } }
        let data = data.enter();
        let parcel = data.borrowed_ref();
        unsafe { parcel.set_data_position(0)?; }
        let count: i32 = parcel.read()?;
        // A negative map count leaves BaseBundle without a map, not an empty successful map.
        if count < 0 { return Err(StatusCode::BAD_VALUE); }
        let mut selected = Entry::Null;
        for _ in 0..count {
            let entry_key: Option<String> = parcel.read()?;
            let tag: i32 = parcel.read()?;
            let entry = match tag {
                -1 => Entry::Null,
                0 => if parcel.read::<Option<String>>()?.is_none() {
                    Entry::Null
                } else { Entry::Other },
                1 | 9 => { let _: i32 = parcel.read()?; Entry::Other },
                3 => if Self::read_nullable(parcel)?.is_none() {
                    Entry::Null
                } else { Entry::Other },
                // Parcel.isLengthPrefixed: readLazyValue skips these bodies even when
                // their creators are not required by this typed getter.
                2 | 4 | 11 | 12 | 16 | 17 | 21 => {
                    let length: i32 = parcel.read()?;
                    if length < 0 { Entry::Null } else {
                        let start = parcel.get_data_position();
                        let end = start.checked_add(length).ok_or(StatusCode::BAD_VALUE)?;
                        unsafe { parcel.set_data_position(end)?; }
                        if tag == 11 { Entry::List { start, length } }
                        else { Entry::Other }
                    }
                }
                // Other non-lazy value kinds have not been admitted by this consumer.
                _ => return Err(StatusCode::BAD_VALUE),
            };
            if entry_key.as_deref() == Some(key) { selected = entry; }
        }
        let (start, length) = match selected {
            Entry::Null => return Ok(StringArrayListRead::Value(None)),
            Entry::Other => return Ok(StringArrayListRead::TypeWarning),
            Entry::List { start, length } => (start, length),
        };
        unsafe { parcel.set_data_position(start)?; }
        let count: i32 = parcel.read()?;
        let values = if count < 0 { None } else {
            let mut values = Vec::new();
            values.try_reserve_exact(count as usize).map_err(|_| StatusCode::NO_MEMORY)?;
            for _ in 0..count {
                match parcel.read::<i32>()? {
                    -1 => values.push(None),
                    0 => values.push(parcel.read::<Option<String>>()?),
                    1 | 9 => {
                        let _: i32 = parcel.read()?;
                        return Ok(StringArrayListRead::TypeWarning);
                    }
                    // Container types reject a required String class before reading items.
                    2 | 11 | 12 => {
                        let _: i32 = parcel.read()?; // Parcel.readValue's length prefix
                        return Ok(StringArrayListRead::TypeWarning);
                    }
                    _ => return Err(StatusCode::BAD_VALUE),
                }
            }
            Some(values)
        };
        let actual = parcel.get_data_position() - start;
        if actual != length {
            // Parcel.readValue reports, but does not reject a successfully decoded value.
            // Do not turn this original WTF path into a Native-only BAD_VALUE check.
            let description = match &values {
                None => "null".to_owned(),
                Some(values) => format!("[{}]", values.iter().map(|value|
                    value.as_deref().unwrap_or("null")).collect::<Vec<_>>().join(", ")),
            };
            crate::native_log_wtf::wtf_stack(crate::native_log_wtf::SYSTEM, "Parcel", &format!(
                "Unparcelling of {description} of type VAL_LIST  consumed {actual} bytes, but {length} expected."));
        }
        Ok(StringArrayListRead::Value(values))
    }

    /// StorageUserConnection's actual getParcelable(EXTRA_ERROR, ParcelableException)
    /// over this same lazy Bundle. Other keys, including sessionId, are ignored by the
    /// getter. The declaring owner reads only its own body; no Throwable lives in Bundle.
    #[cfg(target_os = "android")]
    pub fn storage_session_error<T>(&self, error_key: &str, expected_class: &str,
        read_error: impl Fn(&BorrowedParcel<'_>) -> Result<T, native_handler_runtime::CallbackFailure>,
        object_text: impl Fn(&T) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure>)
        -> Result<Option<T>, native_handler_runtime::CallbackFailure> {
        use native_binder_death::proxy::{read_int, read_string16_original};
        use native_handler_runtime::CallbackFailure;
        let mut selected = None;
        self.unparcel_scalar_map(|_| Ok(()), |key, value| {
            if key.as_ref().is_some_and(|key| key.iter().copied().eq(error_key.encode_utf16())) {
                selected = Some(value);
            }
            Ok(())
        })?;
        let Some(value) = selected else { return Ok(None); };
        let value = match value {
            OriginalScalarValue::Null | OriginalScalarValue::String(None) => return Ok(None),
            OriginalScalarValue::Lazy(lazy) if lazy.tag() == 4 => {
                // This is the successful typed mismatch producer, separate from an
                // OOM/error while constructing that error. It never classifies by text.
                let mut type_error = false;
                let result = lazy.enter().apply(|parcel| {
                    read_int(parcel); // same VAL_PARCELABLE
                    let length = read_int(parcel);
                    let start = parcel.get_data_position();
                    let name = read_string16_original(parcel)?;
                    let result = match name {
                        None => None,
                        Some(name) if name.iter().copied().eq(expected_class.encode_utf16()) => Some(read_error(parcel)?),
                        Some(name) => {
                            let mut message = "Parcelable creator ".to_utf16_vec();
                            message.extend_from_slice(&name);
                            message.extend(format!(" is not a subclass of required class {expected_class} provided in the parameter").encode_utf16());
                            let error = crate::native_os_exceptions::bad_type_parcelable_exception::BadTypeParcelableException::
                                with_message(Some(&message))?.into_failure();
                            type_error = true;
                            return Err(error);
                        }
                    };
                    let actual = parcel.get_data_position().wrapping_sub(start);
                    if actual != length {
                        // readValue checks length AFTER decode and logs WTF; it neither
                        // hard-bounds the body nor seeks to the supplied length.
                        let mut warning = "Unparcelling of ".to_utf16_vec();
                        warning.extend(match result.as_ref() { Some(value) => object_text(value)?,
                            None => "null".to_utf16_vec() });
                        warning.extend(format!(" of type VAL_PARCELABLE  consumed {actual} bytes, but {length} expected.").encode_utf16());
                        crate::native_log_wtf::wtf_stack_units(crate::native_log_wtf::SYSTEM, "Parcel", &warning)
                            .map_err(crate::native_log_wtf::LogPrintFailure::into_callback_failure)?;
                    }
                    Ok(result)
                });
                match result {
                    Ok(value) => return Ok(value),
                    Err(error) => {
                        let readout = native_throwable_sdk::borrowed_readout(&error);
                        if should_defuse() && is_bad_parcelable(&error) {
                            let readout = readout.ok_or_else(|| error.clone())?;
                            unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 5,
                                &"Bundle".to_utf16_vec(),
                                &format!("Failed to parse item {error_key}, returning null.").to_utf16_vec(), readout) }
                                .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
                            return Ok(None);
                        }
                        if type_error { Self::storage_session_type_warning(error_key, expected_class, &error)?;
                            return Ok(None); }
                        return Err(error);
                    }
                }
            }
            value => value,
        };
        let actual = match value {
            OriginalScalarValue::Integer(_) => "java.lang.Integer",
            OriginalScalarValue::IntArray(_) => "[I",
            OriginalScalarValue::Short(_) => "java.lang.Short",
            OriginalScalarValue::Byte(_) => "java.lang.Byte", OriginalScalarValue::Character(_) => "java.lang.Character",
            OriginalScalarValue::String(_) => "java.lang.String", OriginalScalarValue::Long(_) => "java.lang.Long",
            OriginalScalarValue::Float(_) => "java.lang.Float", OriginalScalarValue::Double(_) => "java.lang.Double",
            OriginalScalarValue::Boolean(_) => "java.lang.Boolean", OriginalScalarValue::Bundle(_) => "android.os.Bundle",
            OriginalScalarValue::Binder(_) => "android.os.IBinder",
            OriginalScalarValue::PersistableBundle(_) => "android.os.PersistableBundle",
            OriginalScalarValue::Lazy(_) => "java.lang.Object", OriginalScalarValue::Null => unreachable!(),
        };
        let message = format!("Cannot cast {actual} to {expected_class}").to_utf16_vec();
        let error: CallbackFailure = native_throwable_sdk::class_cast_message(Some(&message));
        Self::storage_session_type_warning(error_key, expected_class, &error)?;
        Ok(None)
    }

    /// Original BaseBundle.get(key, clazz) warning after the getter's short source loan
    /// ends. The actual caught ClassCast/BadType error supplies its original stack/cause.
    #[cfg(target_os = "android")]
    pub fn storage_session_type_warning(key: &str, expected: &str,
        error: &native_handler_runtime::CallbackFailure)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        crate::native_log_output::warning_record(crate::native_log_output::MAIN, "Bundle", &format!(
            "Key {key} expected {expected} but value was of a different type.  The default value <null> was returned."));
        let readout = native_throwable_sdk::borrowed_readout(error).ok_or_else(|| error.clone())?;
        unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 5,
            &"Bundle".to_utf16_vec(), &"Attempt to cast generated internal exception:".to_utf16_vec(), readout) }
            .map(|_| ()).map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)
    }

    /// `CacheQuotaService`'s one `putParcelableList("requests", hints)` result Bundle.
    /// The list and each non-null Parcelable use `Parcel.writeValue`'s separate length
    /// prefixes; the supplied owner writes only its own CacheQuotaHint body. This is not a
    /// generic Bundle value framework or a CacheQuotaHint implementation in Bundle.
    pub fn from_cache_quota_requests<T>(key: &str, values: Option<&[Option<T>]>,
        class_name: &str,
        write_item: impl Fn(&T, &mut BorrowedParcel<'_>) -> Result<(), StatusCode>)
        -> Result<Self, StatusCode> {
        let mut data = Parcel::new();
        data.borrowed().write(&1i32)?; // ArrayMap size
        data.borrowed().write(&Some(key.to_owned()))?;
        data.borrowed().write(&11i32)?; // Parcel.VAL_LIST
        let list_length_position = data.borrowed_ref().get_data_position();
        data.borrowed().write(&-1i32)?;
        let list_start = data.borrowed_ref().get_data_position();
        match values {
            None => data.borrowed().write(&-1i32)?,
            Some(values) => {
                data.borrowed().write(&i32::try_from(values.len())
                    .map_err(|_| StatusCode::BAD_VALUE)?)?;
                for item in values {
                    match item {
                        None => data.borrowed().write(&-1i32)?, // Parcel.VAL_NULL
                        Some(item) => {
                            data.borrowed().write(&4i32)?; // Parcel.VAL_PARCELABLE
                            let item_length_position = data.borrowed_ref().get_data_position();
                            data.borrowed().write(&-1i32)?;
                            let item_start = data.borrowed_ref().get_data_position();
                            data.borrowed().write(&Some(class_name.to_owned()))?;
                            write_item(item, &mut data.borrowed())?;
                            let item_end = data.borrowed_ref().get_data_position();
                            unsafe { data.borrowed_ref().set_data_position(item_length_position)? };
                            data.borrowed().write(&(item_end - item_start))?;
                            unsafe { data.borrowed_ref().set_data_position(item_end)? };
                        }
                    }
                }
            }
        }
        let list_end = data.borrowed_ref().get_data_position();
        unsafe { data.borrowed_ref().set_data_position(list_length_position)? };
        data.borrowed().write(&(list_end - list_start))?;
        unsafe { data.borrowed_ref().set_data_position(list_end)? };
        let length = data.borrowed_ref().get_data_size();
        let has_file_descriptors = native_binder_death::proxy::has_file_descriptors(
            data.borrowed_ref());
        Ok(Self(Arc::new(Payload::Parcelled {
            magic: BUNDLE_MAGIC, length, data: SourceParcel::new(data), has_file_descriptors,
            sync_booleans: Mutex::new(Vec::new()),
            defusable: std::sync::atomic::AtomicBool::new(false),
        })))
    }

    /// Reads only the reached `getParcelableArrayList("requests", CacheQuotaHint.class)`
    /// value; each item body is parsed by the original CacheQuotaHint value owner.
    /// Absent/null lists remain `None`, while a present empty list is `Some(vec![])`.
    pub fn cache_quota_requests<T>(&self, key: &str, class_name: &str,
        read_item: impl Fn(&BorrowedParcel<'_>) -> Result<T, StatusCode>)
        -> Result<Option<Vec<Option<T>>>, StatusCode> {
        let Payload::Parcelled { magic, data, .. } = self.0.as_ref() else {
            return Ok(None);
        };
        if *magic != BUNDLE_MAGIC && *magic != BUNDLE_MAGIC_NATIVE {
            return Err(StatusCode::BAD_VALUE);
        }
        let data = data.enter();
        unsafe { data.borrowed_ref().set_data_position(0)?; }
        let map_count: i32 = data.borrowed_ref().read()?;
        if map_count < 0 { return Err(StatusCode::BAD_VALUE); }
        let mut found = None;
        for _ in 0..map_count {
            let entry_key = data.borrowed_ref().read::<Option<String>>()?
                .ok_or(StatusCode::BAD_VALUE)?;
            if entry_key != key {
                // This admitted RemoteCallback result contains only `requests`. A different
                // entry cannot be skipped without admitting its original readValue type.
                return Err(StatusCode::BAD_VALUE);
            }
            let tag: i32 = data.borrowed_ref().read()?;
            if tag == -1 { found = Some(None); continue; }
            if tag != 11 { return Err(StatusCode::BAD_VALUE); }
            let length: i32 = data.borrowed_ref().read()?;
            if length < 0 { return Err(StatusCode::BAD_VALUE); }
            let list_start = data.borrowed_ref().get_data_position();
            let list_end = list_start.checked_add(length).ok_or(StatusCode::BAD_VALUE)?;
            if list_end > data.borrowed_ref().get_data_size() { return Err(StatusCode::BAD_VALUE); }
            let count: i32 = data.borrowed_ref().read()?;
            if count == -1 { found = Some(None); }
            else {
                if count < -1 { return Err(StatusCode::BAD_VALUE); }
                let mut values = Vec::new();
                values.try_reserve_exact(count as usize).map_err(|_| StatusCode::NO_MEMORY)?;
                for _ in 0..count {
                    let item_tag: i32 = data.borrowed_ref().read()?;
                    if item_tag == -1 { values.push(None); continue; }
                    if item_tag != 4 { return Err(StatusCode::BAD_VALUE); }
                    let item_length: i32 = data.borrowed_ref().read()?;
                    if item_length < 0 { return Err(StatusCode::BAD_VALUE); }
                    let item_start = data.borrowed_ref().get_data_position();
                    let item_end = item_start.checked_add(item_length)
                        .ok_or(StatusCode::BAD_VALUE)?;
                    if item_end > list_end { return Err(StatusCode::BAD_VALUE); }
                    let actual_class = data.borrowed_ref().read::<Option<String>>()?
                        .ok_or(StatusCode::BAD_VALUE)?;
                    if actual_class != class_name { return Err(StatusCode::BAD_VALUE); }
                    values.push(Some(read_item(data.borrowed_ref())?));
                    if data.borrowed_ref().get_data_position() != item_end {
                        return Err(StatusCode::BAD_VALUE);
                    }
                }
                found = Some(Some(values));
            }
            if data.borrowed_ref().get_data_position() != list_end {
                return Err(StatusCode::BAD_VALUE);
            }
        }
        if data.borrowed_ref().get_data_position() != data.borrowed_ref().get_data_size() {
            return Err(StatusCode::BAD_VALUE);
        }
        Ok(found.flatten())
    }

    /// Builds the reached `BaseBundle` map with original ArrayMap hash ordering and the
    /// `Parcel.writeValue` integer/one-Binder Parcelable formats. Duplicate keys replace the
    /// value at their existing ArrayMap slot, just as successive `Bundle.put*` calls do.
    /// Serialization is kept in the shared Bundle owner; ActivityOptions only chooses keys and
    /// values from its one live options instance.
    pub fn from_typed_entries(entries: &[BundleWriteEntry<'_>]) -> Result<Self, StatusCode> {
        let entries: Vec<_> = entries.iter().map(|entry| (Some(entry.key), &entry.value)).collect();
        Self::from_nullable_typed_entries(&entries)
    }

    /// Sync Bundle keys may be null; preserve them separately from the empty String key.
    pub fn from_nullable_typed_entries(entries: &[(Option<&str>, &BundleWriteValue<'_>)])
        -> Result<Self, StatusCode> {
        Self::build_typed_entries(entries).map_err(|error| error.transaction_error())
    }

    /// Same original builder with its typed write failure retained. New original
    /// String16 consumers use this entry, rather than stripping its Throwable
    /// down to the legacy StatusCode return type of the scalar-only builder.
    pub fn from_original_typed_entries(entries:&[BundleWriteEntry<'_>])
        -> Result<Self,native_handler_runtime::CallbackFailure> {
        let entries:Vec<_>=entries.iter().map(|entry|(Some(entry.key),&entry.value)).collect();
        Self::build_typed_entries(&entries)
            .map_err(native_binder_death::failure::status_to_callback_failure)
    }

    fn build_typed_entries(entries:&[(Option<&str>,&BundleWriteValue<'_>)])
        -> Result<Self,binder::Status> {
        if entries.is_empty() { return Ok(Self::empty()); }
        let mut ordered = Vec::with_capacity(entries.len());
        for entry in entries {
            if let Some(index) = ordered.iter().position(|previous: &&(Option<&str>, &BundleWriteValue<'_>)| previous.0 == entry.0) {
                ordered[index] = entry;
            } else {
                ordered.push(entry);
            }
        }
        // ArrayMap binary-searches Java String.hashCode and appends a collision after its
        // existing equal-hash peers. Stable sort preserves their insertion order.
        ordered.sort_by_key(|entry| entry.0.map(java_string_hash).unwrap_or(0));
        let count = i32::try_from(ordered.len()).map_err(|_| StatusCode::BAD_VALUE)?;
        let mut data = Parcel::new();
        native_binder_death::proxy::write_int(&mut data.borrowed(), count)?;
        for entry in ordered {
            let key = entry.0.map(|key| key.to_utf16_vec());
            native_binder_death::proxy::write_string16(&mut data.borrowed(), key.as_deref())?;
            match entry.1 {
                BundleWriteValue::String(None) | BundleWriteValue::StringUtf16(None) | BundleWriteValue::StringList(None) => {
                    data.borrowed().write(&-1i32)?;
                }
                BundleWriteValue::String(Some(value)) => {
                    data.borrowed().write(&0i32)?;
                    data.borrowed().write(value)?;
                }
                BundleWriteValue::StringUtf16(Some(value)) => {
                    native_binder_death::proxy::write_int(&mut data.borrowed(),0)?;
                    native_binder_death::proxy::write_string16(&mut data.borrowed(),Some(value))?;
                }
                BundleWriteValue::StringList(Some(values)) => {
                    data.borrowed().write(&11i32)?;
                    let length_position = data.borrowed_ref().get_data_position();
                    data.borrowed().write(&-1i32)?;
                    let start = data.borrowed_ref().get_data_position();
                    data.borrowed().write(&i32::try_from(values.len())
                        .map_err(|_| StatusCode::BAD_VALUE)?)?;
                    for value in *values {
                        match value {
                            None => data.borrowed().write(&-1i32)?,
                            Some(value) => {
                                data.borrowed().write(&0i32)?;
                                data.borrowed().write(value)?;
                            }
                        }
                    }
                    let end = data.borrowed_ref().get_data_position();
                    unsafe { data.borrowed_ref().set_data_position(length_position)?; }
                    data.borrowed().write(&(end - start))?;
                    unsafe { data.borrowed_ref().set_data_position(end)?; }
                }
                BundleWriteValue::Integer(value) => {
                    native_binder_death::proxy::write_int(&mut data.borrowed(), 1)?; // Parcel.VAL_INTEGER
                    native_binder_death::proxy::write_int(&mut data.borrowed(), *value)?;
                }
                BundleWriteValue::Long(value) => {
                    data.borrowed().write(&6i32)?;
                    data.borrowed().write(value)?;
                }
                BundleWriteValue::Float(value) => {
                    data.borrowed().write(&7i32)?;
                    data.borrowed().write(value)?;
                }
                BundleWriteValue::Double(value) => {
                    data.borrowed().write(&8i32)?;
                    data.borrowed().write(value)?;
                }
                BundleWriteValue::Boolean(value) => {
                    data.borrowed().write(&9i32)?;
                    data.borrowed().write(value)?;
                }
                BundleWriteValue::Binder(value) => {
                    data.borrowed().write(&15i32)?;
                    data.borrowed().write(*value)?;
                }
                BundleWriteValue::Parcelable { class_name, write } => {
                    native_binder_death::proxy::write_int(&mut data.borrowed(), 4)?;
                    let position = data.borrowed_ref().get_data_position();
                    native_binder_death::proxy::write_int(&mut data.borrowed(), -1)?;
                    let start = data.borrowed_ref().get_data_position();
                    let class_name=class_name.to_utf16_vec();
                    native_binder_death::proxy::write_string16(&mut data.borrowed(), Some(&class_name))?;
                    write(&mut data.borrowed()).map_err(|code|
                        native_binder_death::proxy::parcel_write_failure(code as i32))?;
                    let end = data.borrowed_ref().get_data_position();
                    unsafe { data.borrowed_ref().set_data_position(position)?; }
                    native_binder_death::proxy::write_int(&mut data.borrowed(), end - start)?;
                    unsafe { data.borrowed_ref().set_data_position(end)?; }
                }
                BundleWriteValue::NestedBundle(bundle) => {
                    data.borrowed().write(&3i32)?; // Parcel.VAL_BUNDLE
                    Self::write_nullable(&mut data.borrowed(), Some(bundle))?;
                }
                BundleWriteValue::BinderParcelable { class_name, binder } => {
                    data.borrowed().write(&4i32)?; // Parcel.VAL_PARCELABLE
                    let length_position = data.borrowed_ref().get_data_position();
                    data.borrowed().write(&-1i32)?;
                    let value_start = data.borrowed_ref().get_data_position();
                    data.borrowed().write(&Some((*class_name).to_owned()))?;
                    data.borrowed().write(*binder)?;
                    let value_end = data.borrowed_ref().get_data_position();
                    unsafe { data.borrowed_ref().set_data_position(length_position)? };
                    data.borrowed().write(&(value_end - value_start))?;
                    unsafe { data.borrowed_ref().set_data_position(value_end)? };
                }
            }
        }
        let length = data.borrowed_ref().get_data_size();
        let has_file_descriptors = native_binder_death::proxy::has_file_descriptors(
            data.borrowed_ref());
        // A local Bundle getter reads this retained Parcel before any wire round trip.
        unsafe { data.borrowed_ref().set_data_position(0)?; }
        Ok(Self(Arc::new(Payload::Parcelled {
            magic: BUNDLE_MAGIC,
            length,
            data: SourceParcel::new(data),
            has_file_descriptors,
            sync_booleans: Mutex::new(Vec::new()),
            defusable: std::sync::atomic::AtomicBool::new(false),
        })))
    }

    /// The original non-null, zero-length Bundle distinct from a null Bundle.
    pub fn empty() -> Self {
        Self(Arc::new(Payload::Empty { sync_booleans: Mutex::new(Vec::new()),
            defusable: std::sync::atomic::AtomicBool::new(false) }))
    }

    /// Original Bundle.setDefusable mutates this same Bundle's process-local flag.
    /// Neither serializing nor cloning a Reference writes the flag into its Parcel.
    pub fn set_defusable(&self, defusable: bool) {
        self.0.defusable().store(defusable, std::sync::atomic::Ordering::Relaxed);
    }

    /// BaseBundle's copy constructor for the existing parcelled/primitive representation.
    /// The shared object owner holds the source Bundle monitor while invoking this operation.
    /// This is a new Bundle, unlike Clone (another reference to the same Bundle). A lazy
    /// Parcel is copied with its Binder/FD object table, not decoded and re-serialized.
    pub fn shallow_copy(&self) -> Result<Self, StatusCode> {
        let writes = self.0.sync_booleans().lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let payload = match self.0.as_ref() {
            Payload::Empty { .. } => Payload::Empty { sync_booleans: Mutex::new(writes),
                defusable: std::sync::atomic::AtomicBool::new(self.0.defusable()
                    .load(std::sync::atomic::Ordering::Relaxed)) },
            Payload::Parcelled { magic, length, data, has_file_descriptors, .. } => {
                let source = data.enter();
                let mut copy = Parcel::new();
                copy.borrowed().append_from(source.borrowed_ref(), 0,
                    source.borrowed_ref().get_data_size())?;
                unsafe { copy.borrowed_ref().set_data_position(0)?; }
                Payload::Parcelled { magic: *magic, length: *length,
                    data: SourceParcel::new(copy), has_file_descriptors: *has_file_descriptors,
                    sync_booleans: Mutex::new(writes),
                    defusable: std::sync::atomic::AtomicBool::new(self.0.defusable()
                        .load(std::sync::atomic::Ordering::Relaxed)) }
            }
        };
        Ok(Self(Arc::new(payload)))
    }

    /// Original BaseBundle(Parcelled source) copy branch: the same retained
    /// bytes/Binder/FD table with an independent Parcel and cursor0, without
    /// requesting any scalar or invoking a CREATOR. Reuse the one copy body.
    pub fn copy_parcelled_for_base_bundle(&self)
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        self.shallow_copy().map_err(|status|
            native_binder_death::failure::status_to_callback_failure(
                native_binder_death::proxy::parcel_write_failure(status as i32)))
    }

    /// Whether the original Parcel carried an empty map.
    pub fn is_empty(&self) -> bool {
        matches!(self.0.as_ref(), Payload::Empty { sync_booleans, .. } if
            sync_booleans.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter().all(|(_, value)| value.is_none()))
    }

    /// `Bundle.hasFileDescriptors`: the received Bundle prefilled this bit from its original
    /// lazy Parcel. The admitted Sync Boolean writes cannot introduce an FD, and Sync extras
    /// validation excludes FD-bearing values, so clones retain the same result on this path.
    pub fn has_file_descriptors(&self) -> bool {
        match self.0.as_ref() {
            Payload::Empty { .. } => false,
            Payload::Parcelled {
                has_file_descriptors,
                ..
            } => *has_file_descriptors,
        }
    }

    /// Decodes only the original scalar `writeArrayMapInternal` values admitted by the current
    /// ActivityOptions consumer. Other value tags fail explicitly; the opaque Bundle remains
    /// available for lossless forwarding without deserialization.
    pub fn scalar_entries(&self) -> Result<Vec<(String, ScalarValue)>, StatusCode> {
        let Payload::Parcelled { magic, data, .. } = self.0.as_ref() else {
            return Ok(Vec::new());
        };
        if *magic != BUNDLE_MAGIC {
            return Err(StatusCode::BAD_VALUE);
        }
        data.with_cursor_restored(|parcel| {
            unsafe {
                parcel.set_data_position(0)?;
            }
            let count: i32 = parcel.read()?;
            if count < 0 {
                return Err(StatusCode::BAD_VALUE);
            }
            let mut entries = Vec::new();
            for _ in 0..count {
                let key = parcel
                    .read::<Option<String>>()?
                    .ok_or(StatusCode::BAD_VALUE)?;
                let tag: i32 = parcel.read()?;
                let value = match tag {
                    -1 => ScalarValue::Null,
                    0 => ScalarValue::String(parcel.read()?),
                    1 => ScalarValue::Integer(parcel.read()?),
                    6 => ScalarValue::Long(parcel.read()?),
                    9 => ScalarValue::Boolean(parcel.read()?),
                    4 => {
                        let length: i32 = parcel.read()?;
                        if length < 0 { return Err(StatusCode::BAD_VALUE); }
                        let start = parcel.get_data_position();
                        let class: Option<String> = parcel.read()?;
                        let parcel_type: i32 = parcel.read()?;
                        let expected_class = match parcel_type {
                            1 => "android.net.Uri$StringUri",
                            2 => "android.net.Uri$OpaqueUri",
                            3 => "android.net.Uri$HierarchicalUri",
                            _ => return Err(StatusCode::BAD_VALUE),
                        };
                        if class.as_deref() != Some(expected_class) {
                            return Err(StatusCode::BAD_VALUE);
                        }
                        let uri = read_string8(parcel)?.ok_or(StatusCode::BAD_VALUE)?;
                        if parcel.get_data_position() !=
                            start.checked_add(length).ok_or(StatusCode::BAD_VALUE)? {
                            return Err(StatusCode::BAD_VALUE);
                        }
                        ScalarValue::Uri { spelling: uri, parcel_type }
                    }
                    _ => return Err(StatusCode::BAD_VALUE),
                };
                entries.push((key, value));
            }
            if parcel.get_data_position() != parcel.get_data_size() {
                return Err(StatusCode::BAD_VALUE);
            }
            Ok(entries)
        })
    }

    /// Reads only `Bundle<String,int>` values used by UsageStats foreground-service and
    /// nested chooser maps. A non-integer value is not silently converted to zero here.
    pub fn usage_stats_integer_entries(&self) -> Result<Vec<(String, i32)>, StatusCode> {
        let Payload::Parcelled { magic, data, .. } = self.0.as_ref() else {
            return Ok(Vec::new());
        };
        if *magic != BUNDLE_MAGIC && *magic != BUNDLE_MAGIC_NATIVE {
            return Err(StatusCode::BAD_VALUE);
        }
        data.with_cursor_restored(|parcel| {
            unsafe { parcel.set_data_position(0)?; }
            let count: i32 = parcel.read()?;
            if count < 0 { return Err(StatusCode::BAD_VALUE); }
            let mut entries = Vec::new();
            for _ in 0..count {
                let key = parcel.read::<Option<String>>()?.ok_or(StatusCode::BAD_VALUE)?;
                let tag: i32 = parcel.read()?;
                if tag != 1 { return Err(StatusCode::BAD_VALUE); }
                entries.push((key, parcel.read()?));
            }
            if parcel.get_data_position() != parcel.get_data_size() {
                return Err(StatusCode::BAD_VALUE);
            }
            Ok(entries)
        })
    }

    /// Reads only `Bundle<String,Bundle<String,int>>` values used by UsageStats chooser counts.
    /// The nested Bundle remains in this shared owner until UsageStats applies its positive-
    /// count filtering, rather than copying generic Bundle wire into the value consumer.
    pub fn usage_stats_nested_bundle_entries(&self)
        -> Result<Vec<(String, Option<Bundle>)>, StatusCode> {
        let Payload::Parcelled { magic, data, .. } = self.0.as_ref() else {
            return Ok(Vec::new());
        };
        if *magic != BUNDLE_MAGIC && *magic != BUNDLE_MAGIC_NATIVE {
            return Err(StatusCode::BAD_VALUE);
        }
        data.with_cursor_restored(|parcel| {
            unsafe { parcel.set_data_position(0)?; }
            let count: i32 = parcel.read()?;
            if count < 0 { return Err(StatusCode::BAD_VALUE); }
            let mut entries = Vec::new();
            for _ in 0..count {
                let key = parcel.read::<Option<String>>()?.ok_or(StatusCode::BAD_VALUE)?;
                let tag: i32 = parcel.read()?;
                if tag != 3 { return Err(StatusCode::BAD_VALUE); }
                entries.push((key, Self::read_nullable(parcel)?));
            }
            if parcel.get_data_position() != parcel.get_data_size() {
                return Err(StatusCode::BAD_VALUE);
            }
            Ok(entries)
        })
    }

    /// Reads `Parcel.readBundle`: -1 is null, zero is non-null empty, otherwise length/magic/data.
    pub fn read_nullable(parcel: &BorrowedParcel<'_>) -> Result<Option<Self>, StatusCode> {
        let length: i32 = parcel.read()?;
        if length == -1 {
            return Ok(None);
        }
        if length == 0 {
            return Ok(Some(Self::empty()));
        }
        if length < 0 || length % 4 != 0 {
            return Err(StatusCode::BAD_VALUE);
        }
        let magic: i32 = parcel.read()?;
        if magic != BUNDLE_MAGIC && magic != BUNDLE_MAGIC_NATIVE {
            return Err(StatusCode::BAD_VALUE);
        }
        let start = parcel.get_data_position();
        let end = start.checked_add(length).ok_or(StatusCode::BAD_VALUE)?;
        if end > parcel.get_data_size() {
            return Err(StatusCode::BAD_VALUE);
        }
        let mut data = Parcel::new();
        data.borrowed().append_from(parcel, start, length)?;
        // BaseBundle.readFromParcelInner rewinds the copied Parcel before it
        // becomes mParcelledData. Object-map getters consume this cursor.
        unsafe { data.set_data_position(0)?; }
        // Java Bundle(Parcel) calls maybePrefillHasFds before returning to the Intent reader.
        // Query the copied Parcel's real Binder object table, not its serialized bytes.
        let has_file_descriptors =
            native_binder_death::proxy::has_file_descriptors(data.borrowed_ref());
        // AOSP BaseBundle lazily copies this span and advances the inbound Parcel.
        unsafe {
            parcel.set_data_position(end)?;
        }
        Ok(Some(Self(Arc::new(Payload::Parcelled {
            magic,
            length,
            data: SourceParcel::new(data),
            has_file_descriptors,
            sync_booleans: Mutex::new(Vec::new()),
            defusable: std::sync::atomic::AtomicBool::new(false),
        }))))
    }

    /// Reads a Java AIDL `in Bundle` typed-object marker followed by the Bundle body.
    pub fn read_typed_nullable(parcel: &BorrowedParcel<'_>) -> Result<Option<Self>, StatusCode> {
        if parcel.read::<i32>()? == 0 {
            return Ok(None);
        }
        Self::read_nullable(parcel)?
            .ok_or(StatusCode::BAD_VALUE)
            .map(Some)
    }

    /// Writes the same nullable envelope and complete lazy payload, including Binder objects.
    pub fn write_nullable(
        parcel: &mut BorrowedParcel<'_>,
        bundle: Option<&Self>,
    ) -> Result<(), StatusCode> {
        let Some(bundle) = bundle else { return parcel.write(&-1i32); };
        let writes = bundle.0.sync_booleans().lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if !writes.is_empty() {
            let materialized = match bundle.0.as_ref() {
                Payload::Empty { .. } => serialize_sync_boolean_writes(None, &writes)?,
                Payload::Parcelled { data, .. } => {
                    data.with_cursor_restored(|original| serialize_sync_boolean_writes(Some(original), &writes))?
                }
            };
            let length = materialized.borrowed_ref().get_data_size();
            // BaseBundle writes an empty materialized ArrayMap as length zero, without magic.
            if length == 4 { return parcel.write(&0i32); }
            parcel.write(&length)?;
            parcel.write(&BUNDLE_MAGIC)?;
            return parcel.append_from(materialized.borrowed_ref(), 0, length);
        }
        match bundle.0.as_ref() {
            Payload::Empty { .. } => parcel.write(&0i32),
            Payload::Parcelled {
                magic,
                length,
                data,
                ..
            } => {
                parcel.write(length)?;
                parcel.write(magic)?;
                let data = data.enter();
                parcel.append_from(data.borrowed_ref(), 0, *length)
            }
        }
    }

    /// Writes Java AIDL's typed-object marker before the original Bundle body.
    pub fn write_typed_nullable(
        parcel: &mut BorrowedParcel<'_>,
        bundle: Option<&Self>,
    ) -> Result<(), StatusCode> {
        let Some(bundle) = bundle else { return parcel.write(&0i32); };
        parcel.write(&1i32)?;
        Self::write_nullable(parcel, Some(bundle))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use binder::Interface;
    use binder::binder_impl::Binder;
    use binder::ParcelFileDescriptor;

    #[test]
    fn projected_provider_metadata_get_int_preserves_boxed_types() {
        let key = Some("android.support.FILE_PROVIDER_PATHS");
        assert_eq!(projected_metadata_get_int(key, ProjectedMetadataValue::Absent).unwrap(), 0);
        assert_eq!(projected_metadata_get_int(key, ProjectedMetadataValue::Null).unwrap(), 0);
        assert_eq!(projected_metadata_get_int(key, ProjectedMetadataValue::Integer(42)).unwrap(), 42);
        assert_eq!(projected_metadata_get_int(key,
            ProjectedMetadataValue::Resource(0x8000_0001)).unwrap(), 0x8000_0001u32 as i32);
        for wrong in [ProjectedMetadataValue::String("42"),
            ProjectedMetadataValue::Boolean(true),
            ProjectedMetadataValue::FloatBits(42.0f32.to_bits())] {
            assert_eq!(projected_metadata_get_int(key, wrong).unwrap(), 0);
        }
    }

    #[test]
    fn home_entries_follow_base_bundle_array_map_and_parcelable_wire() {
        // BaseBundle.writeToParcelInner -> Parcel.writeArrayMapInternal -> writeValue. The
        // reversed insertion order deliberately checks ArrayMap's Java-hash key ordering.
        let token = Binder::new(()).as_binder();
        let bundle = Bundle::from_typed_entries(&[
            BundleWriteEntry {
                key: "window",
                value: BundleWriteValue::BinderParcelable {
                    class_name: "android.window.WindowContainerToken",
                    binder: &token,
                },
            },
            BundleWriteEntry { key: "activity", value: BundleWriteValue::Integer(2) },
        ]).unwrap();
        let mut wire = Parcel::new();
        Bundle::write_nullable(&mut wire.borrowed(), Some(&bundle)).unwrap();
        unsafe { wire.borrowed_ref().set_data_position(0).unwrap() };
        let length: i32 = wire.borrowed_ref().read().unwrap();
        assert_eq!(wire.borrowed_ref().read::<i32>().unwrap(), BUNDLE_MAGIC);
        let data_start = wire.borrowed_ref().get_data_position();
        assert_eq!(wire.borrowed_ref().read::<i32>().unwrap(), 2);
        assert_eq!(wire.borrowed_ref().read::<Option<String>>().unwrap().as_deref(),
            Some("activity"));
        assert_eq!(wire.borrowed_ref().read::<i32>().unwrap(), 1); // VAL_INTEGER
        assert_eq!(wire.borrowed_ref().read::<i32>().unwrap(), 2);
        assert_eq!(wire.borrowed_ref().read::<Option<String>>().unwrap().as_deref(),
            Some("window"));
        assert_eq!(wire.borrowed_ref().read::<i32>().unwrap(), 4); // VAL_PARCELABLE
        let value_length: i32 = wire.borrowed_ref().read().unwrap();
        let value_start = wire.borrowed_ref().get_data_position();
        assert_eq!(wire.borrowed_ref().read::<Option<String>>().unwrap().as_deref(),
            Some("android.window.WindowContainerToken"));
        let retained: SpIBinder = wire.borrowed_ref().read().unwrap();
        assert_eq!(unsafe { retained.as_raw() }, unsafe { token.as_raw() });
        assert_eq!(wire.borrowed_ref().get_data_position() - value_start, value_length);
        assert_eq!(wire.borrowed_ref().get_data_position() - data_start, length);
        unsafe { wire.borrowed_ref().set_data_position(0).unwrap() };
        let received = Bundle::read_nullable(wire.borrowed_ref()).unwrap().unwrap();
        assert!(!received.is_empty());
        assert!(!received.has_file_descriptors());
        assert_eq!(wire.borrowed_ref().get_data_position(), wire.borrowed_ref().get_data_size());
    }

    #[test]
    fn preserves_null_empty_and_original_nonempty_payload() {
        // BaseBundle.getArrayList(key, String.class) and Parcel.writeValue/readLazyValue:
        // the actual ExplicitHealthCheck result must not collapse null, empty, or null items.
        let strings = [Some("android".to_owned()), None, Some(String::new())];
        for expected in [None, Some(&[][..]), Some(&strings[..])] {
            let bundle = Bundle::from_typed_entries(&[
                BundleWriteEntry { key: "unrelated", value: BundleWriteValue::Integer(7) },
                BundleWriteEntry { key: "requested", value: BundleWriteValue::StringList(expected) },
            ]).unwrap();
            assert_eq!(bundle.string_array_list("requested").unwrap(),
                StringArrayListRead::Value(expected.map(<[Option<String>]>::to_vec)));
            assert_eq!(bundle.string_array_list("missing").unwrap(),
                StringArrayListRead::Value(None));
            assert_eq!(bundle.string_array_list("unrelated").unwrap(),
                StringArrayListRead::TypeWarning);
        }
        let mut parcel = Parcel::new();
        Bundle::write_nullable(&mut parcel.borrowed(), None).unwrap();
        Bundle::write_nullable(&mut parcel.borrowed(), Some(&Bundle::empty())).unwrap();
        parcel.borrowed().write(&4i32).unwrap();
        parcel.borrowed().write(&BUNDLE_MAGIC).unwrap();
        parcel.borrowed().write(&0i32).unwrap();
        unsafe {
            parcel.borrowed_ref().set_data_position(0).unwrap();
        }
        assert!(Bundle::read_nullable(parcel.borrowed_ref())
            .unwrap()
            .is_none());
        assert!(Bundle::read_nullable(parcel.borrowed_ref())
            .unwrap()
            .unwrap()
            .is_empty());
        let nonempty = Bundle::read_nullable(parcel.borrowed_ref())
            .unwrap()
            .unwrap();
        assert!(!nonempty.is_empty());
        assert!(!nonempty.has_file_descriptors());
        let mut forwarded = Parcel::new();
        Bundle::write_nullable(&mut forwarded.borrowed(), Some(&nonempty)).unwrap();
        unsafe {
            forwarded.borrowed_ref().set_data_position(0).unwrap();
        }
        assert_eq!(forwarded.borrowed_ref().read::<i32>().unwrap(), 4);
        assert_eq!(
            forwarded.borrowed_ref().read::<i32>().unwrap(),
            BUNDLE_MAGIC
        );
        assert_eq!(forwarded.borrowed_ref().read::<i32>().unwrap(), 0);
    }

    #[test]
    fn retained_parcel_reports_its_real_file_descriptor() {
        let descriptor = ParcelFileDescriptor::new(std::fs::File::open("/dev/null").unwrap());
        let mut data = Parcel::new();
        data.borrowed().write(&descriptor).unwrap();
        let length = data.borrowed_ref().get_data_size();
        let mut wire = Parcel::new();
        wire.borrowed().write(&length).unwrap();
        wire.borrowed().write(&BUNDLE_MAGIC).unwrap();
        wire.borrowed()
            .append_from(data.borrowed_ref(), 0, length)
            .unwrap();
        unsafe {
            wire.borrowed_ref().set_data_position(0).unwrap();
        }
        let bundle = Bundle::read_nullable(wire.borrowed_ref()).unwrap().unwrap();
        assert!(bundle.has_file_descriptors());
        let retained = bundle.clone();
        drop(bundle);
        assert!(retained.has_file_descriptors());
    }

    #[test]
    fn reads_basic_activity_options_scalar_without_losing_payload() {
        let mut entries = Parcel::new();
        entries.borrowed().write(&1i32).unwrap();
        entries
            .borrowed()
            .write(&Some("android.activity.splashScreenStyle".to_owned()))
            .unwrap();
        entries.borrowed().write(&1i32).unwrap(); // Parcel.VAL_INTEGER
        entries.borrowed().write(&-1i32).unwrap();
        let length = entries.borrowed_ref().get_data_size();
        let mut wire = Parcel::new();
        wire.borrowed().write(&length).unwrap();
        wire.borrowed().write(&BUNDLE_MAGIC).unwrap();
        wire.borrowed()
            .append_from(entries.borrowed_ref(), 0, length)
            .unwrap();
        unsafe {
            wire.borrowed_ref().set_data_position(0).unwrap();
        }
        let bundle = Bundle::read_nullable(wire.borrowed_ref()).unwrap().unwrap();
        assert_eq!(
            bundle.scalar_entries().unwrap(),
            vec![(
                "android.activity.splashScreenStyle".to_owned(),
                ScalarValue::Integer(-1),
            )]
        );
        // Inspecting scalar_entries must leave the retained SourceParcel cursor intact for unparcel.
        let mut unparcelled_count = None;
        let mut unparcelled = Vec::new();
        bundle.unparcel_scalar_map(
            |count| { unparcelled_count = Some(count); Ok(()) },
            |key, value| {
                let key = key.map(|units| String::from_utf16_lossy(&units));
                let val = match value { OriginalScalarValue::Integer(v) => Some(v), _ => None };
                unparcelled.push((key, val));
                Ok(())
            },
        ).unwrap();
        assert_eq!(unparcelled_count, Some(1));
        assert_eq!(unparcelled, vec![(Some("android.activity.splashScreenStyle".to_owned()), Some(-1))]);
    }
}
