// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

unsafe extern "C" fn release_capability<T>(context: *mut c_void) { drop(Box::from_raw(context.cast::<T>())); }
unsafe extern "C" fn observer_start(context: *mut c_void, info: *const MessageDispatchInfo, token: *mut u64) -> *mut c_void {
    let observer = &*context.cast::<Arc<dyn LooperObserver>>();
    match observer.message_dispatch_starting(*info) {
        Ok(value) => { token.write(value); std::ptr::null_mut() }, Err(error) => error.into_owned_handle(),
    }
}
unsafe extern "C" fn observer_finish(context: *mut c_void, token: u64, info: *const MessageDispatchInfo) -> *mut c_void {
    transfer_result((*context.cast::<Arc<dyn LooperObserver>>()).message_dispatched(token, *info))
}
unsafe extern "C" fn observer_failed(context: *mut c_void, token: u64, info: *const MessageDispatchInfo, error: *const c_void) -> *mut c_void {
    let error = CallbackFailure::from_borrowed_handle(error);
    transfer_result((*context.cast::<Arc<dyn LooperObserver>>()).dispatching_failed(token, *info, &error))
}
/// Replaces the original shared observer slot. In-flight dispatch retains the old snapshot.
pub fn set_looper_observer(observer: Option<Arc<dyn LooperObserver>>) {
    if let Some(observer) = observer {
        let context = Box::into_raw(Box::new(observer)).cast();
        let status = unsafe { ffi::native_handler_runtime_set_observer(context, Some(observer_start),
            Some(observer_finish), Some(observer_failed), Some(release_capability::<Arc<dyn LooperObserver>>)) };
        if status != 0 {
            unsafe { release_capability::<Arc<dyn LooperObserver>>(context) };
            panic!("invalid internal observer arguments");
        }
    } else { unsafe { ffi::native_handler_runtime_clear_observer() }; }
}
enum IdleCapability {
    Shared(Arc<dyn IdleHandler>),
    Local(Rc<dyn LocalIdleHandler>),
}
unsafe extern "C" fn idle_callback(context: *mut c_void, keep: *mut bool) -> *mut c_void {
    let result = match &*context.cast::<IdleCapability>() {
        IdleCapability::Shared(handler) => handler.queue_idle(),
        IdleCapability::Local(handler) => handler.queue_idle(),
    };
    match result {
        Ok(value) => { keep.write(value); std::ptr::null_mut() }, Err(error) => error.into_owned_handle(),
    }
}
unsafe extern "C" fn fd_callback(context: *mut c_void, fd: i32, events: i32, next: *mut i32) -> *mut c_void {
    match (*context.cast::<Arc<dyn FileDescriptorEventListener>>()).on_file_descriptor_events(fd, events) {
        Ok(value) => { next.write(value); std::ptr::null_mut() }, Err(error) => error.into_owned_handle(),
    }
}
impl MessageQueue {
    /// Registers the original idle capability without a client-side listener registry.
    pub fn add_idle_handler(&self, handler: Arc<dyn IdleHandler>) -> IdleHandlerToken {
        self.add_idle_handler_internal(handler, None)
    }
    /// Same original addIdleHandler, with the real enclosing Application/image
    /// root transported independently of its listener payload. The Runtime owns
    /// that root through each snapshot and the final release callback's return.
    pub fn add_idle_handler_with_source(&self, handler: Arc<dyn IdleHandler>,
        source: &native_application_abi::Reference) -> IdleHandlerToken {
        self.add_idle_handler_internal(handler, Some(source))
    }
    fn add_idle_handler_internal(&self, handler: Arc<dyn IdleHandler>,
        source: Option<&native_application_abi::Reference>) -> IdleHandlerToken {
        let context = Box::into_raw(Box::new(IdleCapability::Shared(handler))).cast();
        let mut token = 0;
        let status = unsafe { ffi::native_handler_runtime_add_idle(self.raw.as_ptr(), context,
            Some(idle_callback), Some(release_capability::<IdleCapability>), false, &mut token,
            source.map_or(std::ptr::null(), |source| source)) };
        if status != 0 {
            unsafe { release_capability::<IdleCapability>(context) };
            panic!("invalid internal idle arguments");
        }
        IdleHandlerToken(token)
    }
    /// Registers a main-thread-only listener on the existing published main Queue.
    /// Removal on any thread preserves an in-flight snapshot and retires its final local lease
    /// on the main owner. Disposing the native peer does not unregister this logical listener.
    pub fn add_local_idle_handler(&self, handler: Rc<dyn LocalIdleHandler>)
        -> Result<IdleHandlerToken, LooperError> {
        let context = Box::into_raw(Box::new(IdleCapability::Local(handler))).cast();
        let mut token = 0;
        let status = unsafe { ffi::native_handler_runtime_add_idle(self.raw.as_ptr(), context,
            Some(idle_callback), Some(release_capability::<IdleCapability>), true, &mut token,
            std::ptr::null()) };
        match status {
            0 => Ok(IdleHandlerToken(token)),
            -2 => { unsafe { release_capability::<IdleCapability>(context) }; Err(LooperError::WrongThread) }
            _ => { unsafe { release_capability::<IdleCapability>(context) }; panic!("invalid internal idle arguments") }
        }
    }
    /// Removes the original idle registration.
    pub fn remove_idle_handler(&self, token: IdleHandlerToken) -> bool {
        unsafe { ffi::native_handler_runtime_remove_idle(self.raw.as_ptr(), token.0) }
    }
    /// Registers the original FD listener, preserving caller FD ownership and replacement rules.
    pub fn add_file_descriptor_listener(&self, fd: i32, events: i32, listener: Arc<dyn FileDescriptorEventListener>) -> io::Result<()> {
        let context = Box::into_raw(Box::new(listener)).cast();
        match unsafe { ffi::native_handler_runtime_add_fd(self.raw.as_ptr(), fd, events, context,
            Some(fd_callback), Some(release_capability::<Arc<dyn FileDescriptorEventListener>>)) } {
            0 => Ok(()),
            -22 => {
                unsafe { release_capability::<Arc<dyn FileDescriptorEventListener>>(context) };
                Err(io::Error::new(io::ErrorKind::InvalidInput, "file descriptor must be non-negative"))
            }
            -32 => Err(io::Error::new(io::ErrorKind::BrokenPipe, "message queue has been disposed")),
            _ => unreachable!("invalid Runtime FD registration status"),
        }
    }
    /// Removes the original FD registration; never closes the descriptor.
    pub fn remove_file_descriptor_listener(&self, fd: i32) -> bool {
        unsafe { ffi::native_handler_runtime_remove_fd(self.raw.as_ptr(), fd) }
    }
}
