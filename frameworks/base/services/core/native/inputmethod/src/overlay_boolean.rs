// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original per-user OverlayableSystemBooleanResourceWrapper. This is not a resource
//! cache: every refresh queries the same Context's PM/ApplicationInfo and current Resources.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::input_method::{boundary, resource_failure};
#[cfg(target_os = "android")]
use native_framework::{native_context_impl, native_activity_thread_runtime,
    native_handler_runtime, native_intent, native_log_output, native_log_wtf};
use native_context_impl::NativeApplicationContext;
use native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeBroadcastReceiver, NativeBroadcastReceiverObject, NativeBroadcastReceiverBinding,
    ReceiverCallbackError, ReceiverRegistrationSpec};
use native_handler_runtime::{CallbackFailure, Handler};
use native_throwable_text_abi::CatchMembership;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};

const TAG: &str = "OverlayableSystemBooleanResourceWrapper";
pub(super) type Change = dyn Fn(&Arc<OverlayBoolean>) -> Result<(), CallbackFailure> + Send + Sync;

pub(super) struct OverlayBoolean {
    user: i32,
    value: AtomicBool,
    cleaner: Mutex<Option<(NativeApplicationContext, NativeBroadcastReceiverBinding)>>,
}
impl OverlayBoolean {
    pub(super) fn create(context: NativeApplicationContext, id: u32,
        handler: &Handler, callback: Arc<Change>) -> Result<Arc<Self>, CallbackFailure> {
        let value = evaluate(&context, id)?;
        let object = Arc::new(Self { user: context.registration_user_id(),
            value: AtomicBool::new(value), cleaner: Mutex::new(None) });
        let mut filter = native_intent::IntentFilter::default();
        filter.add_action("android.intent.action.OVERLAY_CHANGED");
        filter.add_data_scheme("package");
        filter.scheme_specific_parts.push(native_intent::DataPattern {
            kind: native_intent::PatternKind::Literal, value: "android".into() });
        // The escaped callback owns the actual object, including registration accepted before
        // a failed second evaluation. The cleaner alone uses a same-allocation inward receiver
        // binding: forgetting LoadedApk/Args can retire this graph without an owner self-ring.
        let receiver = NativeBroadcastReceiverObject::new_with_class(
            "com.android.server.inputmethod.OverlayableSystemBooleanResourceWrapper$1",
            Box::new(OverlayReceiver { object: object.clone(),
                context: context.clone(), id, callback }));
        let registered = native_activity_thread_runtime::platform_receiver_in_context(
            &context, &receiver, Some(handler))?;
        let _ = registered.register_filter(ReceiverRegistrationSpec {
            filter, package_name: context.package_name(),
            feature_id: context.attribution_tag().map(str::to_owned),
            receiver_id: Some(format!("{}@{}", receiver.class_name().expect("resident class"),
                receiver.identity_hash_code())), required_permission: None,
            user_id: context.registration_user_id(), flags: 4,
        }).map_err(|error| error.into_callback_failure())?;
        // Original cleaner publication follows register. If the second evaluation fails,
        // the accepted registration is not rolled back or unregistered by Rust Drop.
        *object.cleaner.lock().unwrap_or_else(|e| e.into_inner()) = Some((context.clone(),
            receiver.resident_binding().expect("original resident overlay receiver")));
        object.value.store(evaluate(&context, id)?, Ordering::SeqCst);
        Ok(object)
    }
    // Original non-startup consumer is not selected by this registration/selection prefix.
    #[allow(dead_code)]
    pub(super) fn get(&self) -> bool { self.value.load(Ordering::SeqCst) }
    pub(super) fn user_id(&self) -> i32 { self.user }
    pub(super) fn close(&self) -> Result<(), CallbackFailure> {
        // getAndSet(null) commits before unregister; no data guard spans the IPC/release.
        let cleaner = self.cleaner.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some((context, binding)) = cleaner {
            let receiver = binding.rooted().ok_or_else(|| match binding.class_name() {
                // The forgotten dispatcher no longer owns the callback, but this inward
                // binding preserves the original object's class and hash. No new callback
                // or identity is constructed to report LoadedApk's not-registered error.
                Some(class) => native_throwable_sdk::illegal_argument_message(Some(
                    &format!("Receiver not registered: {class}@{:x}",
                        binding.identity_hash_code() as u32).to_utf16_vec())),
                None => boundary("Unregistered overlay receiver's actual class metadata is unavailable"),
            })?;
            native_activity_thread_runtime::platform_unregister_receiver(&context, &receiver)?;
        }
        Ok(())
    }
}
struct OverlayReceiver {
    object: Arc<OverlayBoolean>,
    context: NativeApplicationContext,
    id: u32,
    callback: Arc<Change>,
}
impl NativeBroadcastReceiver for OverlayReceiver {
    fn on_receive(&mut self, _: &BroadcastDelivery, _: &mut BroadcastPendingResult)
        -> Result<(), ReceiverCallbackError> {
        let object = self.object.clone();
        let next = evaluate(&self.context, self.id).map_err(ReceiverCallbackError::Original)?;
        if object.value.swap(next, Ordering::SeqCst) != next {
            (self.callback)(&object).map_err(ReceiverCallbackError::Original)?;
        }
        Ok(())
    }
}
fn evaluate(context: &NativeApplicationContext, id: u32) -> Result<bool, CallbackFailure> {
    let result = (|| {
        let manager = context.package_manager().map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        manager.resources_for_application("android")?.boolean_classified(id).map_err(resource_failure)
    })();
    match result {
        Ok(value) => Ok(value),
        Err(error) if native_throwable_sdk::has_catch_membership(&error, CatchMembership::NameNotFound) => {
            let readout = native_throwable_sdk::borrowed_readout(&error)
                .ok_or_else(|| boundary("Overlay resource NameNotFound readout is unavailable"))?;
            unsafe { native_log_output::write_exception_utf16(native_log_output::SYSTEM, 6,
                &TAG.to_utf16_vec(),
                &"getResourcesForApplication(\"android\") failed".to_utf16_vec(),
                readout) }.map_err(|code| native_log_wtf::LogPrintFailure::from(code).into_callback_failure())?;
            Ok(false)
        }
        Err(error) => Err(error),
    }
}
