// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! KeyguardPINView and the credential-input lifecycle of its original controller.

use crate::{
    concurrency::executor_impl::{ExecutionToken, ExecutorImpl, Runnable},
    keyguard_pin_layout::{BUTTON_CLASS, DIGIT_CLASS},
    keyguard_security_model::SecurityMode,
    keyguard_update_monitor::{KeyguardUsers, UserSession},
    lock_pattern_checker::{self, CredentialCheckTask, OnCheckCallback},
    resources as ids,
};
use native_application_abi::SourceBinding;
use native_canvas_sdk::Canvas;
use native_graphics_paint_client::Paint;
use native_handler_runtime::{elapsed_realtime_millis, CallbackFailure, ObjectToken};
use native_key_event_client::BorrowedKeyEvent;
use native_linear_layout_client::LinearLayout;
use native_lock_pattern_utils_constructor::{CredentialCheck, LockPatternUtils};
use native_system_resources_client::{ResourceReadError, XmlParserSdkView};
use native_text_view_client::TextView;
use native_throwable_sdk::{class_cast_message, null_pointer_failure};
use native_view_client::{
    ClickAction, ClickListener, LongClickAction, LongClickListener, ScopedViewResult,
    ConstructorContext, MainLocalValue, MainValueFactory, OwnedView, View, ViewCallback, ViewCallbacks, ViewClass,
    ViewMember, ViewOverrides, ViewResult,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, Weak},
};
use zeroize::{Zeroize, Zeroizing};

pub(crate) const NAME: &str = "com.android.keyguard.KeyguardPINView";
pub(crate) const PASSWORD_ENTRY: &str = "com.android.keyguard.PasswordTextView";
pub(crate) const MESSAGE_AREA: &str = "com.android.keyguard.BouncerKeyguardMessageArea";
const MINIMUM_PASSWORD_LENGTH_BEFORE_REPORT: usize = 3;
const KEYS: [u32; 10] = [
    ids::PIN_KEY_0,
    ids::PIN_KEY_1,
    ids::PIN_KEY_2,
    ids::PIN_KEY_3,
    ids::PIN_KEY_4,
    ids::PIN_KEY_5,
    ids::PIN_KEY_6,
    ids::PIN_KEY_7,
    ids::PIN_KEY_8,
    ids::PIN_KEY_9,
];

type Result<T = ()> = std::result::Result<T, CallbackFailure>;

/// KeyguardSecurityCallback and user-activity/latency notifications on MAIN.
pub(crate) trait PinViewEffects: Send + Sync {
    /// The original security container checks trust, biometric and device-admin
    /// requirements before it can finish without a new credential.
    fn try_dismiss_without_credential(&self, session: UserSession, mode: SecurityMode) -> Result<bool>;
    fn on_user_input(&self) -> Result;
    /// Optional latency notification. An early match never authorizes dismissal.
    fn on_early_match(&self) -> Result { Ok(()) }
    fn report_unlock_attempt(&self, user: i32, matched: bool, timeout_ms: i32) -> Result;
    fn dismiss(&self, session: UserSession) -> Result<bool>;
}

pub(crate) struct PinView {
    controller: RefCell<Weak<PinViewController>>,
}

struct PasswordEntry {
    dots: Cell<usize>,
    paint: RefCell<Paint>,
}

static ENTRY_CLASS: ViewClass<PasswordEntry> = ViewClass::new();
static PIN_CLASS: ViewClass<PinView> = ViewClass::new();

pub(crate) fn construct_entry(context: &ConstructorContext, attrs: &XmlParserSdkView) -> Result<ViewResult> {
    let mut paint = Paint::new(1)?;
    paint.set_color(0xffffffff);
    let fields = PasswordEntry { dots: Cell::new(0), paint: RefCell::new(paint) };
    let declaration = ENTRY_CLASS.declare::<EntryCallbacks>(fields, PASSWORD_ENTRY).with_overlapping_rendering(false);
    let view = View::new_subclass(context, Some(attrs), &PASSWORD_ENTRY.encode_utf16().collect::<Vec<_>>(), declaration)?;
    view.view().set_focusable(true)?;
    view.view().set_focusable_in_touch_mode(true)?;
    Ok(view)
}

