// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BgObjectWithLooper: an ordinary named Thread, not HandlerThread.
//! Core Thread and Framework Looper remain the sole thread/queue authorities.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::SharedReference;
use native_handler_runtime::{CallbackFailure, Looper, new_named_thread, start_thread};
use native_thread_pool_executor_client::thread_construction_failure;
use std::sync::Arc;
type Result<T> = std::result::Result<T, CallbackFailure>;

pub trait Initialized: Send + Sync + 'static {
    fn on_initialized(self: &Arc<Self>, looper: &Looper) -> Result<()>;
    fn original_source(self: &Arc<Self>) -> Result<SharedReference>;
}
/// Starts the ordinary Thread with the actual owner retained through Looper.loop.
pub fn initialize_in_background<T: Initialized>(owner: &Arc<T>, thread_name: &str) -> Result<()> {
    let source = owner.original_source()?;
    let owner = owner.clone();
    let thread = new_named_thread(&thread_name.to_utf16_vec(), &source, move || {
        let looper = Looper::prepare_current_thread().map_err(looper_failure)?;
        owner.on_initialized(&looper)?;
        looper.run().map_err(looper_failure)
    }).map_err(|error| thread_construction_failure(error, |error|
        CallbackFailure::new(ConstructionFailure(error))))?;
    // The live peer owns the target and source while the loop runs.
    start_thread(&thread, |error| CallbackFailure::new(StartFailure(error)))
}
fn looper_failure(error: native_handler_runtime::LooperError) -> CallbackFailure {
    match error {
        native_handler_runtime::LooperError::CallbackFailed(original) => original,
        original => CallbackFailure::new(original),
    }
}
#[derive(Debug)]
struct ConstructionFailure(native_thread_client::ConstructionError);
impl std::fmt::Display for ConstructionFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "original Thread constructor failure: {:?}", self.0) }
}
impl std::error::Error for ConstructionFailure {}
#[derive(Debug)]
struct StartFailure(native_thread_client::StartResult);
impl std::fmt::Display for StartFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "original Thread.start failure {} (native {})", self.0.code, self.0.native_error)
    }
}
impl std::error::Error for StartFailure {}
