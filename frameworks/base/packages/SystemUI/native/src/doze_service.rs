// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SystemUI's windowless DreamService, on the application main Looper.

use crate::{doze_parameters::DozeParameters, status_bar_state_controller::StatusBarStateController};
use binder::binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY};
use binder::{BinderFeatures, SpIBinder, StatusCode, WpIBinder};
use native_application_abi::SourceBinding;
use native_binder_constructor_sdk::{new_attached_rooted, BinderImplementation, TransactionMetadata};
use native_binder_death::{failure::status_to_callback_failure, proxy};
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher};
use native_throwable_sdk::{illegal_state_message, null_pointer_failure};
use std::sync::{Arc, Mutex, OnceLock, Weak};

pub(crate) const DOZE_SERVICE: &str = "com.android.systemui.doze.DozeService";
const DREAM_MANAGER: &str = "android.service.dreams.IDreamManager";
const FINISH_SELF: u32 = FIRST_CALL_TRANSACTION + 8;
const START_DOZING: u32 = FIRST_CALL_TRANSACTION + 9;
const STOP_DOZING: u32 = FIRST_CALL_TRANSACTION + 10;
const DISPLAY_OFF: i32 = 1;
const DISPLAY_DOZE_SUSPEND: i32 = 4;
const BRIGHTNESS_DEFAULT: i32 = -1;

struct Binding {
    token: SpIBinder,
}

enum Event {
    Attach { token: SpIBinder, can_doze: bool, started: SpIBinder },
    ApplyScreenState { token: SpIBinder, state: i32 },
    Detach,
    WakeUp,
}

pub(crate) struct DozeService {
    handler: Handler,
    parameters: Arc<DozeParameters>,
    status_bar: Arc<StatusBarStateController>,
    manager: OnceLock<SpIBinder>,
    binding: Mutex<Option<Binding>>,
    binder: Mutex<Option<WpIBinder>>,
}

impl DozeService {
    pub(crate) fn new(main: Handler, parameters: Arc<DozeParameters>,
        status_bar: Arc<StatusBarStateController>) -> Arc<Self> {
        Arc::new(Self {
            handler: main.create_handler(false, false), parameters, status_bar,
            manager: OnceLock::new(), binding: Mutex::new(None), binder: Mutex::new(None),
        })
    }

    pub(crate) fn on_create(&self) -> Result<(), CallbackFailure> {
        let manager = native_framework_service_manager_client::get_service_original("dreams")?
            .ok_or_else(null_pointer_failure)?;
        assert!(self.manager.set(manager).is_ok(), "DozeService created once");
        Ok(())
    }

    pub(crate) fn on_bind(self: &Arc<Self>, source: &SourceBinding)
        -> Result<SpIBinder, CallbackFailure> {
        const METHODS: &[TransactionMetadata] = &[
            TransactionMetadata { code: FIRST_CALL_TRANSACTION, method_name: "attach",
                trace_name: "AIDL::java::IDreamService::attach::server" },
            TransactionMetadata { code: FIRST_CALL_TRANSACTION + 1, method_name: "detach",
                trace_name: "AIDL::java::IDreamService::detach::server" },
            TransactionMetadata { code: FIRST_CALL_TRANSACTION + 2, method_name: "wakeUp",
                trace_name: "AIDL::java::IDreamService::wakeUp::server" },
        ];
        let mut existing = lock(&self.binder);
        if let Some(binder) = existing.as_ref().and_then(WpIBinder::promote) {
            return Ok(binder);
        }
        let application = source.rooted().ok_or_else(null_pointer_failure)?;
        let mut binder = new_attached_rooted(Endpoint(Arc::downgrade(self)),
            BinderFeatures::default(), &application, "android.service.dreams.IDreamService",
            "android.service.dreams.DreamService$DreamServiceWrapper", METHODS)?;
        *existing = Some(binder.downgrade());
        Ok(binder)
    }

    pub(crate) fn on_destroy(&self) -> Result<(), CallbackFailure> {
        self.finish()
    }