fn set_entry_dots(entry: &OwnedView<PasswordEntry>, count: usize) -> Result {
    entry.fields().dots.set(count);
    entry.view().invalidate()
}

/// The original PIN view remains a child of the Bouncer's actual window.
pub(crate) fn construct(context: &ConstructorContext, attrs: &XmlParserSdkView) -> Result<ViewResult> {
    let fields = PinView { controller: RefCell::new(Weak::new()) };
    let declaration = PIN_CLASS.declare::<PinCallbacks>(fields, NAME);
    LinearLayout::new_subclass(context, Some(attrs), &NAME.encode_utf16().collect::<Vec<_>>(), declaration)
}

pub(crate) fn admit(view: ViewResult) -> Result<OwnedView<PinView>> {
    PIN_CLASS.own(view)?.ok_or_else(|| class_cast_message(None))
}

#[derive(Clone, Copy)]
enum Action {
    Digit(u8),
    Delete,
    Clear,
    Submit,
}

struct Click {
    owner: Weak<PinViewController>,
    action: Action,
}

enum InputState {
    Detached,
    Entering(Zeroizing<Vec<u8>>),
    Checking(ObjectToken, Option<CredentialCheckTask>),
    Locked(ObjectToken, Weak<ExecutionToken>),
    Dismissing(ObjectToken),
}

struct Fields {
    root: ViewMember<PinView>,
    entry: ViewMember<PasswordEntry>,
    message: ViewMember<()>,
    buttons: Vec<(ViewMember<()>, Action)>,
    state: RefCell<InputState>,
    session: UserSession,
    interactable: Cell<bool>,
}

impl Fields {
    fn text(&self, id: u32) -> Result {
        let text = self.root.acquire_on_owner()?.view()
            .resources()?
            .ok_or_else(null_pointer_failure)?
            .text(id)
            .map_err(ResourceReadError::into_callback_failure)?;
        TextView::set_text(self.message.acquire_on_owner()?.view(), Some(&text))
    }

    fn render_entry(&self, count: usize) -> Result {
        // The entered credential lives only in the controller and LockPatternChecker.
        // The original entry view receives the visible password mask, never the digits.
        set_entry_dots(&self.entry.acquire_on_owner()?, count)
    }

    fn enable_input(&self, enabled: bool) -> Result {
        self.entry.acquire_on_owner()?.view().set_enabled(enabled)?;
        for (view, _) in &self.buttons {
            view.acquire_on_owner()?.view().set_enabled(enabled)?;
        }
        if enabled {
            let entry = self.entry.acquire_on_owner()?;
            entry.view().clear_focus()?;
            entry.view().request_focus()?;
        }
        Ok(())
    }

    fn retire_input(&self) -> Result {
        let retired = self.state.replace(InputState::Detached);
        if let InputState::Locked(_, token) = retired {
            if let Some(token) = token.upgrade() {
                token.run()?;
            }
        }
        // Dropping Entering wipes its PIN. Dropping Checking cancels its task.
        Ok(())
    }
}

/// MAIN controller for one actual PIN child. Listener and task callbacks hold
/// a weak edge and cannot prolong the Bouncer window or restore a stale input.
pub(crate) struct PinViewController {
    same: Weak<Self>,
    fields: MainLocalValue<Fields>,
    source: SourceBinding,
    executor: Arc<ExecutorImpl>,
    users: Arc<KeyguardUsers>,
    utils: Arc<LockPatternUtils>,
    effects: Arc<dyn PinViewEffects>,
}

