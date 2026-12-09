// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original open/fromFd/wrap FD-event listener, using the existing Looper owner.
use super::*;
use native_handler_runtime::{Handler, FD_EVENT_ERROR, FD_EVENT_INPUT};
use crate::native_handler_runtime_owner::{FileDescriptorEventListener, FileDescriptorQueueBinding};
use std::rc::Rc;

/// Original OnCloseListener.onClose, with the same nullable error and escaping failure.
pub trait OnCloseListener: Send + Sync {
    /// Receives null on a clean close or the original status's actual IO failure.
    fn on_close(&self, error: Option<CallbackFailure>) -> Result<(), CallbackFailure>;
}
impl<F> OnCloseListener for F
where F: Fn(Option<CallbackFailure>) -> Result<(), CallbackFailure> + Send + Sync {
    fn on_close(&self, error: Option<CallbackFailure>) -> Result<(), CallbackFailure> { self(error) }
}
/// The same callback when its actual captured state belongs to a Looper thread.
/// It need not acquire Send/Sync merely to be registered from Native code.
pub trait LocalOnCloseListener {
    /// The same close notification, invoked on this listener's actual Looper.
    fn on_close(&self, error: Option<CallbackFailure>) -> Result<(), CallbackFailure>;
}
impl<F> LocalOnCloseListener for F
where F: Fn(Option<CallbackFailure>) -> Result<(), CallbackFailure> {
    fn on_close(&self, error: Option<CallbackFailure>) -> Result<(), CallbackFailure> { self(error) }
}
/// target / registration external hold / same owner-local listener and captures /
/// original remove plus selected callback end; final Rc release stays on owner.
struct LocalCloseListener {
    target: crate::native_handler_runtime_owner::LooperLocalLease<dyn LocalOnCloseListener>,
    thread: std::thread::ThreadId,
}
impl OnCloseListener for LocalCloseListener {
    fn on_close(&self, error: Option<CallbackFailure>) -> Result<(), CallbackFailure> {
        if self.thread != std::thread::current().id() {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "PFD local listener called outside its original Looper")));
        }
        unsafe { self.target.borrow_on_owner().on_close(error) }
    }
}
/// Retains an owner-local callback using the existing Looper local lease. No
/// queue, Handler, thread or transport registry is created.
/// # Safety
/// Called on the callback's original prepared Looper; register only against a
/// Handler on that SAME Looper. That owner outlives registration, every selected
/// callback and final release, as required by LooperLocalLease. Its actual code
/// and enclosing owner remain held through callback and release RETURN.
pub unsafe fn local_on_close_listener(listener: Rc<dyn LocalOnCloseListener>)
    -> Arc<dyn OnCloseListener> {
    Arc::new(LocalCloseListener {
        target: crate::native_handler_runtime_owner::LooperLocalLease::from_current_rc(listener),
        thread: std::thread::current().id(),
    })
}
/// comm / member / same canonical callback FD / status notification then close, or queue retirement.
/// duty / member / exclusive native close duty for comm / original callback close or final retirement.
/// queue / back-reference / original registration owner / same queue lifetime, never pins queue.
/// listener / registration external hold / actual OnCloseListener and its resources / removal plus selected callback end.
///
/// Java's queue/anonymous-listener cycle is replaced by a queue back-reference.
/// The queue still strongly owns the listener. Its final registration/selected
/// callback hold closes the unexposed comm endpoint; it never closes the data FD.
struct CloseListener {
    comm: FileDescriptor,
    duty: Mutex<Option<OwnedFd>>,
    queue: FileDescriptorQueueBinding,
    listener: Arc<dyn OnCloseListener>,
}
impl CloseListener {
    fn close_comm(&self) -> Result<(), CallbackFailure> {
        let duty = self.duty.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        let result = original_result(io::close_quietly_descriptor(&self.comm));
        if result.is_ok() {
            // IoUtils has invalidated and closed this same FD. Disarm its
            // provisional Rust close duty without closing the numeric FD twice.
            if let Some(duty) = duty { let _raw = duty.into_raw_fd(); }
        }
        // An escaping policy failure occurs before Linux.close; the owned
        // local closes that otherwise orphaned fd, preserving the same failure.
        result
    }
    fn dispatch(&self, fd: i32, events: i32) -> Result<i32, CallbackFailure> {
        let status = if events & FD_EVENT_INPUT != 0 {
            let mut buffer = Vec::new();
            buffer.try_reserve_exact(MAX_STATUS).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            buffer.resize(MAX_STATUS, 0);
            read_comm_status_into(&self.comm, &mut buffer, |_, _| {})?
        } else if events & FD_EVENT_ERROR != 0 {
            Some(Arc::new(Status { _status: STATUS_DEAD, _message: None }))
        } else { None };
        if let Some(status) = status {
            self.queue.remove_listener(fd).ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "PFD selected callback lost its original MessageQueue")))?;
            self.close_comm()?;
            self.listener.on_close(status.as_io_exception())?;
            return Ok(0);
        }
        Ok(FD_EVENT_INPUT)
    }
}
impl FileDescriptorEventListener for CloseListener {
    fn on_file_descriptor_events(&self, fd: i32, events: i32)
        -> Result<i32, crate::native_handler_runtime_owner::CallbackFailure> {
        self.dispatch(fd, events).map_err(|error| unsafe {
            crate::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(error.into_owned_handle())
        })
    }
}
fn validate(handler: Option<&Handler>, listener: Option<&Arc<dyn OnCloseListener>>)
    -> Result<(), CallbackFailure> {
    if handler.is_none() { return Err(native_throwable_sdk::illegal_argument_message(
        Some(&"Handler must not be null".to_utf16_vec()))); }
    if listener.is_none() { return Err(native_throwable_sdk::illegal_argument_message(
        Some(&"Listener must not be null".to_utf16_vec()))); }
    Ok(())
}
impl ParcelFileDescriptor {
    /// Original open(file, mode, handler, listener), including validation order.
    pub fn open_with_listener(file: Option<&FilePath>, mode: i32,
        handler: Option<&Handler>, listener: Option<Arc<dyn OnCloseListener>>)
        -> Result<Arc<Self>, CallbackFailure> {
        validate(handler, listener.as_ref())?;
        let owned = Self::open_internal(file, mode)?;
        Self::from_native_fd_with_listener(owned, handler, listener)
    }
    /// Original wrap detaches before fromFd checks handler/listener. No dup.
    pub fn wrap(pfd: Option<&Self>, handler: Option<&Handler>,
        listener: Option<Arc<dyn OnCloseListener>>) -> Result<Arc<Self>, CallbackFailure> {
        let raw = pfd.ok_or_else(native_throwable_sdk::null_pointer_failure)?.detach_fd()?;
        // A successful detach from a valid PFD transfers its exclusive native FD.
        if raw < 0 {
            let descriptor = Some(FileDescriptor::new(raw));
            return Self::from_listener_descriptor(descriptor, None, handler, listener);
        }
        Self::from_native_fd_with_listener(unsafe { std::os::fd::FromRawFd::from_raw_fd(raw) },
            handler, listener)
    }
    fn from_native_fd_with_listener(owned: OwnedFd, handler: Option<&Handler>,
        listener: Option<Arc<dyn OnCloseListener>>) -> Result<Arc<Self>, CallbackFailure> {
        let descriptor = FileDescriptor::new(owned.as_raw_fd());
        Self::from_listener_descriptor(Some(descriptor), Some(owned), handler, listener)
    }
    /// Original hidden fromFd(FileDescriptor,Handler,OnCloseListener).
    /// # Safety
    /// fd is null or the borrowed canonical Core descriptor. On construction,
    /// its original close duty transfers to the returned PFD, without a dup.
    pub unsafe fn from_file_descriptor_with_listener(fd: *const c_void,
        handler: Option<&Handler>, listener: Option<Arc<dyn OnCloseListener>>)
        -> Result<Arc<Self>, CallbackFailure> {
        let descriptor = (!fd.is_null()).then(|| unsafe { FileDescriptor::from_borrowed_raw(fd) });
        Self::from_listener_descriptor(descriptor, None, handler, listener)
    }
    fn from_listener_descriptor(descriptor: Option<FileDescriptor>, provisional: Option<OwnedFd>,
        handler: Option<&Handler>, listener: Option<Arc<dyn OnCloseListener>>)
        -> Result<Arc<Self>, CallbackFailure> {
        validate(handler, listener.as_ref())?;
        let [comm0, comm1] = Self::create_comm_socket_pair()?;
        if descriptor.is_none() {
            return Err(native_throwable_sdk::null_pointer_message(
                Some(&"FileDescriptor must not be null".to_utf16_vec())));
        }
        let comm = FileDescriptor::new(comm0.as_raw_fd());
        if let Some(provisional) = provisional { let _raw = provisional.into_raw_fd(); }
        let pfd = Self::construct_with_comm_guard(descriptor, Some(comm), Some(comm0))?;
        let queue = handler.expect("validated original Handler").queue();
        let queue = unsafe { crate::native_handler_runtime_owner::queue_from_public_handle(
            queue.into_owned_native_handle()) };
        let comm = FileDescriptor::new(comm1.as_raw_fd());
        let raw = comm1.as_raw_fd();
        let callback = Arc::new(CloseListener { comm, duty: Mutex::new(Some(comm1)),
            queue: queue.file_descriptor_binding(), listener: listener.expect("validated original listener") });
        queue.add_file_descriptor_listener(raw, FD_EVENT_INPUT, callback).map_err(CallbackFailure::new)?;
        Ok(pfd)
    }
}
