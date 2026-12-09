// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InputMethodPrivilegedOperations and its process-global weak-token
//! registry. The helper owns only the actual privileged-operations interface;
//! it does not own IMMS state, an IME binding, a replacement token or Handler.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_input_method_interface::privileged_operations::{self, IInputMethodPrivilegedOperations};
use binder::{SpIBinder, Strong, WpIBinder};
use native_handler_runtime::CallbackFailure;
use once_cell::sync::Lazy;
use parking_lot::ReentrantMutex;
use std::cell::RefCell;
use std::sync::{Arc, Weak};

const TAG: &str = "InputMethodPrivilegedOperations";

/// The original wrapper with its one OpsHolder allocation.
pub struct InputMethodPrivilegedOperations {
    // Java OpsHolder.set/getAndWarnIfNull synchronize on this same monitor.
    // Never keep the additional storage borrow over toString, trace capture
    // or another callback; the original monitor remains reentrant throughout.
    operations: ReentrantMutex<RefCell<Option<Strong<dyn IInputMethodPrivilegedOperations>>>>,
}

impl Default for InputMethodPrivilegedOperations {
    fn default() -> Self { Self::new() }
}
impl InputMethodPrivilegedOperations {
    /// Original new helper: mOps.mPrivOps is null, no Binder/Service query occurs.
    pub fn new() -> Self { Self { operations: ReentrantMutex::new(RefCell::new(None)) } }

    /// Original public set's requireNonNull before the synchronized one-time set.
    pub fn set(&self, operations: Option<SpIBinder>) -> Result<(), CallbackFailure> {
        let operations = operations.ok_or_else(|| native_throwable_sdk::null_pointer_message(
            Some(&"privOps must not be null".to_utf16_vec())))?;
        let operations = privileged_operations::from_binder(operations)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let monitor = self.operations.lock();
        let occupied = monitor.borrow().is_some();
        if occupied {
            let mut message: Vec<u16> =
                "IInputMethodPrivilegedOperations must be set at most once. privOps="
                    .to_utf16_vec();
            // Java concatenates the NEW argument before constructing its ISE.
            // Preserve that argument's actual virtual text and error priority.
            message.extend(operations.to_string_utf16()?);
            return Err(native_throwable_sdk::illegal_state_message(Some(&message)));
        }
        *monitor.borrow_mut() = Some(operations);
        Ok(())
    }

    #[inline(never)]
    fn get_and_warn_if_null(&self)
        -> Result<Option<Strong<dyn IInputMethodPrivilegedOperations>>, CallbackFailure> {
        let monitor = self.operations.lock();
        // The original returns mPrivOps after its warning. Re-read the same
        // field, rather than return a stale value obtained before a reentry.
        if monitor.borrow().is_none() {
            let mut message = caller_method_name()?;
            message.extend(" is ignored. Call it within attachToken() and InputMethodService.onDestroy()"
                .encode_utf16());
            crate::native_log_output::record_utf16(crate::native_log_output::MAIN, 6,
                &TAG.to_utf16_vec(), &message);
        }
        let result = monitor.borrow().clone();
        Ok(result)
    }

    /// Original setImeWindowStatusAsync, including RemoteException-only rethrow.
    #[inline(never)]
    pub fn set_ime_window_status_async(&self, visibility: i32, back_disposition: i32)
        -> Result<(), CallbackFailure> {
        let operations = match self.get_and_warn_if_null()? {
            Some(operations) => operations, None => return Ok(()),
        };
        operations.set_ime_window_status(visibility, back_disposition).map_err(remote_rethrow)
    }

    /// Original applyImeVisibilityAsync over the current IME's installed operations.
    #[inline(never)]
    pub fn apply_ime_visibility_async(&self, window: Option<SpIBinder>, visible: bool,
        stats: Option<Arc<crate::native_ime_tracker_token::Token>>) -> Result<(), CallbackFailure> {
        let Some(operations) = self.get_and_warn_if_null()? else { return Ok(()); };
        operations.apply_ime_visibility(window, visible, stats).map_err(remote_rethrow)
    }

