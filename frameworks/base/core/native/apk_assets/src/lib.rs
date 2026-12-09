// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/ApkAssets.java
// Copyright (C) 2017 The Android Open Source Project

//! Original ApkAssets allocations and their private StringBlock instances.
//! ResourcesManager keeps Weak<ApkAssets>; each AssetManager retains its
//! original mApkAssets array. No pool-address or type registry is introduced.

#[cfg(not(native_framework_libcore))]
extern crate self as native_apk_assets;
#[cfg(not(native_framework_libcore))]
extern crate native_color_space;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_paint;
#[cfg(not(native_framework_libcore))]
extern crate native_rect;
#[cfg(not(native_framework_libcore))]
extern crate native_spannable;
#[cfg(not(native_framework_libcore))]
extern crate native_sparse_array;
#[cfg(not(native_framework_libcore))]
extern crate native_text_paint;
#[cfg(not(native_framework_libcore))]
extern crate native_text_style;

use native_handler_runtime::CallbackFailure;
use crate::native_spannable::TextLease;
use parking_lot::ReentrantMutex;
use std::{any::Any, cell::RefCell, ffi::c_void, sync::Arc};
mod native_pool;
mod string_block;
mod styles;
mod height;
pub use string_block::StringBlock;

/// Retains the SAME XmlBlock.mStrings object issued to its mature C++ shell.
/// This root does not retain the shell/tree/pool and creates no back edge.
/// # Safety
/// The nonnull handle is borrowed from a live original XmlBlock shell.
pub unsafe fn xml_string_block(handle: *const c_void) -> Arc<StringBlock> {
    let pointer = handle.cast::<StringBlock>();
    unsafe { Arc::increment_strong_count(pointer); Arc::from_raw(pointer) }
}

/// Original XmlBlock constructor's final mStrings allocation, after its native
/// tree has been created successfully. C++ stores only this owned member.
/// # Safety
/// Pool is this logical XmlBlock's ResXMLTree.getStrings(), borrowed, not owned.
// ABI-INTEROP: android_content_XmlBlock_nativeGetStringBlock
#[no_mangle]
pub unsafe extern "C" fn native_xml_block_string_block_create(pool: *mut c_void) -> *mut c_void {
    Arc::into_raw(Arc::new(unsafe { StringBlock::from_pool(pool, false) })).cast_mut().cast()
}

/// Retires exactly the original XmlBlock shell's mStrings member. Existing
/// Parser objects may still retain its cache, but never the borrowed native pool.
/// # Safety
/// Handle is one owned reference from native_xml_block_string_block_create.
// ABI-INTEROP: android_content_XmlBlock_nativeGetStringBlock
#[no_mangle]
pub unsafe extern "C" fn native_xml_block_string_block_destroy(handle: *mut c_void) {
    unsafe { drop(Arc::from_raw(handle.cast::<StringBlock>())) };
}

/// Synchronous reads at StringBlock's original static Application/Resources
/// call sites. This nonpersistent borrow only breaks the original package's
/// Rust crate cycle; StringBlock alone chooses when and how styles are applied.
pub trait StringBlockResources {
    /// Current Application.getResources().getConfiguration().fontWeightAdjustment.
    fn font_weight_adjustment(&self) -> Result<i32, CallbackFailure>;
    /// Resources.getSystem's same actual Resources object. Acquisition occurs
    /// before StringBlock allocates the substring or calls getIdentifier.
    fn system_resources(&self) -> Result<Arc<dyn StringBlockSystemResources>, CallbackFailure>;
}

/// Only the two original Resources reads made by StringBlock.getColor. The
/// actual Resources object implements this borrowed language projection;
/// StringBlock still decides all cache, style and conditional call ordering.
pub trait StringBlockSystemResources: Send + Sync {
    /// Original Resources.getIdentifier(name,"color","android").
    fn identifier(&self, name: &[u16]) -> Result<u32, CallbackFailure>;
    /// Original Resources.getColorStateList(id,null), for a nonzero ID only.
    fn color_state_list(&self, id: u32)
        -> Result<native_color_state_list_client::ColorStateList, CallbackFailure>;
}

extern "C" {
    fn native_resources_manager_apk_pointer(handle: *const c_void) -> *const c_void;
    fn native_apk_assets_is_up_to_date(peer: *const c_void) -> bool;
    fn native_resources_manager_apk_release(handle: *mut c_void);
    fn native_apk_assets_string_pool(peer: *const c_void) -> *mut c_void;
}

enum NativeApk {
    Loaded(Arc<LoadedApk>),
    // The system graph holds these original PROPERTY_SYSTEM ApkAssets. The
    // erased loan is only its native graph Arc, NEVER its mApkAssets field.
    System { peer: *const c_void, _graph: Arc<dyn Any + Send + Sync> },
}
unsafe impl Send for NativeApk {}
unsafe impl Sync for NativeApk {}
impl NativeApk {
    fn peer(&self) -> *const c_void {
        match self {
            Self::Loaded(handle) => unsafe { native_resources_manager_apk_pointer(handle.as_ptr()) },
            Self::System { peer, .. } => *peer,
        }
    }
}

/// Retains the original C++ load result while the resource graph takes its own reference.
pub struct LoadedApk(std::ptr::NonNull<c_void>);
// The pointer owns an immutable shared_ptr handle. The native reference can be
// borrowed concurrently and releases on whichever thread holds the last lease.
unsafe impl Send for LoadedApk {}
unsafe impl Sync for LoadedApk {}

impl LoadedApk {
    /// Borrows the opaque native handle through this lease.
    pub fn as_ptr(&self) -> *const c_void {
        self.0.as_ptr()
    }
}

