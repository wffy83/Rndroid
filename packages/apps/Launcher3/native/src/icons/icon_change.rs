// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IconProvider.IconChangeReceiver, shared by the base provider and
//! its real Launcher subclass. Only the original virtual provider projection
//! differs; registration, callbacks, errors and explicit close use one body.
use super::IconProvider;
use super::super::launcher_icon_provider::LauncherIconProvider;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_context_sdk::{Context,BroadcastDelivery,BroadcastPendingResult,IntentFilter,
    NativeBroadcastReceiver,NativeBroadcastReceiverObject,ReceiverCallbackError,ReceiverRegistrationSpec};
use std::{ffi::c_void,sync::{Arc,Mutex,Weak}};

pub trait IconChangeListener: Send + Sync {
    /// Actual enclosing observer/AppState, acquired only when the original
    /// receiver escapes into its real registered dispatcher/queued delivery.
    fn original_root(&self) -> Result<Reference, CallbackFailure>;
    fn on_app_icon_changed(&self, package: &[u16], user: i32) -> Result<(), CallbackFailure>;
    fn on_system_icon_state_changed(&self, state: &[u16]) -> Result<(), CallbackFailure>;
}

enum Provider { Base(Arc<IconProvider>), Launcher(Arc<LauncherIconProvider>) }
enum WeakProvider { Base(Weak<IconProvider>), Launcher(Weak<LauncherIconProvider>) }
impl Provider {
    fn base(&self)->&IconProvider{match self{Self::Base(value)=>value,Self::Launcher(value)=>value.base()}}
    fn get_system_icon_state(&self)->Result<Vec<u16>,CallbackFailure>{match self{
        Self::Base(value)=>value.get_system_icon_state(),Self::Launcher(value)=>value.get_system_icon_state()}}
    fn downgrade(&self)->WeakProvider{match self{Self::Base(value)=>WeakProvider::Base(Arc::downgrade(value)),
        Self::Launcher(value)=>WeakProvider::Launcher(Arc::downgrade(value))}}
}
impl WeakProvider {
    fn upgrade(&self)->Option<Provider>{match self{Self::Base(value)=>value.upgrade().map(Provider::Base),
        Self::Launcher(value)=>value.upgrade().map(Provider::Launcher)}}
}
pub(super) fn register_base(provider:&Arc<IconProvider>,listener:Arc<dyn IconChangeListener>,
    handler:&native_handler_runtime::Handler)->Result<IconChangeRegistration,CallbackFailure>{
    register(Provider::Base(provider.clone()),listener,handler)
}
pub(crate) fn register_launcher(provider:&Arc<LauncherIconProvider>,listener:Arc<dyn IconChangeListener>,
    handler:&native_handler_runtime::Handler)->Result<IconChangeRegistration,CallbackFailure>{
    register(Provider::Launcher(provider.clone()),listener,handler)
}
fn register(provider: Provider, listener: Arc<dyn IconChangeListener>,
    handler: &native_handler_runtime::Handler) -> Result<IconChangeRegistration, CallbackFailure> {
        let receiver = Arc::new_cyclic(|same| IconChangeReceiver {
            provider: provider.downgrade(), listener, state: Mutex::new(Vec::new()),
            object: NativeBroadcastReceiverObject::new_with_source(
                "com.android.launcher3.icons.IconProvider$IconChangeReceiver",
                Box::new(ReceiverDispatch(same.clone())), Some(provider.base().context().source_binding().reference())),
        });
        // Original mCallback assignment precedes this virtual getSystemIconState.
        let state = provider.get_system_icon_state()?;
        *receiver.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = state;
        receiver.object.bind_source_binding(provider.base().context().source_binding())?;
        let application = provider.base().context().rooted()?;
        let context = Context::from(&application);
        let mut filter = IntentFilter::default();
        filter.add_action("android.intent.action.OVERLAY_CHANGED");
        filter.add_data_scheme("package");
        filter.add_literal_scheme_specific_part("android");
        let _sticky = context.register_receiver(&receiver.object,
            ReceiverRegistrationSpec { filter, flags: 0, required_permission: None }, Some(handler))
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        if provider.base().calendar_component().is_some() || provider.base().clock_component().is_some() {
            let mut filter = IntentFilter::default();
            filter.add_action("android.intent.action.TIMEZONE_CHANGED");
            if provider.base().calendar_component().is_some() {
                filter.add_action("android.intent.action.TIME_SET");
                filter.add_action("android.intent.action.DATE_CHANGED");
        }
            let _sticky = context.register_receiver(&receiver.object,
                ReceiverRegistrationSpec { filter, flags: 0, required_permission: None }, Some(handler))
                .map_err(native_context_sdk::Error::into_callback_failure)?;
        }
        // A failed second registration does not unregister the first. Its
        // resident external receiver root retains this exact original prefix.
        Ok(IconChangeRegistration(receiver))
    }

