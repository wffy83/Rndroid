// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! PrimaryBouncerInteractor and the original security window's PIN view binding.

use crate::{
    keyguard_pin_view::{PinViewController, PinViewEffects},
    keyguard_security_model::{KeyguardSecurityModel, SecurityMode},
    keyguard_update_monitor::{KeyguardUsers, UserSession},
    keyguard_view_mediator::KeyguardViewMediator,
    reference_component_providers::ReferenceSysUIProviders,
    resources as ids,
    status_bar_keyguard_view_manager::StatusBarKeyguardViewManager,
};
use native_application_abi::SourceBinding;
use native_canvas_sdk::Canvas;
use native_frame_layout_client::FrameLayout;
use native_handler_runtime::{CallbackFailure, CallbackToken, Handler, RunnableAction};
use native_layout_inflater_client::LayoutInflater;
use native_system_resources_client::{ResourceReadError, XmlParserSdkView};
use native_throwable_sdk::{class_cast_message, illegal_state_message, null_pointer_failure};
use native_view_client::{
    ConstructorContext, ViewCallback, ViewCallbacks, ViewClass, ViewMember, ViewOverrides, ViewResult,
};
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::{Rc, Weak},
    sync::{Arc, Weak as ArcWeak},
};

pub(super) const SECURITY_CONTAINER: &str = "com.android.keyguard.KeyguardSecurityContainer";
pub(super) const SECURITY_FLIPPER: &str = "com.android.keyguard.KeyguardSecurityViewFlipper";
const EXPANSION_HIDDEN: f32 = 1.0;
const EXPANSION_VISIBLE: f32 = 0.0;
const SIZE_MASK: i32 = 0x3fff_ffff;

type Result<T = ()> = std::result::Result<T, CallbackFailure>;

struct ShowRequest {
    owner: Weak<PrimaryBouncer>,
    callback: CallbackToken,
    window: ViewMember,
    session: UserSession,
}

struct Attachment {
    window: ViewMember,
    security: ViewMember<SecurityContainer>,
    pin: Arc<PinViewController>,
    session: UserSession,
}

impl Attachment {
    fn apply_expansion(&self, fraction: f32) -> Result {
        let progress = ((fraction - 0.6) / 0.3).clamp(0.0, 1.0);
        {
            let security = self.security.acquire_on_owner()?;
            let view = security.view();
            let resources = view.resources()?.ok_or_else(null_pointer_failure)?;
            let displacement = resources
                .dimension(ids::KEYGUARD_HOST_VIEW_TRANSLATION_Y)
                .map_err(ResourceReadError::into_callback_failure)? as f32;
            view.set_alpha(1.0 - progress)?;
            view.set_translation_y(displacement * progress)?;
        }
        self.pin.set_interactable(1.0 - fraction > 0.9)
    }

    unsafe fn remove(&self) -> Result {
        let retired = self.pin.detach();
        let removed = self.security.acquire_on_owner().and_then(|security| {
            security.fields().0.replace(ArcWeak::new());
            self.window.with_rooted(|window| window.view().remove_view(Some(security.view())))
        });
        retired.and(removed)
    }
}

#[derive(Clone)]
enum Phase {
    Hidden,
    ShowingSoon(Rc<ShowRequest>),
    Showing(Rc<Attachment>),
}

/// MAIN-owned interactor for the original Bouncer container. Queued callbacks
/// retain the accepted Application only through their Framework queue entries.
pub(crate) struct PrimaryBouncer {
    same: Weak<Self>,
    component: ArcWeak<ReferenceSysUIProviders>,
    manager: OnceCell<ArcWeak<StatusBarKeyguardViewManager>>,
    security: Arc<KeyguardSecurityModel>,
    users: Arc<KeyguardUsers>,
    callback: Arc<dyn PinViewEffects>,
    handler: Handler,
    source: SourceBinding,
    phase: RefCell<Phase>,
    expansion: Cell<f32>,
}