    /// Original hideMySoftInput: sends a not-done AndroidFuture<Void> and waits for IMMS to
    /// complete it, as CompletableFutureUtil.getResult does.
    #[inline(never)]
    pub fn hide_my_soft_input(&self, flags: i32, reason: i32) -> Result<(), CallbackFailure> {
        let Some(operations) = self.get_and_warn_if_null()? else { return Ok(()); };
        let future = crate::native_input_method_interface::android_future::VoidFuture::new();
        operations.hide_my_soft_input(flags, reason, Some(future.binder())).map_err(remote_rethrow)?;
        future.wait()
    }

    /// Original nullable token, no preflight liveness or selected-IME test.
    #[inline(never)]
    pub fn report_start_input_async(&self, token: Option<SpIBinder>)
        -> Result<(), CallbackFailure> {
        let operations = match self.get_and_warn_if_null()? {
            Some(operations) => operations, None => return Ok(()),
        };
        operations.report_start_input(token).map_err(remote_rethrow)
    }

    /// Original reportFullscreenModeAsync, not the deprecated IMM route.
    #[inline(never)]
    pub fn report_fullscreen_mode_async(&self, fullscreen: bool) -> Result<(), CallbackFailure> {
        let operations = match self.get_and_warn_if_null()? {
            Some(operations) => operations, None => return Ok(()),
        };
        operations.report_fullscreen(fullscreen).map_err(remote_rethrow)
    }
}

fn remote_rethrow(failure: CallbackFailure) -> CallbackFailure {
    if native_binder_death::is_remote_callback_failure(&failure) {
        native_binder_death::remote_exception::rethrow_callback_failure_from_system_server(failure)
    } else { failure }
}

#[derive(Debug)]
enum CallerFailure { Incomplete(u32, u64), Missing(usize), AnchorMissing }
impl std::fmt::Display for CallerFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Incomplete(code, address) => write!(output,
                "InputMethodPrivilegedOperations: incomplete Native stack ({code}, {address:#x})"),
            Self::Missing(index) => write!(output, "InputMethodPrivilegedOperations: missing frame {index}"),
            Self::AnchorMissing => output.write_str(
                "InputMethodPrivilegedOperations: own Native caller frame not found"),
        }
    }
}
impl std::error::Error for CallerFailure {}

// Original OpsHolder.getCallerMethodName gets the stack once and takes the
// helper's caller-of-caller (the public privileged operation). Native capture
// frames are located by this real code address, not guessed VM/FFI depth.
// Keep both getAndWarnIfNull and the three public callers uninlined above.
#[inline(never)]
fn caller_method_name() -> Result<Vec<u16>, CallbackFailure> {
    let trace = native_thread_client::StackTrace::capture()
        .ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
    let info = trace.info();
    if info.error != 0 {
        return Err(CallbackFailure::new(CallerFailure::Incomplete(info.error, info.error_address)));
    }
    let address = caller_method_name as usize as u64;
    #[cfg(target_arch = "arm")]
    let address = address & !1;
    let mut anchor = None;
    for index in 0..info.count {
        let frame = trace.frame(index).ok_or_else(|| CallbackFailure::new(CallerFailure::Missing(index)))?;
        if frame.pc.checked_sub(frame.function_offset) == Some(address) { anchor = Some(index); break; }
    }
    let index = anchor.ok_or_else(|| CallbackFailure::new(CallerFailure::AnchorMissing))? + 2;
    if index >= info.count { return Ok("<bottom of call stack>".to_utf16_vec()); }
    let frame = trace.frame(index).ok_or_else(|| CallbackFailure::new(CallerFailure::Missing(index)))?;
    // No Java class/method metadata is synthesized. Preserve the actual Native
    // demangled function supplied by the same Thread stack; unknown stays unknown.
    Ok(if frame.function.is_empty() { "<unknown>".to_utf16_vec() }
        else { String::from_utf8_lossy(frame.function).to_utf16_vec() })
}

