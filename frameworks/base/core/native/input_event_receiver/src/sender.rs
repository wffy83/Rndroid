// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! InputEventSender's original libinput publisher and supplied MessageQueue.
//! The native FD callback weakly refers to the original caller, then owns one
//! complete caller lease for the response loop and any returned failure.
use crate::native_framework_input_channel::InputChannel;
use native_handler_runtime::{CallbackFailure, MessageQueue};
use crate::native_input_event::InputEventReference;
use crate::native_key_event::KeyEvent;
use crate::native_motion_event::MotionEvent;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::{Arc, Weak};

/// The original ImeInputEventSender callback destination on the supplied Looper.
pub trait InputEventSenderCallbacks: Send + Sync {
    /// Returns the completion to the InputMethodManager that sent this event.
    fn on_input_event_finished(&self, sequence: i32, handled: bool) -> Result<(), CallbackFailure>;
}

type CallbackOwner = dyn InputEventSenderCallbacks;

#[repr(C)]
struct Callbacks {
    context: *mut c_void,
    acquire: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    release: unsafe extern "C" fn(*mut c_void),
    finished: unsafe extern "C" fn(*mut c_void, u32, bool) -> *mut c_void,
    release_context: unsafe extern "C" fn(*mut c_void),
}

extern "C" {
    fn native_ime_input_sender_create(channel: *mut c_void, queue: *const c_void,
        callbacks: *const Callbacks) -> *mut c_void;
    fn native_ime_input_sender_dispose(sender: *mut c_void);
    fn native_ime_input_sender_send_key(sender: *mut c_void, sequence: u32,
        event: *const c_void) -> i32;
    fn native_ime_input_sender_send_motion(sender: *mut c_void, sequence: u32,
        event: *const c_void) -> i32;
}

/// One original InputEventSender bound to one channel and its actual Looper.
pub struct InputEventSender(NonNull<c_void>);
// The constructor/method safety contract serializes publication on the queue's
// Looper. The opaque strong lease and Looper::removeFd may be released elsewhere.
unsafe impl Send for InputEventSender {}
unsafe impl Sync for InputEventSender {}

impl InputEventSender {
    /// Creates the native sender on the original Looper and exact input channel.
    /// # Safety
    /// The caller serializes use on `queue` and retains the actual callback owner.
    pub unsafe fn new(channel: &InputChannel, queue: MessageQueue, owner: &Arc<CallbackOwner>)
        -> Result<Self, CallbackFailure> {
        let channel = channel.retain_for_receiver().ok_or_else(|| {
            let message: Vec<u16> = "InputChannel is not initialized.".encode_utf16().collect();
            native_throwable_sdk::runtime_exception_message(Some(&message))
        })?;
        let callbacks = Callbacks {
            context: Box::into_raw(Box::new(Arc::downgrade(owner))).cast(),
            acquire, release, finished, release_context,
        };
        let pointer = native_ime_input_sender_create(channel.as_native_handle(),
            queue.into_owned_native_handle(), &callbacks);
        NonNull::new(pointer).map(Self).ok_or_else(|| {
            let message: Vec<u16> = "MessageQueue is not initialized.".encode_utf16().collect();
            native_throwable_sdk::runtime_exception_message(Some(&message))
        })
    }

    /// Publishes the same KeyEvent or all original MotionEvent samples.
    /// # Safety
    /// Invoke only on this sender's Looper, while the channel and event are live.
    pub unsafe fn send_input_event(&self, sequence: i32, event: &InputEventReference)
        -> Result<bool, CallbackFailure> {
        let sequence = sequence as u32;
        let status = if let Some(key) = event.event().as_any().downcast_ref::<KeyEvent>() {
            let native = key.to_native();
            native_ime_input_sender_send_key(self.0.as_ptr(), sequence, native.as_ptr())
        } else if let Some(motion) = event.event().as_any().downcast_ref::<MotionEvent>() {
            motion.with_native_for_read(|native|
                native_ime_input_sender_send_motion(self.0.as_ptr(), sequence, native))
        } else {
            return Err(native_throwable_sdk::class_cast_message(None));
        };
        Ok(status == 0)
    }
}

impl Drop for InputEventSender {
    fn drop(&mut self) { unsafe { native_ime_input_sender_dispose(self.0.as_ptr()); } }
}

// ABI-INTEROP: NativeInputEventSender::processConsumerResponse
unsafe extern "C" fn acquire(context: *mut c_void) -> *mut c_void {
    (*context.cast::<Weak<CallbackOwner>>()).upgrade().map_or(std::ptr::null_mut(), |owner|
        Box::into_raw(Box::new(owner)).cast())
}

// ABI-INTEROP: NativeInputEventSender::processConsumerResponse
unsafe extern "C" fn release(owner: *mut c_void) {
    drop(Box::from_raw(owner.cast::<Arc<CallbackOwner>>()));
}

// ABI-INTEROP: NativeInputEventSender::notifyConsumerResponse
unsafe extern "C" fn finished(owner: *mut c_void, sequence: u32, handled: bool) -> *mut c_void {
    let owner = &*owner.cast::<Arc<CallbackOwner>>();
    super::returned(super::callback_boundary(||
        owner.on_input_event_finished(sequence as i32, handled)))
}

// ABI-INTEROP: NativeInputEventSender::~NativeInputEventSender
unsafe extern "C" fn release_context(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Weak<CallbackOwner>>()));
}
