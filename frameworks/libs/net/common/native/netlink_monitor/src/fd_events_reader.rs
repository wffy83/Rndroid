// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! FdEventsReader on its supplied Handler queue, with no replacement poll thread.
use native_handler_runtime::{CallbackFailure, FileDescriptorEventListener, Handler,
    MessageQueue, FD_EVENT_ERROR, FD_EVENT_INPUT};
use native_framework::ErrnoException;
use native_framework::native_socket::{OsError, SocketDescriptor};
use crate::shared_log::{callback_failure, is_caught_exception, wtf_with_original};
use std::{error::Error, fmt, io, sync::{Arc, Mutex, Weak,
    atomic::{AtomicI64, Ordering}}};

/// Original socket read and lifecycle hooks supplied by PacketReader/NetlinkMonitor.
pub trait ReaderHooks: Send + Sync + 'static {
    /// Creates a nonblocking socket or returns the original caught creation failure as None.
    fn create_fd(&self) -> Result<Option<SocketDescriptor>, Box<dyn Error + Send + Sync>>;
    /// Packet callback sees the reused receive buffer, only through this borrowed slice.
    fn handle_packet(&self, packet: &[u8]) -> Result<(), Box<dyn Error + Send + Sync>>;
    /// Returns true to stop on an errno other than EAGAIN or EINTR.
    fn handle_read_error(&self, error: &ErrnoException)
        -> Result<bool, Box<dyn Error + Send + Sync>>;
    /// Original logError hook, including the optional actual error object.
    fn log_error(&self, message: &str, error: Option<&(dyn Error + 'static)>)
        -> Result<(), Box<dyn Error + Send + Sync>>;
    /// Called after successful queue registration.
    fn on_start(&self) -> Result<(), Box<dyn Error + Send + Sync>> { Ok(()) }
    /// Called after listener removal and descriptor close.
    fn on_stop(&self) -> Result<(), Box<dyn Error + Send + Sync>> { Ok(()) }
    /// PacketReader's default implementation is Os.read.
    fn read_packet(&self, fd: &SocketDescriptor, packet: &mut [u8]) -> Result<usize, OsError> {
        fd.read(packet)
    }
}

/// Start/stop thread, queue registration, or original hook failure.
#[derive(Debug)]
pub enum ReaderError {
    /// A public method was called off its constructor Handler's Looper.
    WrongThread(&'static str),
    /// The shared MessageQueue rejected the FD registration.
    Registration(io::Error),
    /// A subclass hook failed; its original error object remains owned here.
    Hook(Box<dyn Error + Send + Sync>),
}
impl fmt::Display for ReaderError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongThread(message) => out.write_str(message),
            Self::Registration(error) => error.fmt(out),
            Self::Hook(error) => error.fmt(out),
        }
    }
}
impl Error for ReaderError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self { Self::Registration(error) => Some(error), Self::Hook(error) => Some(&**error),
            Self::WrongThread(_) => None }
    }
}
impl ReaderError {
    fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Hook(error) => callback_failure(error),
            other => CallbackFailure::new(other),
        }
    }
}

struct ReaderCore {
    queue: MessageQueue,
    hooks: Arc<dyn ReaderHooks>,
    fd: Mutex<Option<SocketDescriptor>>,
    buffer: Mutex<Option<Vec<u8>>>,
    buffer_size: usize,
    packets_received: AtomicI64,
}

// Os.read invokes BlockGuard before entering Linux. Do not hold a new Rust field lock across
// that policy callback or the subclass packet callback; the same Java byte[] is returned after.
struct BufferLease<'a> { owner: &'a ReaderCore, bytes: Vec<u8> }
impl Drop for BufferLease<'_> {
    fn drop(&mut self) {
        *self.owner.buffer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            = Some(std::mem::take(&mut self.bytes));
    }
}

// MessageQueue owns its listener; the listener must not own the queue back through ReaderCore.
// The original Java reference cycle is collectible, whereas an Arc cycle would leak the FD.
struct ReaderListener(Weak<ReaderCore>);

impl FileDescriptorEventListener for ReaderListener {
    fn on_file_descriptor_events(&self, fd: i32, events: i32)
        -> Result<i32, CallbackFailure> {
        self.0.upgrade().map_or(Ok(0), |reader|
            reader.on_file_descriptor_events(fd, events))
    }
}