impl PinViewController {
    /// Binds the original PIN view after checking its MAIN declaration.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn attach(
        view: &OwnedView<PinView>,
        values: MainValueFactory,
        source: SourceBinding,
        executor: Arc<ExecutorImpl>,
        users: Arc<KeyguardUsers>,
        session: UserSession,
        utils: Arc<LockPatternUtils>,
        effects: Arc<dyn PinViewEffects>,
    ) -> Result<Arc<Self>> {
        let find = |id: u32| view.view().find_view_by_id(id as i32)?.ok_or_else(null_pointer_failure);
        let member = |class: &'static ViewClass<()>, id| {
            Ok::<_, CallbackFailure>(class.own(find(id)?)?.ok_or_else(|| class_cast_message(None))?.member())
        };
        let mut buttons = Vec::with_capacity(12);
        for (digit, id) in KEYS.into_iter().enumerate() {
            buttons.push((member(&DIGIT_CLASS, id)?, Action::Digit(digit as u8)));
        }
        buttons.push((member(&BUTTON_CLASS, ids::PIN_DELETE)?, Action::Delete));
        buttons.push((member(&BUTTON_CLASS, ids::PIN_ENTER)?, Action::Submit));
        let fields = Rc::new(Fields {
            root: view.member(),
            entry: ENTRY_CLASS.own(find(ids::PIN_ENTRY)?)?
                .ok_or_else(|| class_cast_message(None))?.member(),
            message: member(&crate::declared_views::PIN_MESSAGE_CLASS, ids::PIN_MESSAGE_AREA)?,
            buttons,
            state: RefCell::new(InputState::Detached),
            session,
            interactable: Cell::new(false),
        });
        let fields = values.create_typed(fields)?;
        let owner = Arc::new_cyclic(|same| Self {
            same: same.clone(),
            fields,
            source,
            executor,
            users,
            utils,
            effects,
        });
        view.fields().controller.replace(owner.same.clone());
        let installed = owner.fields.with(|fields| {
            for (button, action) in &fields.buttons {
                let receiver = Rc::new(Click {
                    owner: owner.same.clone(),
                    action: *action,
                });
                let click = ClickListener::new(receiver.clone());
                let button = button.acquire_on_owner()?;
                button.view().set_click_listener(Some(&click))?;
                if matches!(action, Action::Delete) {
                    let hold = LongClickListener::new(receiver, None);
                    button.view().set_long_click_listener(Some(&hold))?;
                }
            }
            Ok(())
        });
        if let Err(failure) = installed {
            if let Err(cleanup) = owner.detach() {
                native_log_output::warning_record(
                    native_log_output::MAIN,
                    "KeyguardPinViewController",
                    &format!("PIN listener cleanup failed: {cleanup}"),
                );
            }
            return Err(failure);
        }
        Ok(owner)
    }

    pub(crate) fn reset(&self) -> Result {
        self.fields.with(|fields| self.reset_fields(fields))
    }

    pub(crate) fn set_interactable(&self, interactable: bool) -> Result {
        self.fields.with(|fields| {
            let interactable = interactable && self.users.for_authentication() == Some(fields.session);
            if fields.interactable.replace(interactable) != interactable {
                let entering = matches!(&*fields.state.borrow(), InputState::Entering(_));
                fields.enable_input(interactable && entering)?;
            }
            Ok(())
        })
    }

    pub(crate) fn is_dismissing(&self) -> Result<bool> {
        self.fields.with(|fields| Ok(matches!(&*fields.state.borrow(), InputState::Dismissing(_))))
    }

    fn reset_fields(&self, fields: &Fields) -> Result {
        fields.retire_input()?;
        if self.users.for_authentication() != Some(fields.session) {
            fields.interactable.set(false);
            return fields.render_entry(0).and(fields.enable_input(false));
        }
        let deadline = self.utils.lockout_attempt_deadline(fields.session.user);
        if deadline > elapsed_realtime_millis() as i64 {
            self.lockout(fields, deadline)
        } else {
            self.start_entry(fields, ids::KEYGUARD_ENTER_YOUR_PIN)
        }
    }

    fn start_entry(&self, fields: &Fields, text: u32) -> Result {
        fields
            .state
            .replace(InputState::Entering(Zeroizing::new(Vec::with_capacity(16))));
        fields.render_entry(0)?;
        fields.text(text)?;
        fields.enable_input(fields.interactable.get())
    }

    pub(crate) fn detach(&self) -> Result {
        self.fields.with(|fields| {
            fields.interactable.set(false);
            let retired = fields.retire_input();
            let mut result = fields.root.acquire_on_owner().map(|view| {
                view.fields().controller.replace(Weak::new());
            });
            for (button, action) in &fields.buttons {
                let removed = button.acquire_on_owner().and_then(|button| {
                    let view = button.view();
                    let click = view.set_click_listener(None);
                    if matches!(action, Action::Delete) {
                        click.and(view.set_long_click_listener(None))
                    } else {
                        click
                    }
                });
                result = result.and(removed);
            }
            retired
                .and(result)
                .and(fields.render_entry(0))
                .and(fields.enable_input(false))
        })
    }

    fn input(&self, action: Action) -> Result {
        self.fields.with(|fields| {
            if !fields.interactable.get() {
                return Ok(());
            }
            if self.users.for_authentication() != Some(fields.session) {
                return self.reset_fields(fields);
            }
            if !matches!(&*fields.state.borrow(), InputState::Entering(_)) {
                return Ok(());
            }
            if matches!(action, Action::Submit) {
                return self.submit(fields);
            }
            let count = {
                let mut state = fields.state.borrow_mut();
                let InputState::Entering(pin) = &mut *state else {
                    return Ok(());
                };
                match action {
                    Action::Digit(digit) => {
                        if pin.len() == pin.capacity() {
                            // A realloc must not release a plaintext copy of the entered PIN.
                            let mut grown = Zeroizing::new(Vec::with_capacity(pin.len().saturating_mul(2).max(16)));
                            grown.extend_from_slice(pin);
                            *pin = grown;
                        }
                        pin.push(b'0' + digit);
                    }
                    Action::Delete => {
                        if let Some(last) = pin.last_mut() {
                            last.zeroize();
                            pin.pop();
                        }
                    }
                    Action::Clear => pin.zeroize(),
                    Action::Submit => unreachable!("submit handled before editing"),
                }
                pin.len()
            };
            self.effects.on_user_input()?;
            TextView::set_text(fields.message.acquire_on_owner()?.view(), Some(&[]))?;
            fields.render_entry(count)
        })
    }

    fn submit(&self, fields: &Fields) -> Result {
        let key = ObjectToken::new();
        let InputState::Entering(pin) = fields.state.replace(InputState::Checking(key, None)) else {
            unreachable!("PIN submit starts from an entered credential")
        };
        if pin.len() <= MINIMUM_PASSWORD_LENGTH_BEFORE_REPORT {
            drop(pin);
            return self.start_entry(fields, ids::KG_WRONG_PIN);
        }
        fields.enable_input(false)?;
        fields.render_entry(0)?;
        let callback = Arc::new(CheckCallback {
            owner: self.same.clone(),
            key,
        });
        let result = lock_pattern_checker::check_credential(
            self.utils.clone(),
            self.source.clone(),
            SecurityMode::Pin,
            fields.session.user,
            pin,
            callback,
        );
        match result {
            Ok(task) => {
                let mut state = fields.state.borrow_mut();
                if let InputState::Checking(current, slot) = &mut *state {
                    if *current == key {
                        *slot = Some(task);
                    }
                }
                Ok(())
            }
            Err(failure) => {
                if let Err(cleanup) = self.start_entry(fields, ids::KEYGUARD_ENTER_YOUR_PIN) {
                    native_log_output::warning_record(
                        native_log_output::MAIN,
                        "KeyguardPinViewController",
                        &format!("Could not restore PIN input: {cleanup}"),
                    );
                }
                Err(failure)
            }
        }
    }

    fn lockout(&self, fields: &Fields, deadline: i64) -> Result {
        fields.render_entry(0)?;
        fields.enable_input(false)?;
        fields.text(ids::KG_PRIMARY_AUTH_LOCKED_OUT_PIN)?;
        let key = ObjectToken::new();
        let owner = self.same.clone();
        let wait = deadline.saturating_sub(elapsed_realtime_millis() as i64).max(1);
        let token = self.executor.execute_delayed(
            Runnable::new(move || {
                let Some(owner) = owner.upgrade() else {
                    return Ok(());
                };
                owner.fields.with(|fields| {
                    let active = matches!(&*fields.state.borrow(), InputState::Locked(current, _) if *current == key);
                    if active {
                        owner.reset_fields(fields)?;
                    }
                    Ok(())
                })
            }),
            wait,
        )?;
        fields.state.replace(InputState::Locked(key, Arc::downgrade(&token)));
        Ok(())
    }

    fn on_checked(&self, key: ObjectToken, user: i32, result: &CredentialCheck) -> Result {
        self.fields.with(|fields| {
            if !matches!(&*fields.state.borrow(), InputState::Checking(current, _) if *current == key) {
                return Ok(());
            }
            if user != fields.session.user || self.users.for_authentication() != Some(fields.session) {
                return self.reset_fields(fields);
            }
            fields.state.replace(InputState::Dismissing(key));
            match result {
                CredentialCheck::Matched => {
                    let dismissed = self.effects.report_unlock_attempt(user, true, 0).and_then(|()| {
                        let active =
                            matches!(&*fields.state.borrow(), InputState::Dismissing(current) if *current == key);
                        if active && self.users.for_authentication() == Some(fields.session) {
                            self.effects.dismiss(fields.session)
                        } else {
                            Ok(false)
                        }
                    });
                    match dismissed {
                        Ok(true) => Ok(()),
                        other => {
                            let active =
                                matches!(&*fields.state.borrow(), InputState::Dismissing(current) if *current == key);
                            let reset = if active { self.reset_fields(fields) } else { Ok(()) };
                            other.map(|_| ()).and(reset)
                        }
                    }
                }
                CredentialCheck::Throttled(ms) if *ms > 0 => {
                    let report = self.effects.report_unlock_attempt(user, false, *ms);
                    let deadline = self.utils.set_lockout_attempt_deadline(user, *ms);
                    if self.users.for_authentication() == Some(fields.session) {
                        report.and(self.lockout(fields, deadline))
                    } else {
                        report.and(self.reset_fields(fields))
                    }
                }
                _ => {
                    let report = self.effects.report_unlock_attempt(user, false, 0);
                    if self.users.for_authentication() == Some(fields.session) {
                        report.and(self.start_entry(fields, ids::KG_WRONG_PIN))
                    } else {
                        report.and(self.reset_fields(fields))
                    }
                }
            }
        })
    }
}