impl PrimaryBouncer {
    pub(crate) fn new(
        component: ArcWeak<ReferenceSysUIProviders>,
        security: Arc<KeyguardSecurityModel>,
        users: Arc<KeyguardUsers>,
        callback: Arc<dyn PinViewEffects>,
        handler: Handler,
        source: SourceBinding,
    ) -> Rc<Self> {
        Rc::new_cyclic(|same| Self {
            same: same.clone(),
            component,
            manager: OnceCell::new(),
            security,
            users,
            callback,
            handler,
            source,
            phase: RefCell::new(Phase::Hidden),
            expansion: Cell::new(EXPANSION_HIDDEN),
        })
    }

    pub(crate) fn bind_view_manager(&self, manager: &Arc<StatusBarKeyguardViewManager>) -> Result {
        self.manager
            .set(Arc::downgrade(manager))
            .map_err(|_| bad_state("Primary Bouncer is already bound"))
    }

    fn manager(&self) -> Result<Arc<StatusBarKeyguardViewManager>> {
        self.manager
            .get()
            .and_then(ArcWeak::upgrade)
            .ok_or_else(null_pointer_failure)
    }

    pub(crate) fn is_or_will_be_showing(&self) -> bool {
        !matches!(&*self.phase.borrow(), Phase::Hidden)
    }

    fn is_dismissing(&self) -> Result<bool> {
        let active = self.phase.borrow().clone();
        match active {
            Phase::Showing(attachment) => attachment.pin.is_dismissing(),
            _ => Ok(false),
        }
    }

    fn pending(&self, token: CallbackToken) -> bool {
        matches!(&*self.phase.borrow(), Phase::ShowingSoon(request) if request.callback == token)
    }

    fn owns_attachment(&self, attachment: &Rc<Attachment>) -> bool {
        matches!(&*self.phase.borrow(), Phase::Showing(current) if Rc::ptr_eq(current, attachment))
    }

    pub(crate) fn show(&self, window: &ViewMember, scrimmed: bool) -> Result {
        let Some(session) = self.users.for_authentication() else { return self.hide(); };
        let phase = self.phase.borrow().clone();
        let already_requested = match phase {
            Phase::Hidden => false,
            Phase::ShowingSoon(request) => request.session == session && request.window.is_same_object(window),
            Phase::Showing(attachment) => attachment.session == session && attachment.window.is_same_object(window),
        };
        if already_requested {
            return if scrimmed {
                self.set_panel_expansion(EXPANSION_VISIBLE)
            } else {
                Ok(())
            };
        }
        self.hide()?;
        let mode = self.security.mode(session.user)?;
        if self.users.for_authentication() != Some(session) { return Ok(()); }
        if self.callback.try_dismiss_without_credential(session, mode)? {
            return Ok(());
        }
        if mode != SecurityMode::Pin {
            return Err(bad_state("No primary security view for the current credential mode"));
        }
        let request = Rc::new(ShowRequest {
            owner: self.same.clone(),
            callback: CallbackToken::new(),
            window: window.clone(),
            session,
        });
        if scrimmed {
            self.expansion.set(EXPANSION_VISIBLE);
        }
        self.phase.replace(Phase::ShowingSoon(request.clone()));
        // DejankUtils posts the real show Runnable from the animation phase so
        // the Handler enters it after this traversal has returned.
        let posted = (|| {
            let source = self.source.rooted_shared().ok_or_else(null_pointer_failure)?;
            window.with_rooted(|view| {
                view.view().post_local_on_animation(request.clone(), request.callback, &source, &[])
            })
        })();
        if posted.is_err() && self.pending(request.callback) {
            self.phase.replace(Phase::Hidden);
            self.expansion.set(EXPANSION_HIDDEN);
        }
        posted
    }

