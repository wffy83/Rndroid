// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ArchTaskExecutor.getIOThreadExecutor's original class-static lambda. Merely obtaining it
//! does not call getInstance, construct DefaultTaskExecutor, or start any worker thread.
use std::sync::Arc;
use once_cell::sync::OnceCell;
/// The original deferred IO-executor object, shared by Room's query and transaction roots.
pub struct IoThreadExecutor { _deferred: () }
static IO: OnceCell<Arc<IoThreadExecutor>> = OnceCell::new();
/// Same original stateless lambda object in this APK's bundled AndroidX class owner.
/// Its as-yet-unentered task execution path is not implemented by constructor-only consumers.
pub fn io_thread_executor() -> Arc<IoThreadExecutor> {
    Arc::clone(IO.get_or_init(|| Arc::new(IoThreadExecutor { _deferred: () })))
}