struct CheckCallback {
    owner: Weak<PinViewController>,
    key: ObjectToken,
}

impl OnCheckCallback for CheckCallback {
    fn on_early_matched(&self) -> Result {
        let Some(owner) = self.owner.upgrade() else {
            return Ok(());
        };
        owner.fields.with(|fields| {
            let active = matches!(&*fields.state.borrow(), InputState::Checking(current, _) if *current == self.key);
            if active && owner.users.for_authentication() == Some(fields.session) {
                owner.effects.on_early_match()?;
            }
            Ok(())
        })
    }

    fn on_checked(&self, user: i32, result: &CredentialCheck) -> Result {
        self.owner
            .upgrade()
            .map_or(Ok(()), |owner| owner.on_checked(self.key, user, result))
    }

    fn on_cancelled(&self) -> Result {
        // The view's reset/detach already retired the corresponding input state.
        Ok(())
    }
}

impl ClickAction for Click {
    fn click(&self, _view: &ScopedViewResult<'_>) -> Result {
        self.owner.upgrade().map_or(Ok(()), |owner| owner.input(self.action))
    }
}

impl LongClickAction for Click {
    fn long_click(&self, _view: &ScopedViewResult<'_>) -> Result<bool> {
        self.owner.upgrade().map_or(Ok(()), |owner| owner.input(Action::Clear))?;
        Ok(true)
    }
}