    unsafe fn mount(&self, request: &ShowRequest) -> Result<Rc<Attachment>> {
        let component = self.component.upgrade().ok_or_else(null_pointer_failure)?;
        request.window.with_rooted(|window| {
            let parent = window.view();
            let inflater = LayoutInflater::from_context(&parent.context()?)?;
            let security = inflater.inflate_with_attach(
                ids::KEYGUARD_SECURITY_CONTAINER_LAYOUT, Some(parent), false)?;
            let security = SECURITY_CLASS.own(security)?.ok_or_else(|| class_cast_message(None))?;
            let flipper = security.view()
                .find_view_by_id(ids::KEYGUARD_SECURITY_FLIPPER as i32)?
                .ok_or_else(null_pointer_failure)?;
            let flipper = FLIPPER_CLASS.own(flipper)?.ok_or_else(|| class_cast_message(None))?;
            security.fields().0.replace(component.keyguard_draw_mediator()?);
            let resources = security.view().resources()?.ok_or_else(null_pointer_failure)?;
            let gravity = resources
                .integer(ids::KEYGUARD_HOST_VIEW_GRAVITY)
                .map_err(ResourceReadError::into_callback_failure)?;
            let params = security.view().layout_params()?.ok_or_else(null_pointer_failure)?;
            FrameLayout::set_layout_params_gravity(&params, gravity)?;
            parent.add_view_default(Some(security.view()))?;
            match component.create_pin_view(flipper.view(), request.session, self.callback.clone()) {
                Ok(pin) => Ok(Rc::new(Attachment {
                    window: request.window.clone(),
                    security: security.member(),
                    pin,
                    session: request.session,
                })),
                Err(failure) => {
                    if let Err(cleanup) = parent.remove_view(Some(security.view())) {
                        log_cleanup(&cleanup);
                    }
                    Err(failure)
                }
            }
        })
    }

    unsafe fn finish_show(&self, request: &ShowRequest) -> Result {
        if !self.pending(request.callback) {
            return Ok(());
        }
        if self.users.for_authentication() != Some(request.session) {
            return self.hide();
        }
        let mode = self.security.mode(request.session.user);
        if matches!(mode, Ok(mode) if mode != SecurityMode::Pin) {
            return self.hide();
        }
        let attachment = match mode.and_then(|_| unsafe { self.mount(request) }) {
            Ok(attachment) => attachment,
            Err(failure) => {
                if self.pending(request.callback) {
                    self.phase.replace(Phase::Hidden);
                    self.expansion.set(EXPANSION_HIDDEN);
                }
                return Err(failure);
            }
        };
        if !self.pending(request.callback) {
            return unsafe { attachment.remove() };
        }
        if self.users.for_authentication() != Some(request.session) {
            return self.hide().and(unsafe { attachment.remove() });
        }
        self.phase.replace(Phase::Showing(attachment.clone()));
        let shown = self
            .manager()
            .and_then(|manager| manager.set_bouncer_showing(true, false));
        let applied = shown.and_then(|()| {
            if self.owns_attachment(&attachment) {
                attachment.apply_expansion(self.expansion.get())?;
            }
            Ok(())
        });
        if applied.is_err() && self.owns_attachment(&attachment) {
            if let Err(cleanup) = self.hide() {
                log_cleanup(&cleanup);
            }
        }
        applied
    }

    pub(crate) fn hide(&self) -> Result {
        let retired = self.phase.replace(Phase::Hidden);
        self.expansion.set(EXPANSION_HIDDEN);
        match retired {
            Phase::Hidden => Ok(()),
            Phase::ShowingSoon(request) => {
                self.handler.remove_callbacks(request.callback, None);
                request.window.with_rooted(|window| {
                    window.view().remove_local_callbacks(request.clone(), request.callback).map(|_| ())
                })
            }
            Phase::Showing(attachment) => {
                let retired = unsafe { attachment.remove() };
                let hidden = self
                    .manager()
                    .and_then(|manager| manager.set_bouncer_showing(false, false));
                retired.and(hidden)
            }
        }
    }

    pub(crate) fn set_panel_expansion(&self, fraction: f32) -> Result {
        if self.is_dismissing()? {
            return Ok(());
        }
        let before = self.expansion.replace(fraction);
        if fraction == before {
            return Ok(());
        }
        if fraction == EXPANSION_HIDDEN {
            return self.hide();
        }
        let phase = self.phase.borrow().clone();
        if let Phase::Showing(attachment) = phase {
            attachment.apply_expansion(fraction)?;
        }
        Ok(())
    }
}