impl ReaderCore {
    fn running_fd(&self) -> Option<i32> {
        self.fd.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(SocketDescriptor::raw_fd).filter(|fd| *fd >= 0)
    }
    fn running_descriptor(&self) -> Option<SocketDescriptor> {
        self.fd.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned()
    }
    fn borrow_buffer(&self) -> Result<BufferLease<'_>, ReaderError> {
        let bytes = self.buffer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .take().ok_or_else(|| ReaderError::Hook(Box::new(io::Error::new(
                io::ErrorKind::Other, "FdEventsReader buffer reentered"))))?;
        Ok(BufferLease { owner: self, bytes })
    }

    fn unregister_and_destroy_fd(&self) -> Result<(), ReaderError> {
        // Original checks mFd != null, not mFd.valid(). A previous close may have
        // invalidated its integer before throwing an unchecked policy failure.
        let Some(fd) = self.running_descriptor() else { return Ok(()); };
        self.queue.remove_file_descriptor_listener(fd.raw_fd());
        // Keep the original field until closeFd returns; neither a policy callback nor
        // a failed close may observe an invented earlier mFd=null/onStop transition.
        fd.close_quietly().map_err(|error| ReaderError::Hook(Box::new(error)))?;
        let closed = self.fd.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(closed);
        self.hooks.on_stop().map_err(ReaderError::Hook)
    }

    fn handle_input(&self) -> Result<bool, ReaderError> {
        while let Some(fd) = self.running_descriptor().filter(|fd| fd.raw_fd() >= 0) {
            let mut buffer = self.borrow_buffer()?;
            match self.hooks.read_packet(&fd, &mut buffer.bytes) {
                Ok(0) => {
                    if self.running_fd().is_some() {
                        self.hooks.log_error("Socket closed, exiting", None)
                            .map_err(ReaderError::Hook)?;
                    }
                    break;
                },
                Ok(count) => {
                    self.packets_received.fetch_add(1, Ordering::Relaxed);
                    if let Err(error) = self.hooks.handle_packet(&buffer.bytes[..count]) {
                        if !is_caught_exception(&*error) { return Err(ReaderError::Hook(error)); }
                        self.hooks.log_error("handlePacket error: ", Some(&*error))
                            .map_err(ReaderError::Hook)?;
                        wtf_with_original("FdEventsReader", "Error handling packet", error)
                            .map_err(ReaderError::Hook)?;
                    }
                },
                Err(error) => {
                    match error {
                        OsError::Errno(original) if original.errno() == libc::EAGAIN => return Ok(true),
                        OsError::Errno(original) if original.errno() == libc::EINTR => continue,
                        OsError::Errno(original) => {
                            if self.running_fd().is_none() { break; }
                            if self.hooks.handle_read_error(&original)
                                .map_err(ReaderError::Hook)? { break; }
                        },
                        other => {
                            if !other.is_exception() {
                                return Err(ReaderError::Hook(Box::new(other)));
                            }
                            if self.running_fd().is_some() {
                                self.hooks.log_error("readPacket error: ", Some(&other))
                                    .map_err(ReaderError::Hook)?;
                            }
                            break;
                        },
                    }
                },
            }
        }
        Ok(false)
    }
}

impl FileDescriptorEventListener for ReaderCore {
    fn on_file_descriptor_events(&self, _fd: i32, _events: i32)
        -> Result<i32, CallbackFailure> {
        // EVENT_ERROR is intentionally drained too, to obtain the kernel's actual errno.
        if self.running_fd().is_none()
            || !self.handle_input().map_err(ReaderError::into_callback_failure)? {
            self.unregister_and_destroy_fd().map_err(ReaderError::into_callback_failure)?;
            Ok(0)
        } else { Ok(FD_EVENT_INPUT | FD_EVENT_ERROR) }
    }
}

impl Drop for ReaderCore {
    fn drop(&mut self) {
        if let Some(fd) = self.fd.get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take() {
            self.queue.remove_file_descriptor_listener(fd.raw_fd());
            drop(fd);
        }
    }
}

/// Per-instance FdEventsReader. A queue registration lasts through stop/error/Looper disposal;
/// a released owner also removes its FD without creating an uncollectable Rust reference cycle.
pub struct FdEventsReader {
    handler: Handler,
    core: Arc<ReaderCore>,
}
impl FdEventsReader {
    /// Binds the original reusable buffer to the supplied Handler's existing queue.
    pub fn new(handler: Handler, buffer_size: usize, hooks: Arc<dyn ReaderHooks>) -> Self {
        let queue = handler.queue();
        Self { handler, core: Arc::new(ReaderCore { queue, hooks,
            fd: Mutex::new(None), buffer: Mutex::new(Some(vec![0; buffer_size])),
            buffer_size,
            packets_received: AtomicI64::new(0) }) }
    }
    /// Opens and registers the FD on this Handler's Looper; false is a caught socket failure.
    pub fn start(&self) -> Result<bool, ReaderError> {
        if !self.handler.is_current_thread() {
            return Err(ReaderError::WrongThread("start() called from off-thread"));
        }
        // createAndRegisterFd checks the field, even if its descriptor became invalid.
        if self.core.running_descriptor().is_some() { return Ok(true); }
        let fd = match self.core.hooks.create_fd() {
            Ok(Some(fd)) => fd,
            Ok(None) => return Ok(false),
            Err(error) => {
                if !is_caught_exception(&*error) { return Err(ReaderError::Hook(error)); }
                self.core.hooks.log_error("Failed to create socket: ", Some(&*error))
                    .map_err(ReaderError::Hook)?;
                return Ok(false);
            },
        };
        let raw = fd.raw_fd();
        *self.core.fd.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(fd);
        if let Err(error) = self.core.queue.add_file_descriptor_listener(raw,
            FD_EVENT_INPUT | FD_EVENT_ERROR,
            Arc::new(ReaderListener(Arc::downgrade(&self.core)))) {
            // AOSP has no registration rollback here: mFd was already assigned.
            // Leave it available to the original explicit stop/retry path.
            return Err(ReaderError::Registration(error));
        }
        self.core.hooks.on_start().map_err(ReaderError::Hook)?;
        Ok(true)
    }
    /// Removes the listener, closes the socket, then runs onStop on the same Looper.
    pub fn stop(&self) -> Result<(), ReaderError> {
        if !self.handler.is_current_thread() {
            return Err(ReaderError::WrongThread("stop() called from off-thread"));
        }
        self.core.unregister_and_destroy_fd()
    }
    /// Original successful read-call counter, before packet parsing.
    pub fn num_packets_received(&self) -> i64 {
        self.core.packets_received.load(Ordering::Relaxed)
    }
    /// Original receive buffer length.
    pub fn recv_buf_size(&self) -> usize {
        self.core.buffer_size
    }
    /// Retains the exact constructor Handler identity.
    pub fn handler(&self) -> Handler { self.handler.clone() }
}
