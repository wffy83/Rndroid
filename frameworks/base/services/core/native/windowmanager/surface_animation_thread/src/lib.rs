// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native constructor of Android 14's `com.android.server.wm.SurfaceAnimationThread`.
//! Only the original shared thread/Handler is created; no animation or window authority moves here.

#[cfg(not(native_services_image))]
extern crate self as native_surface_animation_thread;
#[cfg(not(native_services_image))]
extern crate native_service_thread;

use native_framework::native_handler_runtime::{Handler, THREAD_PRIORITY_DISPLAY, TRACE_TAG_WINDOW_MANAGER};
use crate::native_service_thread::ServiceThread;
use std::io;
use std::sync::{Arc, Mutex};

static INSTANCE: Mutex<Option<Arc<SurfaceAnimationThread>>> = Mutex::new(None);

/// Original system_server animation thread singleton, not an owner-local worker copy.
pub struct SurfaceAnimationThread {
    thread: ServiceThread,
    handler: Handler,
}

impl SurfaceAnimationThread {
    /// Original synchronized get/ensureThreadLocked construction order.
    pub fn process_shared() -> io::Result<Arc<Self>> {
        let mut slot = INSTANCE.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(thread) = &*slot { return Ok(thread.clone()); }
        let thread = ServiceThread::start("android.anim.lf", THREAD_PRIORITY_DISPLAY, false)?;
        thread.queue().set_trace_tag(TRACE_TAG_WINDOW_MANAGER);
        let handler = thread.create_shared_handler();
        let owner = Arc::new(Self { thread, handler });
        *slot = Some(owner.clone());
        Ok(owner)
    }

    /// Retains the original shared synchronous Handler identity.
    pub fn handler(&self) -> Handler { self.handler.clone() }

    /// Original live HandlerThread TID; no additional worker is created.
    pub fn thread_id(&self) -> i32 { self.thread.thread_id() }
}
