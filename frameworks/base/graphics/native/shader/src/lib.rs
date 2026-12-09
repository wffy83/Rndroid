// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Shader.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Shader lazy peer, local Matrix and exact derived-class callbacks.
//! Rendering and shader algorithms remain in the same shared HWUI/Skia owner.

#[cfg(not(native_framework_libcore))]
extern crate self as native_graphics_shader;
#[cfg(not(native_framework_libcore))]
extern crate native_color_space;

use native_handler_runtime::CallbackFailure;
use crate::native_graphics_matrix_client::Matrix;
use std::{ffi::c_void, sync::{Arc, Mutex}};

mod bitmap;
mod compose;
mod gradient;
mod runtime;
pub mod sdk;
pub use bitmap::BitmapShader;
#[cfg(not(native_framework_libcore))]
pub use compose::ComposeShader;
pub use gradient::GradientGeometry;
#[cfg(not(native_framework_libcore))]
pub use runtime::RuntimeShader;
/// Original RuntimeShader parameter projection, with its actual owned builder.
pub trait RuntimeShaderBuilder {
    /// Borrows the original builder under its owner lock through native capture.
    /// # Safety
    /// Capture must neither keep the builder pointer nor reenter this owner.
    #[cfg(not(native_framework_libcore))]
    unsafe fn with_native_shader_builder(&self, capture: &mut dyn FnMut(*mut c_void));

    /// The supplied inputs belong to the same locked builder snapshot.
    /// # Safety
    /// Capture must neither keep the builder pointer nor reenter this owner.
    #[cfg(native_framework_libcore)]
    unsafe fn with_native_shader_builder(&self,
        capture: &mut dyn FnMut(*mut c_void, &[Arc<crate::native_bitmap::Bitmap>]));
}

/// Original BitmapShader.mBitmap borrow, implemented by the allocating Bitmap
/// owner, not a copied field record or an independently allocated Bitmap.
/// # Safety
/// All methods must project that SAME Bitmap's actual fields/native allocation.
/// The native-peer callback is synchronous: the implementation must keep the
/// allocating peer and its data alive and serialized through callback return,
/// and must not pass a different owner's handle or permit it to escape the borrow.
#[cfg(not(native_framework_libcore))]
pub unsafe trait ShaderBitmap: Send + Sync {
    /// Original Bitmap.checkRecycled field.
    fn is_recycled(&self) -> bool;
    /// Original nullable Bitmap.getConfig.
    fn config(&self) -> Result<Option<i32>, CallbackFailure>;
    /// Synchronously borrows the same HWUI Bitmap peer.
    /// # Safety
    /// Caller keeps the original Bitmap through callback return and never
    /// saves the peer, reenters the object, or releases its allocation.
    unsafe fn with_native_peer(&self, callback: &mut dyn FnMut(*mut c_void)) -> Result<(), CallbackFailure>;
}

/// Same original allocating Bitmap retained by BitmapShader.
#[cfg(native_framework_libcore)]
pub(crate) type ShaderBitmapSource = Arc<crate::native_bitmap::Bitmap>;
/// Original Bitmap borrow used by the standalone shader owner.
#[cfg(not(native_framework_libcore))]
pub type ShaderBitmapSource = Arc<dyn ShaderBitmap>;

#[cfg(native_framework_libcore)]
type ShaderBitmaps = Vec<ShaderBitmapSource>;
#[cfg(not(native_framework_libcore))]
type ShaderBitmaps = ();

/// Only Shader's original protected virtual methods and the BaseCanvas
/// instanceof-dependent check. Implementations belong to their actual derived
/// class; this does not create an arbitrary native object protocol.
trait ShaderFactory: Send + Sync {
    /// Original protected Shader.colorSpace borrows the SAME immutable field;
    /// base/bitmap/compose have null. The allocating factory retains its owner.
    fn color_space(&self)->Option<&crate::native_color_space::HeaderColor>{None}
    /// Original shouldDiscardNativeInstance(filterFromPaint).
    fn should_discard(&self, _filter: bool) -> Result<bool, CallbackFailure> { Ok(false) }
    /// Original createNativeInstance with the same copied local Matrix.
    /// # Safety
    /// Matrix and actual allocating Shader survive the synchronous native call.
    unsafe fn create(&self, _matrix: usize, _filter: bool, _bitmaps: &mut ShaderBitmaps)
        -> Result<*mut c_void, CallbackFailure> { Ok(std::ptr::null_mut()) }
    /// Original BaseCanvas BitmapShader/RuntimeShader/ComposeShader traversal.
    fn check_software(&self, _on_hw_feature: &mut dyn FnMut() -> Result<bool, CallbackFailure>)
        -> Result<(), CallbackFailure> { Ok(()) }
}