impl Drop for LoadedApk {
    fn drop(&mut self) {
        unsafe { native_resources_manager_apk_release(self.0.as_ptr()); }
    }
}
struct Fields { native: Option<NativeApk> }

/// One original android.content.res.ApkAssets, including its final mStringBlock.
/// Its monitor is distinct from StringBlock's and ResourcesManager.mLock.
pub struct ApkAssets {
    fields: ReentrantMutex<RefCell<Fields>>,
    string_block: StringBlock,
}
impl ApkAssets {
    /// Same original ApkAssets receiver passed as an opaque owner handle.
    /// This is not a C++ shared_ptr handle or a foreign Rust allocation view.
    pub fn owner_handle(self: &Arc<Self>) -> *const c_void { Arc::as_ptr(self).cast() }
    /// Retains this owner's same original ApkAssets allocation from an
    /// existing synchronous AssetManager.Builder object-array loan.
    ///
    /// # Safety
    /// Handle is owner_handle() of a live Arc, protected for this whole call.
    pub unsafe fn from_borrowed_owner_handle(handle: *const c_void) -> Arc<Self> {
        let pointer = handle.cast::<Self>();
        unsafe { Arc::increment_strong_count(pointer); Arc::from_raw(pointer) }
    }
    /// Takes the live loaded-APK lease used by the synchronous native builder.
    pub fn loaded_apk(&self) -> Option<Arc<LoadedApk>> {
        let monitor = self.fields.lock();
        let result = match monitor.borrow().native.as_ref() {
            Some(NativeApk::Loaded(handle)) => Some(handle.clone()),
            _ => None,
        };
        result
    }
    /// Adopts an existing NativeLoad result exactly once, constructing this
    /// same ApkAssets object's private StringBlock after the load.
    ///
    /// # Safety
    /// Handle is one nonnull owned native_resources_manager_apk_open result.
    pub unsafe fn from_loaded(handle: *mut c_void) -> Arc<Self> {
        let handle = std::ptr::NonNull::new(handle).expect("original loaded ApkAssets handle");
        Self::from_native(NativeApk::Loaded(Arc::new(LoadedApk(handle))))
    }
    unsafe fn from_native(native: NativeApk) -> Arc<Self> {
        let pool = native_apk_assets_string_pool(native.peer());
        Arc::new(Self { fields: ReentrantMutex::new(RefCell::new(Fields {
            native: Some(native) })), string_block: StringBlock::from_pool(pool, true) })
    }
    /// Publishes the original SystemAssets-produced ApkAssets object over the
    /// same already-loaded mature native allocation. No load or new cache.
    ///
    /// # Safety
    /// Peer belongs to graph; graph is its native-only Arc with no logical
    /// mApkAssets root, so this original per-object retention cannot form a ring.
    pub unsafe fn from_system(peer: *const c_void,
        graph: Arc<dyn Any + Send + Sync>) -> Arc<Self> {
        Self::from_native(NativeApk::System { peer, _graph: graph })
    }
    /// Original getStringFromPool holds this object's monitor before entering
    /// its same private StringBlock's synchronized getSequence.
    /// # Safety
    /// Same original native ApkAssets remains open through uncached native
    /// reads, including resource callbacks, as required by the original JNI.
    pub unsafe fn string_from_pool(&self, index: i32, resources: &dyn StringBlockResources)
        -> Result<Option<TextLease>, CallbackFailure> {
        let _monitor = self.fields.lock();
        unsafe { self.string_block.get_sequence(index, resources) }
    }
    /// Original isUpToDate on a loaded APK, under this object's monitor.
    /// # Safety
    /// Receiver's original native allocation is live. The original JNI path
    /// also provides no defined post-close native pointer behavior.
    pub unsafe fn is_up_to_date(&self) -> bool {
        let monitor = self.fields.lock();
        let peer = monitor.borrow().native.as_ref().map_or(std::ptr::null(), NativeApk::peer);
        unsafe { native_apk_assets_is_up_to_date(peer) }
    }
    /// Closes StringBlock, then retires the native reference from this ApkAssets.
    pub fn close(&self) {
        let monitor = self.fields.lock();
        if monitor.borrow().native.is_none() { return; }
        self.string_block.close();
        let retired = monitor.borrow_mut().native.take();
        drop(retired);
    }
}
impl Drop for ApkAssets { fn drop(&mut self) { self.close(); } }

/// The actual immutable original AssetManager.mApkAssets array. This is a
/// narrow language representation, not a lookup table or another asset owner.
pub struct ApkAssetsArray { assets: Box<[Arc<ApkAssets>]> }
impl ApkAssetsArray {
    /// The original builder's accepted order, retaining the same Apk objects.
    pub fn new(assets: Vec<Arc<ApkAssets>>) -> Arc<Self> {
        Arc::new(Self { assets: assets.into_boxed_slice() })
    }
    /// Actual array elements, not reconstructed from a resource path or pool.
    pub fn assets(&self) -> &[Arc<ApkAssets>] { &self.assets }
    /// Retains the same owner-issued array in the low-level AssetManager field.
    /// No heavy text owner crate is folded into that stateless client crate.
    pub fn reference(self: &Arc<Self>) -> Arc<dyn Any + Send + Sync> { self.clone() }
    /// Reads only this owner's own concrete issued array representation.
    /// A missing/wrong field is a Native contract error, never a fake empty APK.
    pub fn from_reference(reference: Arc<dyn Any + Send + Sync>)
        -> Result<Arc<Self>, CallbackFailure> {
        Arc::downcast(reference).map_err(|_| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "AssetManager.mApkAssets is not its ApkAssets owner's issued array")))
    }
}