struct Entry { token: Option<WpIBinder>, operations: Weak<InputMethodPrivilegedOperations> }
impl Entry {
    fn matches(&self, token: Option<&WpIBinder>) -> bool {
        match (&self.token, token) {
            (None, None) => true,
            (Some(original), Some(token)) => original == token,
            _ => false,
        }
    }
}
struct Registry { entries: Option<Vec<Entry>>, nop: Option<Arc<InputMethodPrivilegedOperations>> }
static REGISTRY: Lazy<ReentrantMutex<RefCell<Registry>>> = Lazy::new(||
    ReentrantMutex::new(RefCell::new(Registry { entries: None, nop: None })));

fn expunge_stale(state: &RefCell<Registry>) {
    let keys: Vec<_> = state.borrow().entries.as_ref().map_or_else(Vec::new,
        |entries| entries.iter().filter_map(|entry| entry.token.clone()).collect());
    for key in keys {
        // A successful promotion is released WITHOUT a storage borrow. A final
        // mature Binder release may synchronously invoke its own destructor;
        // reentry keeps the original reentrant sLock, not a RefCell borrow.
        let expired = key.promote().is_none();
        if expired {
            let removed = {
                let mut state = state.borrow_mut();
                let Some(entries) = state.entries.as_mut() else { continue; };
                entries.iter().position(|entry| entry.token.as_ref() == Some(&key))
                    .map(|index| entries.remove(index))
            };
            drop(removed);
        }
    }
}

/// Original InputMethodPrivilegedOperationsRegistry, not a binding authority.
pub mod registry {
    use super::*;
    /// Stores weak references to this SAME token and helper. Null is a real map
    /// key. The caller, not this registry, owns their original strong lifetimes.
    pub fn put(token: Option<SpIBinder>, operations: &Arc<InputMethodPrivilegedOperations>) {
        let monitor = REGISTRY.lock();
        expunge_stale(&monitor);
        let weak_token = token.map(|mut token| token.downgrade());
        let removed = {
            let mut state = monitor.borrow_mut();
            let entries = state.entries.get_or_insert_with(Vec::new);
            let mut removed = Vec::new();
            let mut index = 0;
            while index < entries.len() {
                if entries[index].matches(weak_token.as_ref()) {
                    removed.push(entries.remove(index));
                } else { index += 1; }
            }
            entries.push(Entry { token: weak_token, operations: Arc::downgrade(operations) });
            removed
        };
        drop(removed);
    }
    /// The original missing/dead entry returns the lazy original empty helper;
    /// its reached operations still produce the required warning, not fake IME success.
    pub fn get(token: Option<&SpIBinder>) -> Arc<InputMethodPrivilegedOperations> {
        let monitor = REGISTRY.lock();
        expunge_stale(&monitor);
        let weak_token = token.cloned().map(|mut token| token.downgrade());
        let found = {
            let state = monitor.borrow();
            state.entries.as_ref().and_then(|entries| entries.iter()
                .find(|entry| entry.matches(weak_token.as_ref()))
                .and_then(|entry| entry.operations.upgrade()))
        };
        if let Some(found) = found { return found; }
        let mut state = monitor.borrow_mut();
        state.nop.get_or_insert_with(|| Arc::new(InputMethodPrivilegedOperations::new())).clone()
    }
    /// Optional original onDestroy suffix. Emptying the map clears sRegistry,
    /// while sNop stays the same independently allocated empty helper.
    pub fn remove(token: Option<&SpIBinder>) {
        let monitor = REGISTRY.lock();
        expunge_stale(&monitor);
        let weak_token = token.cloned().map(|mut token| token.downgrade());
        let removed = {
            let mut state = monitor.borrow_mut();
            let Some(entries) = state.entries.as_mut() else { return; };
            let mut removed = Vec::new();
            let mut index = 0;
            while index < entries.len() {
                if entries[index].matches(weak_token.as_ref()) {
                    removed.push(entries.remove(index));
                } else { index += 1; }
            }
            if entries.is_empty() { state.entries = None; }
            removed
        };
        drop(removed);
    }
}
