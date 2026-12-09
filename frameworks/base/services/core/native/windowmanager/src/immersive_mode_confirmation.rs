// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! DisplayPolicy-owned ImmersiveModeConfirmation constructor state.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{binder_impl::Binder, Interface, SpIBinder};
use native_framework::native_activity_thread_runtime::NativeSystemActivityThread;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_display_client::Display;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError,
    MessageOptions, TypedEventDispatcher, TypedHandler};
use std::{error::Error, io, sync::{Arc, Mutex, atomic::{AtomicBool, AtomicI64, Ordering}}};
use native_framework::native_throwable_sdk;
use native_framework::native_content_settings_client::NativeSettingsIntClient;

type AnyError = Box<dyn Error + Send + Sync>;
const DEFAULT_DISPLAY: i32 = 0;
static CONFIRMED: AtomicBool = AtomicBool::new(false);

/// Same original class fields and one process-static sConfirmed; construction
/// performs no settings read, while onSettingChanged uses this instance's Context.
#[derive(Clone)]
pub(in crate::window_manager) struct ImmersiveModeConfirmation {
    fields: Arc<Fields>,
}

// One original class allocation. Its inward H has no strong enclosing-object
// edge; every accepted Message retains these same fields through Looper recycle.
#[allow(dead_code)]
struct Fields {
    context: NativeApplicationContext,
    handler: TypedHandler<Arc<HMessage>>,
    show_delay_ms: i64,
    panic_threshold_ms: i64,
    window_token: SpIBinder,
    panic_time: AtomicI64,
    vr_mode_enabled: bool,
    can_system_bars_be_shown_by_user: bool,
    lock_task_state: i32,
    // Original constructor initializes mClingWindow=null. No admitted method
    // constructs a ClingWindowView; positive SHOW/window removal remains unpaired.
    cling_window: Mutex<Option<native_framework::native_application_abi::LocalFieldValue>>,
}

const SHOW: i32 = 1;
const HIDE: i32 = 2;

struct HMessage { what: i32, root_display_area_id: i32, fields: Arc<Fields> }
struct H;
impl TypedEventDispatcher<Arc<HMessage>> for H {
    fn dispatch(&self, message: Arc<HMessage>) {
        self.try_dispatch(message).expect("ImmersiveModeConfirmation H callback failed");
    }
    fn try_dispatch(&self, message: Arc<HMessage>) -> Result<(), CallbackFailure> {
        match message.what {
            HIDE => message.fields.handle_hide(),
            SHOW => Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                format!("ImmersiveModeConfirmation ClingWindowView SHOW for root {} is unfinished",
                    message.root_display_area_id)))),
            _ => Ok(()),
        }
    }
}

impl Fields {
    fn handle_hide(&self) -> Result<(), CallbackFailure> {
        let present = self.cling_window.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_some();
        if !present { return Ok(()); }
        Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
            "ImmersiveModeConfirmation positive WindowContext/removeView is unfinished")))
    }
}

impl ImmersiveModeConfirmation {
    /// Cancel the stale SHOW before applying the original display and setup gates.
    pub(in crate::window_manager) fn immersive_mode_changed(&self, root_display_area_id: i32,
        immersive: bool, user_setup_complete: bool, nav_bar_empty: bool) -> Result<(), CallbackFailure> {
        let fields = &self.fields;
        fields.handler.handler().remove_messages(SHOW);
        if !immersive {
            return self.post_message(HIDE, -1, 0);
        }
        if CONFIRMED.load(Ordering::Relaxed) || !user_setup_complete || fields.vr_mode_enabled
            || !fields.can_system_bars_be_shown_by_user || nav_bar_empty {
            return Ok(());
        }
        let resolver = fields.context.content_resolver().map_err(|error|
            CallbackFailure::new(io::Error::other(error)))?;
        let settings = NativeSettingsIntClient::from_resolver(resolver);
        if !native_framework::native_user_manager::is_device_in_demo_mode(&settings)?
            && fields.lock_task_state != 1 {
            self.post_message(SHOW, root_display_area_id, fields.show_delay_ms.max(0) as u64)?;
        }
        Ok(())
    }