struct PinCallbacks;

impl ViewOverrides<PinView> for PinCallbacks {
    const CALLBACKS: ViewCallbacks<PinView> = ViewCallbacks {
        dispatch_key_event: Some(dispatch_key),
        ..ViewCallbacks::INHERITED
    };
}

struct EntryCallbacks;

impl ViewOverrides<PasswordEntry> for EntryCallbacks {
    const CALLBACKS: ViewCallbacks<PasswordEntry> = ViewCallbacks {
        on_draw: Some(draw_password),
        ..ViewCallbacks::INHERITED
    };
}

fn dispatch_key(entry: ViewCallback<'_, PinView>, event: BorrowedKeyEvent<'_>) -> Result<bool> {
    let view = entry.view();
    let (direction, key) = event.action_and_code()?;
    let controller = entry.fields().controller.borrow().upgrade();
    if let Some(controller) = controller.filter(|_| direction == 0) {
        // ACTION_DOWN
        let input = match key {
            7..=16 => Some(Action::Digit((key - 7) as u8)),
            144..=153 => Some(Action::Digit((key - 144) as u8)),
            23 | 66 | 160 => Some(Action::Submit), // DPAD_CENTER, ENTER, NUMPAD_ENTER
            67 => Some(Action::Delete),
            _ => None,
        };
        if let Some(input) = input {
            controller.input(input)?;
            return Ok(true);
        }
    }
    view.super_dispatch_key_event(event)
}