struct BaseFactory;
impl ShaderFactory for BaseFactory {}
struct Peer {
    native: *mut c_void,
    #[cfg(native_framework_libcore)]
    bitmaps: ShaderBitmaps,
}
// The native shader has atomic refcounting and is immutable after creation.
// Mutations to the Android Shader or its builder publish a new native peer.
unsafe impl Send for Peer {}
unsafe impl Sync for Peer {}
impl Drop for Peer {
    fn drop(&mut self) { unsafe { native_hwui_shader_release(self.native); } }
}

/// Shares the original cached native reference through synchronous HWUI capture.
#[derive(Default)]
pub struct NativeShader(Option<Arc<Peer>>);

impl NativeShader {
    /// The synchronous caller keeps this lease until HWUI has taken its own reference.
    pub fn as_ptr(&self) -> *mut c_void {
        self.0.as_ref().map_or(std::ptr::null_mut(), |peer| peer.native)
    }

    /// Mutable originals sampled by this particular cached native shader.
    #[cfg(native_framework_libcore)]
    pub(crate) fn bitmaps(&self) -> &[ShaderBitmapSource] {
        self.0.as_ref().map_or(&[], |peer| peer.bitmaps.as_slice())
    }

}

struct Fields { peer: Option<Arc<Peer>>, matrix: Option<Matrix> }
/// Original allocating Shader object, lazily owning one SkShader reference.
/// The same object and local Matrix are shared by Paint and ComposeShader.
pub struct Shader { fields: Mutex<Fields>, factory: Arc<dyn ShaderFactory> }
impl Shader {
    /// Original protected SAME ColorSpace object, retained by this Shader's
    /// factory throughout the borrow; no profile/native allocation is cloned.
    pub fn color_space(&self)->Option<&crate::native_color_space::HeaderColor>{self.factory.color_space()}
    /// Original deprecated Shader(): null ColorSpace and legitimate zero peer.
    pub fn new() -> Arc<Self> { Self::from_factory(Arc::new(BaseFactory)) }
    /// Same original derived allocation/protected callbacks. The factory must
    /// not strongly own this enclosing Shader (resident subclass back edge).
    fn from_factory(factory: Arc<dyn ShaderFactory>) -> Arc<Self> {
        Arc::new(Self { fields: Mutex::new(Fields { peer: None, matrix: None }), factory })
    }
    /// Original synchronized getter: discard check, immediate old unref, then
    /// lazy create and conditional registration of the actual nonzero peer.
    pub fn native_instance(&self, filter: bool) -> Result<NativeShader, CallbackFailure> {
        self.native_instance_with_request(filter, || {})
    }
    fn native_instance_with_request(&self, filter: bool, request: impl FnOnce())
        -> Result<NativeShader, CallbackFailure> {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        request();
        if self.factory.should_discard(filter)? { fields.peer.take(); }
        if fields.peer.is_none() {
            let matrix = fields.matrix.as_mut().map_or(0, Matrix::native_handle_for_render_node);
            let mut bitmaps = ShaderBitmaps::default();
            let native = unsafe { self.factory.create(matrix, filter, &mut bitmaps)? };
            if !native.is_null() {
                fields.peer = Some(Arc::new(Peer {
                    native,
                    #[cfg(native_framework_libcore)]
                    bitmaps,
                }));
            }
        }
        Ok(NativeShader(fields.peer.clone()))
    }
    /// Original discardNativeInstance; zero remains a valid lazy/base state.
    pub fn discard_native_instance(&self) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).peer.take();
    }

    fn update_native_instance(&self, update: impl FnOnce() -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        update()?;
        fields.peer.take();
        Ok(())
    }
    /// Original getLocalMatrix only dereferences output when a nonidentity
    /// local Matrix exists, then writes that same caller-provided Matrix.
    pub fn get_local_matrix(&self, output: Option<&mut Matrix>) -> Result<bool, CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(matrix) = &fields.matrix else { return Ok(false); };
        let output = output.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.set(matrix);
        Ok(true)
    }
    /// Original identity/null reset, copy on first nonidentity, otherwise
    /// equals→set→discard. Caller serializes mutations as in original Shader.
    pub fn set_local_matrix(&self, input: Option<&Matrix>) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if input.map_or(true, Matrix::is_identity) {
            if fields.matrix.take().is_some() { fields.peer.take(); }
        } else {
            let input = input.expect("original nonidentity input");
            if fields.matrix.is_none() {
                fields.matrix = Some(Matrix::copy_of(Some(input)));
                fields.peer.take();
            } else if !fields.matrix.as_ref().expect("same original Matrix").equals(input) {
                fields.matrix.as_mut().expect("same original Matrix").set(input);
                fields.peer.take();
            }
        }
    }
    /// Original BaseCanvas recursive software check, before native Paint access.
    pub fn check_software(&self, on_hw_feature: &mut dyn FnMut() -> Result<bool, CallbackFailure>)
        -> Result<(), CallbackFailure> { self.factory.check_software(on_hw_feature) }
}
extern "C" {
    // ABI-INTEROP: Shader_safeUnref
    fn native_hwui_shader_release(shader: *mut c_void);
}