struct IconChangeReceiver {
    provider: WeakProvider,
    listener: Arc<dyn IconChangeListener>,
    state: Mutex<Vec<u16>>,
    object: NativeBroadcastReceiverObject,
}
/// Original explicit SafeCloseable; dropping it does not invent unregister.
pub struct IconChangeRegistration(Arc<IconChangeReceiver>);
impl IconChangeRegistration {
    pub fn close(&self) -> Result<(), CallbackFailure> {
        let provider = self.0.provider.upgrade().ok_or_else(|| CallbackFailure::new(UnpairedIconProviderRoot))?;
        let application = provider.base().context().rooted()?;
        Context::from(&application).unregister_receiver(&self.0.object)
            .map_err(native_context_sdk::Error::into_callback_failure)
    }
}
struct ReceiverDispatch(Weak<IconChangeReceiver>);
struct PublishedReceiver {
    receiver: Arc<IconChangeReceiver>,
    provider: Provider,
    // LAST: the observer/AppState outlives every member destructor above. Frame
    // separately owns the code lease past this APP release callback's RETURN.
    listener_root: Reference,
}
impl NativeBroadcastReceiver for ReceiverDispatch {
    fn outward_reference(&self) -> Result<Option<Reference>, CallbackFailure> {
        let receiver = self.0.upgrade().ok_or_else(|| CallbackFailure::new(UnpairedIconProviderRoot))?;
        let provider = receiver.provider.upgrade().ok_or_else(|| CallbackFailure::new(UnpairedIconProviderRoot))?;
        let listener_root = receiver.listener.original_root()?;
        let publication = Arc::new(PublishedReceiver { receiver, provider, listener_root });
        // API: C:android.content.BroadcastReceiver#<init>()
        unsafe extern "C" fn retain(data: *const c_void) {
            unsafe { Arc::increment_strong_count(data.cast::<PublishedReceiver>()) };
        }
        // API: C:android.content.BroadcastReceiver#<init>()
        unsafe extern "C" fn release(data: *const c_void) {
            drop(unsafe { Arc::from_raw(data.cast::<PublishedReceiver>()) });
        }
        Ok(Some(unsafe { Reference::from_raw_parts(Arc::into_raw(publication).cast(), retain, release) }))
    }
    fn on_receive(&self, _: &NativeBroadcastReceiverObject, delivery: &BroadcastDelivery,
        _: &mut BroadcastPendingResult, _: &Reference) -> Result<(), ReceiverCallbackError> {
        let receiver = self.0.upgrade().ok_or_else(|| ReceiverCallbackError::Original(
            CallbackFailure::new(UnpairedIconProviderRoot)))?;
        receiver.receive(delivery).map_err(ReceiverCallbackError::Original)
    }
}
impl IconChangeReceiver {
    fn receive(&self, delivery: &BroadcastDelivery) -> Result<(), CallbackFailure> {
        let provider = self.provider.upgrade().ok_or_else(|| CallbackFailure::new(UnpairedIconProviderRoot))?;
        let action = delivery.intent.action.as_deref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if action == "android.intent.action.TIMEZONE_CHANGED" {
            if let Some(clock) = provider.base().clock_component() {
                self.listener.on_app_icon_changed(&clock.package_name()?, native_process_priority_client::my_user_handle())?;
            }
        }
        if matches!(action, "android.intent.action.TIMEZONE_CHANGED" | "android.intent.action.DATE_CHANGED"
            | "android.intent.action.TIME_SET") {
            if let Some(calendar) = provider.base().calendar_component() {
                // Registered only with the original saved Application Context;
                // ReceiverDispatcher invokes onReceive with that SAME Context.
                let application = provider.base().context().rooted()?;
                let manager = Context::from(&application).user_manager()
                    .map_err(native_context_sdk::Error::into_callback_failure)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                for user in manager.user_profile_objects()? {
                    self.listener.on_app_icon_changed(&calendar.package_name()?, user.identifier()?)?;
                }
            }
        } else if action == "android.intent.action.OVERLAY_CHANGED" {
            let state = provider.get_system_icon_state()?;
            let changed = {
                let mut current = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if *current == state { false } else { *current = state.clone(); true }
            };
            if changed { self.listener.on_system_icon_state_changed(&state)?; }
        }
        Ok(())
    }
}
#[derive(Debug)]
struct UnpairedIconProviderRoot;
impl std::fmt::Display for UnpairedIconProviderRoot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("original icon-change registration/delivery lost its enclosing provider root")
    }
}
impl std::error::Error for UnpairedIconProviderRoot {}