fn bad_state(message: &str) -> CallbackFailure {
    illegal_state_message(Some(&message.encode_utf16().collect::<Vec<_>>()))
}

fn log_cleanup(failure: &CallbackFailure) {
    native_log_output::warning_record(
        native_log_output::MAIN,
        "PrimaryBouncerInteractor",
        &format!("Could not retire the Bouncer window: {failure}"),
    );
}

impl RunnableAction for ShowRequest {
    fn run(&self) -> Result {
        let Some(owner) = self.owner.upgrade() else { return Ok(()); };
        let request = match &*owner.phase.borrow() {
            Phase::ShowingSoon(request) if request.callback == self.callback => request.clone(),
            _ => return Ok(()),
        };
        let accepted = owner.source.rooted_shared().ok_or_else(null_pointer_failure).and_then(|source| {
            owner.handler.post_delayed_local(Rc::new(ShowOnHandler(request)), self.callback, 0, &source)
        });
        if !matches!(accepted, Ok(true)) && owner.pending(self.callback) {
            owner.phase.replace(Phase::Hidden);
            owner.expansion.set(EXPANSION_HIDDEN);
        }
        accepted.map(|_| ())
    }
}

struct ShowOnHandler(Rc<ShowRequest>);

impl RunnableAction for ShowOnHandler {
    fn run(&self) -> Result {
        self.0.owner.upgrade().map_or(Ok(()), |owner| unsafe { owner.finish_show(&self.0) })
    }
}

#[derive(Default)]
struct SecurityContainer(RefCell<ArcWeak<KeyguardViewMediator>>);

static SECURITY_CLASS: ViewClass<SecurityContainer> = ViewClass::new();
static FLIPPER_CLASS: ViewClass<()> = ViewClass::new();

pub(super) fn construct(
    class: &'static str,
    context: &ConstructorContext,
    attributes: &XmlParserSdkView,
    name: &[u16],
) -> Result<ViewResult> {
    let declaration = if class == SECURITY_CONTAINER {
        SECURITY_CLASS.declare::<SecurityCallbacks>(SecurityContainer::default(), class)
    } else {
        FLIPPER_CLASS.declare::<FlipperCallbacks>((), class)
    };
    FrameLayout::new_subclass(context, Some(attributes), name, declaration)
}

struct SecurityCallbacks;

impl ViewOverrides<SecurityContainer> for SecurityCallbacks {
    const CALLBACKS: ViewCallbacks<SecurityContainer> = ViewCallbacks {
        dispatch_draw: Some(security_draw),
        ..ViewCallbacks::INHERITED
    };
}

fn security_draw(entry: ViewCallback<'_, SecurityContainer>, canvas: &Canvas) -> Result {
    entry.view().super_dispatch_draw(canvas)?;
    let mediator = entry.fields().0.borrow().upgrade();
    mediator.map_or(Ok(()), |mediator| mediator.keyguard_done_drawing())
}

struct FlipperCallbacks;

impl ViewOverrides<()> for FlipperCallbacks {
    const CALLBACKS: ViewCallbacks<()> = ViewCallbacks {
        on_measure: Some(measure_flipper),
        ..ViewCallbacks::INHERITED
    };
}

fn measure_flipper(entry: ViewCallback<'_, ()>, width: i32, height: i32) -> Result {
    let view = entry.view();
    let resources = view.resources()?.ok_or_else(null_pointer_failure)?;
    let limit = resources.dimension(ids::KEYGUARD_SECURITY_WIDTH)
        .map_err(ResourceReadError::into_callback_failure)?;
    let width = if width & !SIZE_MASK == 0 || limit <= 0 {
        width
    } else {
        (width & !SIZE_MASK) | (width & SIZE_MASK).min(limit)
    };
    FrameLayout::on_measure(view, width, height)
}