    fn post_message(&self, what: i32, root_display_area_id: i32, delay: u64) -> Result<(), CallbackFailure> {
        let source = self.fields.context.manager_outer_reference();
        let message = Arc::new(HMessage { what, root_display_area_id, fields: self.fields.clone() });
        match self.fields.handler.send_delayed_with_source(message, delay,
            MessageOptions { what, ..MessageOptions::default() }, &source) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    /// Original panic interval across a screen-off power press and its wake press.
    pub(in crate::window_manager) fn on_power_key_down(&self, screen_on: bool, now: i64, immersive: bool,
        nav_bar_empty: bool) -> bool {
        let panic_time = self.fields.panic_time.load(Ordering::Relaxed);
        if !screen_on && now.wrapping_sub(panic_time) < self.fields.panic_threshold_ms {
            return self.fields.cling_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_none();
        }
        self.fields.panic_time.store(if screen_on && immersive && !nav_bar_empty { now } else { 0 },
            Ordering::Relaxed);
        false
    }

    /// Original process-static loadSetting. The reset precedes the provider
    /// read, and the same Throwable is caught/logged without a replacement.
    pub(in crate::window_manager) fn load_setting(_current_user: i32, settings: &NativeSettingsIntClient)
        -> Result<bool, CallbackFailure> {
        Self::load_setting_read(|| settings.policy()
            .secure_string_for_user_original("immersive_mode_confirmations", -2))
    }

    fn load_setting_read(read: impl FnOnce() -> Result<Option<String>, CallbackFailure>)
        -> Result<bool, CallbackFailure> {
        let was_confirmed = CONFIRMED.load(Ordering::Relaxed);
        CONFIRMED.store(false, Ordering::Relaxed);
        match read() {
            Ok(value) => CONFIRMED.store(value.as_deref() == Some("confirmed"), Ordering::Relaxed),
            Err(original) => {
                let readout = native_throwable_sdk::borrowed_readout(&original)
                    .ok_or_else(|| original.clone())?;
                unsafe { native_framework::native_log_output::write_exception_utf16(3, 5,
                    &"ImmersiveModeConfirmation".to_utf16_vec(),
                    &"Error loading confirmations, value=null".to_utf16_vec(),
                    readout) }.map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
            }
        }
        Ok(CONFIRMED.load(Ordering::Relaxed) != was_confirmed)
    }
    pub(in crate::window_manager) fn on_setting_changed(&self, _current_user: i32)
        -> Result<bool, CallbackFailure> {
        let changed = Self::load_setting_read(|| {
            let resolver = self.fields.context.content_resolver().map_err(|error|
                CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?;
            NativeSettingsIntClient::from_resolver(resolver)
                .secure_string_for_user("immersive_mode_confirmations", -2)
        })?;
        if changed && CONFIRMED.load(Ordering::Relaxed) {
            self.post_message(HIDE, -1, 0)?;
        }
        Ok(changed)
    }
    pub(in crate::window_manager) fn window_token(&self) -> SpIBinder { self.fields.window_token.clone() }

    /// The original release removes both pending message kinds from this instance's Handler.
    /// The constructor does not enqueue either, but retaining the operation preserves the
    /// release boundary when later immersive callbacks begin posting them.
    pub(in crate::window_manager) fn release(&self) {
        self.fields.handler.handler().remove_messages(SHOW);
        self.fields.handler.handler().remove_messages(HIDE);
    }

    /// Java's first statement calls `context.getDisplay()`, then retrieves the
    /// *same* ActivityThread's default SystemUiContext. An external display
    /// requires `uiContext.createDisplayContext(display)`; it must not borrow
    /// the default UI Context until that original Context operation is wired.
    pub(in crate::window_manager) fn new(
        context: &NativeApplicationContext,
        activity_thread: &NativeSystemActivityThread,
        ui_handler: &Handler,
        vr_mode_enabled: bool,
        can_system_bars_be_shown_by_user: bool,
        dock_enter_exit_duration_id: u32,
        panic_threshold_id: u32,
    ) -> Result<Self, AnyError> {
        // Java field initializer `mWindowToken = new Binder()` precedes the
        // constructor body's Context.getDisplay evaluation.
        let window_token = Binder::new(()).as_binder();
        let display: Display = context.get_display_no_verify()?.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "ImmersiveModeConfirmation Context.getDisplay returned null",
            )
        })?;
        let ui_context = activity_thread.system_ui_context(DEFAULT_DISPLAY)?;
        let ui_context = if display.id() == DEFAULT_DISPLAY {
            ui_context
        } else {
            return Err(io::Error::new(io::ErrorKind::Unsupported,
                "ImmersiveModeConfirmation non-default SystemUiContext.createDisplayContext is unfinished").into());
        };
        let handler = ui_handler.create_handler(false, false).typed(Arc::new(H));
        let show_delay_ms =
            i64::from(context.context_integer_classified(dock_enter_exit_duration_id)?) * 3;
        let panic_threshold_ms = i64::from(context.context_integer_classified(panic_threshold_id)?);
        Ok(Self { fields: Arc::new(Fields {
            context: ui_context,
            handler,
            show_delay_ms,
            panic_threshold_ms,
            window_token,
            panic_time: AtomicI64::new(0),
            vr_mode_enabled,
            can_system_bars_be_shown_by_user,
            lock_task_state: 0,
            cling_window: Mutex::new(None),
        }) })
    }
}