    fn post(self: &Arc<Self>, event: Event) -> Result<(), CallbackFailure> {
        let events = self.handler.typed(Arc::new(Dispatch(Arc::downgrade(self))));
        match events.send(event, MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn attach(self: &Arc<Self>, token: SpIBinder, can_doze: bool, started: SpIBinder)
        -> Result<(), CallbackFailure> {
        if !can_doze {
            return Err(illegal_state_message(Some(&"Only doze dreams can be windowless"
                .encode_utf16().collect::<Vec<_>>())));
        }
        {
            let mut binding = lock(&self.binding);
            if binding.is_some() {
                native_log_output::error(native_log_output::SYSTEM, "DozeService",
                    "attach called while the windowless dream is attached");
                return Ok(());
            }
            *binding = Some(Binding { token: token.clone() });
        }
        let initialization = (|| {
            self.status_bar.set_dozing(true)?;
            self.set_screen_state(&token, DISPLAY_OFF)?;
            // The controller releases the startup wake lock once the callback below
            // arrives. Start dozing before that callback, then defer lit AOD until the
            // main queue can apply the navigation and shade changes.
            if self.parameters.always_on() {
                self.post(Event::ApplyScreenState { token, state: DISPLAY_DOZE_SUSPEND })?;
            }
            Ok(())
        })();
        let callback = proxy::transact_with_descriptor(&started,
            &"android.os.IRemoteCallback".encode_utf16().collect::<Vec<_>>(), FIRST_CALL_TRANSACTION,
            FLAG_ONEWAY, false, |mut data| data.write(&0_i32)).map_err(status_to_callback_failure);
        initialization.and(callback.map(|_| ()))
    }

    fn set_screen_state(&self, token: &SpIBinder, state: i32) -> Result<(), CallbackFailure> {
        if lock(&self.binding).as_ref().is_some_and(|binding| binding.token == *token) {
            self.call_manager(START_DOZING, |mut data| {
                data.write(token)?;
                data.write(&state)?;
                data.write(&BRIGHTNESS_DEFAULT)
            })?;
            native_log_output::debug(native_log_output::SYSTEM, "DozeService",
                "Applied windowless dream display state");
        }
        Ok(())
    }

    fn finish(&self) -> Result<(), CallbackFailure> {
        let binding = lock(&self.binding).take();
        let Some(binding) = binding else { return Ok(()); };
        let ui = self.status_bar.set_dozing(false);
        let stop = self.call_manager(STOP_DOZING, |mut data| data.write(&binding.token));
        let finish = self.call_manager(FINISH_SELF, |mut data| {
            data.write(&binding.token)?;
            data.write(&true)
        });
        ui.and(stop).and(finish)
    }

    fn call_manager(&self, transaction: u32,
        write: impl FnOnce(BorrowedParcel<'_>) -> Result<(), StatusCode>) -> Result<(), CallbackFailure> {
        let manager = self.manager.get().ok_or_else(null_pointer_failure)?;
        let descriptor = DREAM_MANAGER.encode_utf16().collect::<Vec<_>>();
        let result = (|| {
            let reply = proxy::transact_with_descriptor(manager, &descriptor, transaction, 0, true, write)?;
            let parcel = reply.parcel.ok_or_else(|| binder::Status::from(StatusCode::UNEXPECTED_NULL))?;
            proxy::read_exception(parcel.borrowed_ref())
        })();
        match result {
            Ok(()) => Ok(()),
            Err(status) if native_binder_death::is_remote_aidl_exception_status(&status) => Ok(()),
            Err(status) => Err(status_to_callback_failure(status)),
        }
    }
}

struct Dispatch(Weak<DozeService>);
impl TypedEventDispatcher<Event> for Dispatch {
    fn dispatch(&self, event: Event) {
        self.try_dispatch(event).expect("DozeService main dispatch");
    }

    fn try_dispatch(&self, event: Event) -> Result<(), CallbackFailure> {
        let Some(owner) = self.0.upgrade() else { return Ok(()); };
        match event {
            Event::Attach { token, can_doze, started } => owner.attach(token, can_doze, started),
            Event::ApplyScreenState { token, state } => owner.set_screen_state(&token, state),
            Event::Detach | Event::WakeUp => owner.finish(),
        }
    }
}

struct Endpoint(Weak<DozeService>);
impl BinderImplementation for Endpoint {
    fn on_transact(&self, code: u32, data: &BorrowedParcel<'_>, _: &mut BorrowedParcel<'_>)
        -> Result<Result<(), StatusCode>, CallbackFailure> {
        let read_failure = |error: StatusCode| status_to_callback_failure(error.into());
        let event = match code.checked_sub(FIRST_CALL_TRANSACTION) {
            Some(0) => {
                let token = data.read().map_err(read_failure)?;
                let can_doze = data.read().map_err(read_failure)?;
                let _preview: bool = data.read().map_err(read_failure)?;
                let started = data.read().map_err(read_failure)?;
                Event::Attach { token, can_doze, started }
            }
            Some(1) => Event::Detach,
            Some(2) => Event::WakeUp,
            _ => return Ok(Err(StatusCode::UNKNOWN_TRANSACTION)),
        };
        native_binder_failure_sdk::enforce_no_data_avail(data)?;
        if let Some(owner) = self.0.upgrade() {
            owner.post(event)?;
        }
        Ok(Ok(()))
    }
}

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|error| error.into_inner())
}