fn draw_password(entry: ViewCallback<'_, PasswordEntry>, canvas: &Canvas) -> Result {
    let view = entry.view();
    let fields = entry.fields();
    let count = fields.dots.get();
    if count == 0 {
        return Ok(());
    }
    let resources = view.resources()?.ok_or_else(null_pointer_failure)?;
    let dimension = |id| {
        resources
            .dimension(id)
            .map_err(ResourceReadError::into_callback_failure)
    };
    let diameter = dimension(ids::PASSWORD_DOT_SIZE)? as f32;
    let gap = dimension(ids::PASSWORD_CHAR_PADDING)? as f32;
    let text_size = resources
        .integer(ids::SCALED_PASSWORD_TEXT_SIZE)
        .map_err(ResourceReadError::into_callback_failure)? as f32;
    let mut paint = fields.paint.borrow_mut();
    paint.set_text_size(text_size * resources.display_metrics()?.scaled_density());
    let character = paint.measure_string(Some(&[u16::from(b'0')]))?;
    let width = character * count as f32 + gap * count.saturating_sub(1) as f32;
    let [left, top, right, bottom] = view.bounds()?;
    let [pad_left, pad_top, pad_right, pad_bottom] = view.padding()?;
    let view_width = right - left;
    let view_height = bottom - top;
    let center = (view_width as f32 - width) / 2.0;
    let x = (if center > 0.0 {
        center
    } else {
        (view_width - pad_right) as f32 - width
    }) + character / 2.0;
    let y = pad_top as f32 + (view_height - pad_top - pad_bottom) as f32 / 2.0;
    let saved = canvas.save()?;
    let drawn = (|| {
        canvas.clip_rect(pad_left, pad_top, view_width - pad_right, view_height - pad_bottom)?;
        for index in 0..count {
            canvas.draw_circle(x + index as f32 * (character + gap), y, diameter / 2.0, Some(&paint))?;
        }
        Ok(())
    })();
    drawn.and(canvas.restore_to_count(saved))
}
