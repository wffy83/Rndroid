// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Executors.DefaultThreadFactory, shared by loaded consumers.
//! Native thread names and scheduling; no Java ThreadGroup or daemon lifetime state.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_thread_client::{ConstructionError, Thread};
#[cfg(not(native_framework_libcore))]
use native_thread_client::ThreadTarget;
use std::sync::atomic::{AtomicI32, Ordering};

static POOL_NUMBER: AtomicI32 = AtomicI32::new(1);

/// Original Executors factory with its own counter and process-wide pool prefix.
pub struct DefaultThreadFactory {
    prefix: String,
    thread_number: AtomicI32,
}

impl DefaultThreadFactory {
    /// Reserves the next original pool number without starting a worker.
    pub fn new() -> Self {
        let pool = POOL_NUMBER.fetch_add(1, Ordering::SeqCst);
        Self {
            prefix: format!("pool-{pool}-thread-"),
            thread_number: AtomicI32::new(1),
        }
    }

    fn next_name(&self) -> String {
        let number = self.thread_number.fetch_add(1, Ordering::SeqCst);
        format!("{}{number}", self.prefix)
    }

    /// Original named Thread creation from the owned Worker supplied by the pool.
    #[cfg(not(native_framework_libcore))]
    pub fn new_thread(&self, body: ThreadTarget) -> Result<Thread, ConstructionError> {
        let name = self.next_name().to_utf16_vec();
        Thread::with_target(&name, 0, body, None).map(normalize_priority)
    }

    /// The original Framework-local factory and Worker use the Rust Thread owner.
    #[cfg(native_framework_libcore)]
    pub(crate) unsafe fn new_thread(&self, body: std::sync::Arc<dyn native_thread_client::RustRun>)
        -> Result<Thread, ConstructionError> {
        let name = self.next_name().to_utf16_vec();
        Thread::from_construction(crate::native_thread::create_named_rust(&name, 0, body))
            .map(normalize_priority)
    }
}

fn normalize_priority(thread: Thread) -> Thread {
    // Executors.java611 normalizes priority after construction and before publication.
    let identity = thread.identity_fields().expect("new Thread constructor");
    if identity.priority != 5 {
        unsafe { thread.set_unstarted_priority(5) };
    }
    thread
}
