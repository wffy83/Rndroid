// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original VibratorWrapper cold constructor and its registered observer.
//! The observer, not the class cache, keeps a partially constructed `this`
//! alive after registration if a following original capability query fails.
use native_application_client::InwardApplicationContext;
use native_context_sdk::{ContentObserverChange,ContentResolver,ContentUri,Context,NativeContentObserverTransport};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc,atomic::{AtomicBool,AtomicI64,Ordering}};

pub struct VibratorWrapper{
    context:InwardApplicationContext,
    _vibrator:native_vibrator_reference::VibratorReference,
    _has_vibrator:bool,
    haptic_feedback_enabled:AtomicBool,
    _last_drag_time:AtomicI64,
    // Java's genuine zero/null field prefix, before the premium branch assigns
    // final effects. Playback/Composition are not represented by APP effects.
    threshold_until_next_drag_call_millis:i32,
}
struct Published{value:Arc<VibratorWrapper>,resolver:ContentResolver,_application:native_application_abi::Reference}
impl VibratorWrapper{
    pub fn new(context:InwardApplicationContext)->Result<Arc<Self>,CallbackFailure>{
        let application=context.rooted()?;
        let vibrator=Context::from(&application).vibrator()?;
        let has_vibrator=vibrator.has_vibrator()?;
        let value=Arc::new(Self{context:context.clone(),_vibrator:vibrator,_has_vibrator:has_vibrator,
            haptic_feedback_enabled:AtomicBool::new(false),_last_drag_time:AtomicI64::new(0),
            threshold_until_next_drag_call_millis:0});
        if has_vibrator{
            let resolver=Context::from(&application).content_resolver()
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            value.update_haptic_feedback_enabled(&resolver)?;
            // MAIN_EXECUTOR.getHandler is evaluated only on this branch,
            // after the original initial Settings read, before new observer.
            let handler=crate::image::class_fields()?.executors(&context)?.main.handler().clone();
            let captured=value.clone();let captured_resolver=resolver.clone();
            let observer=NativeContentObserverTransport::new_fallible_handler_rooted(handler,Arc::new(move||{
                let application=captured.context.rooted()?.application_reference();
                let published=Published{value:captured.clone(),resolver:captured_resolver.clone(),_application:application};
                Ok(Arc::new(move|_change:ContentObserverChange|{
                    published.value.update_haptic_feedback_enabled(&published.resolver)
                }))
            }),context.source_binding().reference()).map_err(native_context_sdk::Error::into_callback_failure)?;
            let uri=ContentUri::from_uri(&native_settings_app_sdk::haptic_feedback_setting_uri())
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            resolver.register_content_observer(&uri,false,observer)
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            // The original observer is a local, not a Wrapper member. Its
            // accepted registration owns it; no constructor-failure undo.
        }
        if crate::utilities::Utilities::get()?.atleast_s
            &&value._vibrator.are_all_primitives_supported(Some(&[8]))?{
            return Err(crate::boundary("VibratorWrapper premium LOW_TICK Composition is not paired"));
        }
        Ok(value)
    }
    fn update_haptic_feedback_enabled(&self,resolver:&ContentResolver)->Result<(),CallbackFailure>{
        let enabled=native_settings_app_sdk::system_int(&resolver.resolver_client(),"haptic_feedback_enabled",0)?==1;
        self.haptic_feedback_enabled.store(enabled,Ordering::Relaxed);Ok(())
    }
    pub fn get(context:&InwardApplicationContext)->Result<Arc<Self>,CallbackFailure>{
        crate::image::class_fields()?.vibrator_wrapper(context)
    }
}
