// Copyright (C) 2010 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original SurfaceTexture, BufferQueue/GLConsumer and Handler callback ownership.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::SourceLease;
use native_handler_runtime::{
    CallbackFailure, Handler, HandlerError, Looper, MessageOptions, MessageQueue,
    TypedEventDispatcher, TypedHandler,
};
use std::{
    ffi::c_void,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex, Weak,
    },
};
extern "C" {
    // ABI-INTEROP: SurfaceTexture_init
    fn native_surface_texture_create(
        detached: bool,
        name: i32,
        single: bool,
        weak: *mut c_void,
        post: unsafe extern "C" fn(*mut c_void),
        release: unsafe extern "C" fn(*mut c_void),
    ) -> *mut c_void;
    // ABI-INTEROP: SurfaceTexture_finalize
    fn native_surface_texture_finalize(holder: *mut c_void);
    // ABI-INTEROP: SurfaceTexture_setDefaultBufferSize
    fn native_surface_texture_set_default_size(holder: *const c_void, width: i32, height: i32);
    // ABI-INTEROP: SurfaceTexture_updateTexImage
    fn native_surface_texture_update(holder: *const c_void) -> i32;
    // ABI-INTEROP: SurfaceTexture_releaseTexImage
    fn native_surface_texture_release_image(holder: *const c_void) -> i32;
    // ABI-INTEROP: SurfaceTexture_detachFromGLContext
    fn native_surface_texture_detach(holder: *const c_void) -> i32;
    // ABI-INTEROP: SurfaceTexture_attachToGLContext
    fn native_surface_texture_attach(holder: *const c_void, name: i32) -> i32;
    // ABI-INTEROP: SurfaceTexture_getTransformMatrix
    fn native_surface_texture_matrix(holder: *const c_void, matrix: *mut f32);
    // ABI-INTEROP: SurfaceTexture_getTimestamp
    fn native_surface_texture_timestamp(holder: *const c_void) -> i64;
    // ABI-INTEROP: SurfaceTexture_getDataSpace
    fn native_surface_texture_data_space(holder: *const c_void) -> i32;
    // ABI-INTEROP: SurfaceTexture_release
    fn native_surface_texture_abandon(holder: *const c_void);
    // ABI-INTEROP: SurfaceTexture_isReleased
    fn native_surface_texture_is_abandoned(holder: *const c_void) -> bool;
    // ABI-INTEROP: SurfaceTexture_getProducer
    fn native_surface_texture_borrow_producer(holder: *const c_void) -> *mut c_void;
    // ABI-INTEROP: ASurfaceTexture_fromSurfaceTexture
    fn native_surface_texture_acquire_ndk(holder: *const c_void) -> *mut c_void;
}
/// Actual listener callback; its implementation owns any foreign callback/code lease.
/// # Safety
/// The actual listener allocation remains callable through its final Arc release;
/// foreign implementations keep their code lease last, including failure disposal.
pub unsafe trait OnFrameAvailableListener: Send + Sync {
    /// Original listener.onFrameAvailable(SAME SurfaceTexture) on selected async Handler.
    fn on_frame_available(&self, surface: &Arc<SurfaceTexture>) -> Result<(), CallbackFailure>;
}
struct Native(AtomicUsize);
impl Native {
    fn raw(&self) -> *mut c_void {
        self.0.load(Ordering::Relaxed) as *mut c_void
    }
}
impl Drop for Native {
    fn drop(&mut self) {
        let raw = self.0.swap(0, Ordering::Relaxed) as *mut c_void;
        if !raw.is_null() {
            unsafe {
                native_surface_texture_finalize(raw);
            }
        }
    }
}
/// Same original SurfaceTexture object. Explicit release only abandons its native
/// consumer; finalization independently removes native listener and all three roots.
pub struct SurfaceTexture {
    native: Native,
    creator: Option<MessageQueue>,
    single: bool,
    handler: Mutex<Option<Registration>>,
}
#[derive(Clone)]
struct Registration {
    handler: TypedHandler<Arc<FrameEvent>>,
    listener: Arc<dyn OnFrameAvailableListener>,
    dispatcher: Arc<Dispatch>,
}
struct FrameEvent {
    // Keep SAME receiver and OLD listener even after setListener/release, until
    // original Looper message retirement. No inward Handler -> SurfaceTexture edge.
    surface: Arc<SurfaceTexture>,
    listener: Arc<dyn OnFrameAvailableListener>,
}
struct Dispatch;
impl TypedEventDispatcher<Arc<FrameEvent>> for Dispatch {
    fn dispatch(&self, _event: Arc<FrameEvent>) {
        unreachable!("SurfaceTexture Runtime uses fallible dispatch");
    }
    fn try_dispatch(&self, event: Arc<FrameEvent>) -> Result<(), CallbackFailure> {
        // Event holds this exact old callback until recycle; a failure also retains
        // it through owned CallbackFailure release, not just until dispatch returns.
        event.listener.on_frame_available(&event.surface)
    }
}
impl SurfaceTexture {
    /// Original texture-name constructor with optional single-buffer mode.
    pub fn new(texture_name: i32, single_buffered: bool) -> Result<Arc<Self>, CallbackFailure> {
        Self::construct(false, texture_name, single_buffered)
    }
    /// Original boolean constructor starts detached; it does not fabricate a GL texture.
    pub fn detached(single_buffered: bool) -> Result<Arc<Self>, CallbackFailure> {
        Self::construct(true, 0, single_buffered)
    }
    fn construct(detached: bool, name: i32, single: bool) -> Result<Arc<Self>, CallbackFailure> {
        let creator = Looper::current_queue();
        let value = Arc::new(Self {
            native: Native(AtomicUsize::new(0)),
            creator,
            single,
            handler: Mutex::new(None),
        });
        let weak = Box::into_raw(Box::new(Arc::downgrade(&value))).cast();
        // CPP takes this native weak-callback obligation on both success and failure.
        let raw = unsafe {
            native_surface_texture_create(detached, name, single, weak, post_native, release_weak)
        };
        if raw.is_null() {
            return Err(crate::native_surface_exception::out_of_resources(Some(
                &"Unable to create native SurfaceTexture"
                    .to_utf16_vec(),
            )));
        }
        value.native.0.store(raw as usize, Ordering::Relaxed);
        Ok(value)
    }
    /// Original null clears only the current Handler; it does not cancel queued
    /// messages from the old Handler/listener. Every nonnull assignment creates
    /// an async Handler on explicit -> creator -> main Looper, with no new thread.
    pub fn set_on_frame_available_listener(
        &self,
        listener: Option<Arc<dyn OnFrameAvailableListener>>,
        handler: Option<&Handler>,
    ) -> Result<(), CallbackFailure> {
        let replacement = if let Some(listener) = listener {
            let queue = handler
                .map(Handler::queue)
                .or_else(|| self.creator.clone())
                .or_else(Looper::main_queue)
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let dispatcher = Arc::new(Dispatch);
            Some(Registration {
                handler: queue.create_handler(true, false).typed(dispatcher.clone()),
                listener,
                dispatcher,
            })
        } else {
            None
        };
        let old = std::mem::replace(
            &mut *self
                .handler
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            replacement,
        );
        drop(old);
        Ok(())
    }
    /// Original producer/consumer default-buffer size; native status is ignored by Java.
    pub fn set_default_buffer_size(&self, width: i32, height: i32) {
        unsafe {
            native_surface_texture_set_default_size(self.native.raw(), width, height);
        }
    }
    /// Original GL-context update with exact INVALID_OPERATION and negative error classes.
    pub fn update_tex_image(&self) -> Result<(), CallbackFailure> {
        image_result(
            unsafe { native_surface_texture_update(self.native.raw()) },
            false,
        )
    }
    /// Original single-buffer image release, preserving original error message typo.
    pub fn release_tex_image(&self) -> Result<(), CallbackFailure> {
        image_result(
            unsafe { native_surface_texture_release_image(self.native.raw()) },
            true,
        )
    }
    /// Original detach error for ANY nonzero result, not only negative errno.
    pub fn detach_from_gl_context(&self) -> Result<(), CallbackFailure> {
        if unsafe { native_surface_texture_detach(self.native.raw()) } != 0 {
            Err(runtime(
                "Error during detachFromGLContext (see logcat for details)",
            ))
        } else {
            Ok(())
        }
    }
    /// Original attach to the current actual EGL context and actual texture name.
    pub fn attach_to_gl_context(&self, name: i32) -> Result<(), CallbackFailure> {
        if unsafe { native_surface_texture_attach(self.native.raw(), name) } != 0 {
            Err(runtime(
                "Error during attachToGLContext (see logcat for details)",
            ))
        } else {
            Ok(())
        }
    }
    /// Original null length dereference precedes exact sixteen-element validation.
    pub fn get_transform_matrix(&self, matrix: Option<&mut [f32]>) -> Result<(), CallbackFailure> {
        let matrix = matrix.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if matrix.len() != 16 {
            return Err(native_throwable_sdk::illegal_argument_message(None));
        }
        unsafe {
            native_surface_texture_matrix(self.native.raw(), matrix.as_mut_ptr());
        }
        Ok(())
    }
    /// Actual most-recent image timestamp; no clock or fake initial timestamp.
    pub fn timestamp(&self) -> i64 {
        unsafe { native_surface_texture_timestamp(self.native.raw()) }
    }
    /// Actual most-recent image dataspace.
    pub fn data_space(&self) -> i32 {
        unsafe { native_surface_texture_data_space(self.native.raw()) }
    }
    /// Original explicit release: abandon, not finalize, not clear listener or producer.
    pub fn release(&self) {
        unsafe {
            native_surface_texture_abandon(self.native.raw());
        }
    }
    /// Actual mature isAbandoned, not a Rust release flag.
    pub fn is_released(&self) -> bool {
        unsafe { native_surface_texture_is_abandoned(self.native.raw()) }
    }
    /// Original constructor field, unchanged by release or detach/attach.
    pub fn is_single_buffered(&self) -> bool {
        self.single
    }
    /// Original inherited Object identity, for Surface(SurfaceTexture)'s actual
    /// mName consumer. This is the same allocating object, never its CPP holder.
    pub fn identity_hash_code(&self) -> i32 {
        self as *const Self as usize as i32
    }
    /// Original Object.toString used by Surface's constructor, including the
    /// unsigned hexadecimal hash and the actual SurfaceTexture class.
    pub fn object_to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        let class = "android.graphics.SurfaceTexture";
        let mut result = Vec::new();
        result
            .try_reserve_exact(class.len() + 9)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        result.extend(class.encode_utf16());
        result.push(u16::from(b'@'));
        let mut value = self.identity_hash_code() as u32;
        let mut digits = [0_u16; 8];
        let mut index = digits.len();
        loop {
            index -= 1;
            digits[index] = u16::from(b"0123456789abcdef"[(value & 15) as usize]);
            value >>= 4;
            if value == 0 {
                break;
            }
        }
        result.extend_from_slice(&digits[index..]);
        Ok(result)
    }
    /// Borrow actual IGraphicBufferProducer; a Surface caller takes its own original sp.
    /// # Safety
    /// Receiver does not confuse holder/consumer/NDK types or save an unretained pointer.
    pub unsafe fn with_producer<R>(&self, receiver: impl FnOnce(*mut c_void) -> R) -> R {
        receiver(native_surface_texture_borrow_producer(self.native.raw()))
    }
    /// Original ASurfaceTexture_fromSurfaceTexture takes independent consumer+producer sp.
    /// # Safety
    /// Transfers one genuine ASurfaceTexture release obligation, not the Core holder.
    pub unsafe fn acquire_ndk_surface_texture(&self) -> *mut c_void {
        native_surface_texture_acquire_ndk(self.native.raw())
    }
}
// ABI-INTEROP: JNISurfaceTextureContext::onFrameAvailable
unsafe extern "C" fn post_native(weak: *mut c_void) {
    let Some(surface)=(*weak.cast::<Weak<SurfaceTexture>>()).upgrade() else {return;};
    let handler = surface
        .handler
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let Some(handler)=handler else {return;};
    let handler_dispatcher = handler.dispatcher;
    let event = Arc::new(FrameEvent {
        surface,
        listener: handler.listener,
    });
    let handler = crate::native_handler_runtime_owner::handler_with_source_lease(
        handler.handler.handler().clone().into_owned_native_handle(),
        SourceLease::Rust(event.clone()),
    );
    let handler = Handler::from_owned_native_handle(handler).typed(handler_dispatcher);
    // Original postEventFromNative ignores sendEmptyMessage's boolean (queue quit).
    // SAME target closure roots are held in the existing Message.handler_source
    // through dispatch/rejection/recycle/error release. Original Message.obj remains null.
    match handler.send(event, MessageOptions::default()) {
        Ok(()) | Err(HandlerError::QueueClosed) => (),
        Err(HandlerError::CallbackFailed(_)) => {
            // This fixed typed.send is schedule=1 with a fresh ForeignTarget: it never
            // dispatches, formats an in-use Message or invokes a fallible lifecycle/source.
            // Only execute_or_send(schedule=3) can return a callback failure at this boundary.
            // Native Box/Arc allocation here remains the existing infallible allocation;
            // a future fallible owner change must pair its real result with this caller.
            unreachable!("SurfaceTexture typed asynchronous send has no callback failure producer")
        }
        Err(HandlerError::NullTokenOnSharedHandler) => {
            unreachable!("original SurfaceTexture private nonshared Handler")
        }
    }
}
// ABI-INTEROP: JNISurfaceTextureContext
unsafe extern "C" fn release_weak(weak: *mut c_void) {
    drop(Box::from_raw(weak.cast::<Weak<SurfaceTexture>>()));
}
fn runtime(text: &str) -> CallbackFailure {
    native_throwable_sdk::runtime_exception_message(Some(&text.to_utf16_vec()))
}
fn image_result(status: i32, release: bool) -> Result<(), CallbackFailure> {
    if status == -38 {
        let text = if release {
            "Unable to release texture contents (see logcat for details)"
        } else {
            "Unable to update texture contents (see logcat for details)"
        };
        Err(native_throwable_sdk::illegal_state_message(Some(
            &text.to_utf16_vec(),
        )))
    } else if status < 0 {
        Err(runtime(
            "Error during updateTexImage (see logcat for details)",
        ))
    } else {
        Ok(())
    }
}
