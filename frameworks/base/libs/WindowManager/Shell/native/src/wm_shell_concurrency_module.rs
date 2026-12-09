// Copyright (C) 2021 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original WMShellConcurrencyModule provider on the selected existing Shell executor.
use crate::handler_executor::{BlockingFailure, HandlerExecutor, Runnable};
use native_application_abi::SourceBinding;
use native_choreographer_client::Choreographer;
use native_context_sdk::Context;
use native_handler_runtime::{callback_failure_from_io, CallbackFailure, Handler, HandlerThread};
use std::sync::{Arc, Mutex};
mod ids {
    include!(concat!(
        env!("OUT_DIR"),
        "/shell_concurrency_resource_ids.rs"
    ));
}

/// Original resource predicate, evaluated separately at each selected provider.
pub fn enable_shell_main_thread(context: &Context) -> Result<bool, CallbackFailure> {
    context
        .context_resources()
        .map_err(|original| original.into_callback_failure())?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .boolean(ids::CONFIG_ENABLESHELLMAINTHREAD)
        .map_err(|original| original.into_callback_failure())
}

/// Original provider accepts the prestarted SystemUI thread, or creates/starts
/// the original wmshell.main only when this actual resource enables it. False
/// returns the same SysUI Handler, not another main queue or async replacement.
pub fn provide_shell_main_handler(
    context: &Context,
    main_thread: Option<&Arc<HandlerThread>>,
    sysui_main_handler: &Handler,
) -> Result<Handler, CallbackFailure> {
    if !enable_shell_main_thread(context)? {
        return Ok(sysui_main_handler.clone());
    }
    let created;
    let thread = match main_thread {
        Some(thread) => thread.as_ref(),
        None => {
            created =
                HandlerThread::construct("wmshell.main", -4).map_err(callback_failure_from_io)?;
            created
                .start_constructed()
                .map_err(callback_failure_from_io)?;
            &created
        }
    };
    if native_build_time::is_debuggable().map_err(CallbackFailure::new)? {
        thread
            .looper_queue()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_trace_tag(1 << 5);
        thread
            .looper_queue()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_slow_log_thresholds(30, 30);
    }
    Ok(thread
        .looper_queue()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .create_handler(true, false))
}

/// Original Shell provider preserves the existing external-main executor when
/// threading is disabled; enabled uses its exact already-selected Handler.
pub fn provide_shell_main_executor(
    context: &Context,
    main_handler: &Handler,
    sysui_executor: &Arc<HandlerExecutor>,
    source: SourceBinding,
) -> Result<Arc<HandlerExecutor>, CallbackFailure> {
    if enable_shell_main_thread(context)? {
        Ok(HandlerExecutor::new(main_handler.clone(), source))
    } else {
        Ok(sysui_executor.clone())
    }
}

/// Original wmshell.anim thread/async Handler with actual debug trace/slow
/// configuration. No new background loop, source state or shutdown-on-drop.
pub fn provide_shell_animation_executor(
    source: SourceBinding,
) -> Result<Arc<HandlerExecutor>, CallbackFailure> {
    let thread = HandlerThread::construct("wmshell.anim", -4).map_err(callback_failure_from_io)?;
    thread
        .start_constructed()
        .map_err(callback_failure_from_io)?;
    if native_build_time::is_debuggable().map_err(CallbackFailure::new)? {
        thread
            .looper_queue()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_trace_tag(1 << 5);
        thread
            .looper_queue()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_slow_log_thresholds(30, 30);
    }
    let handler = thread
        .looper_queue()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .create_handler(true, false);
    Ok(HandlerExecutor::new(handler, source))
}

/// Original splash-screen provider uses the shared cached Thread Handler,
/// distinct from Handler.createAsync in the main/animation providers.
pub fn provide_splash_screen_executor(
    source: SourceBinding,
) -> Result<Arc<HandlerExecutor>, CallbackFailure> {
    let thread =
        HandlerThread::construct("wmshell.splashscreen", -10).map_err(callback_failure_from_io)?;
    thread
        .start_constructed()
        .map_err(callback_failure_from_io)?;
    Ok(HandlerExecutor::new(thread.thread_handler()?, source))
}

/// Original shared-background Handler, using its Thread's same cached object.
pub fn provide_shared_background_handler() -> Result<Handler, CallbackFailure> {
    let thread =
        HandlerThread::construct("wmshell.background", 10).map_err(callback_failure_from_io)?;
    thread
        .start_constructed()
        .map_err(callback_failure_from_io)?;
    thread.thread_handler()
}

/// Original background executor wraps only that actual provider Handler.
pub fn provide_shared_background_executor(
    handler: &Handler,
    source: SourceBinding,
) -> Arc<HandlerExecutor> {
    HandlerExecutor::new(handler.clone(), source)
}

/// Original provideShellMainChoreographer: executeBlocking creates/reads the same
/// Framework app-vsync ThreadLocal on the real Shell main queue, not the caller's queue.
/// Timeout is ignored and does not cancel the accepted Runnable. A genuine null array
/// element remains None for the original Dagger nonnull check at WMRoot construction.
pub fn provide_shell_main_choreographer(
    executor: &HandlerExecutor,
) -> Result<Option<Choreographer>, CallbackFailure> {
    let result = Arc::new(Mutex::new(None));
    let capture = result.clone();
    match executor.execute_blocking(Runnable::new(move || {
        let value = Choreographer::get_instance()?;
        let retired = capture
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(value);
        drop(retired);
        Ok(())
    })) {
        Ok(()) => {}
        Err(BlockingFailure::Original(original)) => return Err(original),
        Err(BlockingFailure::Interrupted(original)) => {
            // Same original InterruptedException retained as cause. Foreign
            // producer metadata is never synthesized from a diagnostic string.
            if let Some(cause) = native_throwable_sdk::retained_cause(&original) {
                if !cause.readout.context.is_null() {
                    return Err(native_throwable_sdk::runtime_exception_message_cause(
                        Some(
                            &"Failed to obtain main Choreographer."
                                .encode_utf16()
                                .collect::<Vec<_>>(),
                        ),
                        cause,
                    ));
                }
                if let Some(release) = cause.release {
                    unsafe {
                        release(cause.context);
                    }
                }
            }
            return Err(original);
        }
    }
    let value = result
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    Ok(value)
}
