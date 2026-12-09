// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original final SoftInputWindow: token/show rejection/destroy state surrounds
//! the actual Dialog superclass operations, not a second IME window authority.
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::SpIBinder;
use crate::native_dialog::{Dialog, DialogObject, DialogReference};
use native_handler_runtime::CallbackFailure;
use crate::native_handler_runtime_owner::MainQueueLocalLease;
use crate::native_key_event::DispatcherState;
use crate::native_window::{DefaultFeatureResources, WindowContext};
use crate::native_window_manager_impl::WindowManagerImpl;
use std::{cell::Cell, rc::Rc, sync::Arc};

const TOKEN_PENDING: i32 = 0;
const TOKEN_SET: i32 = 1;
const SHOWN_AT_LEAST_ONCE: i32 = 2;
const REJECTED_AT_LEAST_ONCE: i32 = 3;
const DESTROYED: i32 = 4;

/// Original concrete final subclass, with exactly one Dialog superclass allocation.
pub struct SoftInputWindow {
    dialog: Dialog,
    dispatcher_state: Arc<DispatcherState>,
    window_state: Cell<i32>,
    // Original final new Rect used by dispatchTouchEvent, not synthesized dimensions.
    // Keep its constructor state until the actual touch-dispatch suffix is paired.
    #[allow(dead_code)]
    bounds: std::cell::RefCell<crate::native_rect::Rect>,
}
impl SoftInputWindow {
    /// # Safety
    /// The base is the actual InputMethodService inward Context facet. The actual
    /// complete Service/image roots construction on the published main queue. Its
    /// constructor-selected theme and original DispatcherState are passed unchanged.
    /// Neither closure allocates a replacement manager or bypasses the same Context lookup.
    // Original constructor returns the rooted same Dialog/subclass capability,
    // not a copied Self whose main-queue lifetime would be detached from Dialog.
    #[allow(clippy::new_ret_no_self)]
    pub unsafe fn new(context: Arc<dyn WindowContext>, theme: u32,
        dispatcher_state: Arc<DispatcherState>, ids: &DefaultFeatureResources,
        mut window_manager: impl FnMut() -> Result<Option<Arc<WindowManagerImpl>>, CallbackFailure>)
        -> Result<SoftInputWindowReference, CallbackFailure> {
        let dialog = Dialog::new_with_resolved_theme(context, theme, ids, &mut window_manager)?;
        let window = Rc::new(Self { dialog, dispatcher_state, window_state: Cell::new(TOKEN_PENDING),
            bounds: std::cell::RefCell::new(crate::native_rect::Rect::default()) });
        let original: Rc<dyn DialogObject> = window.clone();
        let dialog = Dialog::bind(original, || window_manager()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure))?;
        Ok(SoftInputWindowReference { object: MainQueueLocalLease::from_main_rc(window), dialog })
    }
    /// Same real Dialog.getWindow, not an IME-side copy of its attributes.
    pub fn window(&self) -> Arc<crate::native_window::Window> { self.dialog.window() }
    /// Actual superclass used by InputMethodService content/view initialization.
    pub fn dialog(&self) -> &Dialog { &self.dialog }

    /// Original token assignment commits state only after setAttributes returns normally.
    /// # Safety
    /// Invoke with complete same Service/window/image retained on its main owner.
    pub unsafe fn set_token(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        match self.window_state.get() {
            TOKEN_PENDING => {
                let window = self.window();
                let attributes = window.attributes_reference();
                let old = std::mem::replace(&mut *attributes.attributes().token.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner), token.cloned());
                drop(old);
                window.set_attributes(&attributes)?;
                self.window_state.set(TOKEN_SET);
                window.get_decor_view()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .view().set_visibility(4)?;
                self.show()
            },
            TOKEN_SET | SHOWN_AT_LEAST_ONCE | REJECTED_AT_LEAST_ONCE =>
                Err(illegal_state("setToken can be called only once")),
            DESTROYED => { log("Ignoring setToken() because window is already destroyed."); Ok(()) },
            state => Err(illegal_state(&format!("Unexpected state={state}"))),
        }
    }
    /// Original show catches only concrete WindowManager.BadTokenException.
    /// # Safety
    /// Same whole Service/Dialog/subclass and actual Window on the original main owner.
    pub unsafe fn show(&self) -> Result<(), CallbackFailure> {
        match self.window_state.get() {
            TOKEN_PENDING => Err(illegal_state("Window token is not set yet.")),
            TOKEN_SET | SHOWN_AT_LEAST_ONCE => {
                match self.dialog.show() {
                    Ok(()) => self.window_state.set(SHOWN_AT_LEAST_ONCE),
                    Err(failure) if native_throwable_sdk::has_catch_membership(&failure,
                        native_throwable_sdk::CatchMembership::WindowManagerBadToken) => {
                        log("Probably the IME window token is already invalidated. show() does nothing.");
                        self.window_state.set(REJECTED_AT_LEAST_ONCE);
                    },
                    Err(failure) => return Err(failure),
                }
                Ok(())
            },
            REJECTED_AT_LEAST_ONCE => {
                log("Not trying to call show() because it was already rejected once."); Ok(())
            },
            DESTROYED => { log("Ignoring show() because the window is already destroyed."); Ok(()) },
            state => Err(illegal_state(&format!("Unexpected state={state}"))),
        }
    }
    /// Original destruction does not remove a rejected or never-shown window, and
    /// non-BadToken failures preserve the state that existed before this operation.
    /// # Safety
    /// Same original main-window owner and complete Service/image retained.
    unsafe fn dismiss_for_destroy(&self, reference: &DialogReference) -> Result<(), CallbackFailure> {
        match self.window_state.get() {
            TOKEN_PENDING | TOKEN_SET => self.window_state.set(DESTROYED),
            SHOWN_AT_LEAST_ONCE => {
                let result = (|| { self.window().set_window_animations(0)?; reference.dismiss() })();
                match result {
                    Ok(()) => {},
                    Err(failure) if native_throwable_sdk::has_catch_membership(&failure,
                        native_throwable_sdk::CatchMembership::WindowManagerBadToken) => {
                        log("Probably the IME window token is already invalidated. No need to dismiss it.");
                    },
                    Err(failure) => return Err(failure),
                }
                self.window_state.set(DESTROYED);
            },
            REJECTED_AT_LEAST_ONCE => {
                log("Not trying to dismiss the window because it is most likely unnecessary.");
                self.window_state.set(DESTROYED);
            },
            DESTROYED => return Err(illegal_state("dismissForDestroyIfNecessary can be called only once")),
            state => return Err(illegal_state(&format!("Unexpected state={state}"))),
        }
        Ok(())
    }
}
impl DialogObject for SoftInputWindow {
    unsafe fn dispatch_touch_event(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        // Original: within the Decor hit rect, dispatch unchanged; otherwise dispatch a
        // clampNoHistory copy. Clamping a new event is not ported and stays explicit.
        let decor = self.window().get_decor_view()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let [left, top, right, bottom] = decor.view().hit_rect()?;
        let (left, top, right, bottom) = (left as f32, top as f32, (right - 1) as f32, (bottom - 1) as f32);
        for index in 0..event.pointer_count() {
            let (x, y) = (event.axis_value(0, index)?, event.axis_value(1, index)?);
            if x < left || x > right || y < top || y > bottom {
                return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "original SoftInputWindow clampNoHistory dispatch is not yet connected")));
            }
        }
        self.dialog.dispatch_touch_event(event)
    }
    fn declaration_name(&self) -> &'static str { "android.inputmethodservice.SoftInputWindow" }
    fn dialog(&self) -> &Dialog { &self.dialog }
    fn on_window_focus_changed(&self, _: bool) -> Result<(), CallbackFailure> {
        // Original super body is genuinely empty, then the SAME final dispatcher is reset.
        self.dispatcher_state.reset();
        Ok(())
    }
}
/// Resident outward-capable reference to this same final subclass, not Dialog's base.
/// Only SDK/main-queue envelopes cross threads; its Rc remains on the original owner.
#[derive(Clone)]
pub struct SoftInputWindowReference {
    object: MainQueueLocalLease<SoftInputWindow>,
    dialog: DialogReference,
}
impl SoftInputWindowReference {
    /// # Safety
    /// Access on the construction's published main queue with the Service/image rooted.
    pub unsafe fn borrow_on_owner(&self) -> &SoftInputWindow { self.object.borrow_on_owner() }
    /// # Safety
    /// Same complete Service/window/component main owner; original token is borrowed live.
    pub unsafe fn set_token(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        self.object.borrow_on_owner().set_token(token)
    }
    /// # Safety
    /// Same main-window owner; source/reference lifetime covers all callbacks and failure.
    pub unsafe fn show(&self) -> Result<(), CallbackFailure> {
        self.object.borrow_on_owner().show()
    }
    /// Original inherited Dialog.hide, with the same Window/Decor and main owner.
    /// It neither dismisses this Dialog nor changes SoftInputWindow's token state.
    /// # Safety
    /// Same retained Service/window/image on its published main Looper.
    pub unsafe fn hide(&self) -> Result<(), CallbackFailure> {
        self.object.borrow_on_owner().dialog().hide()
    }
    /// # Safety
    /// Same construction's main owner, retaining this original subclass through destruction.
    pub unsafe fn dismiss_for_destroy_if_necessary(&self) -> Result<(), CallbackFailure> {
        self.object.borrow_on_owner().dismiss_for_destroy(&self.dialog)
    }
}
fn illegal_state(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_state_message(Some(&message.to_utf16_vec()))
}
fn log(message: &str) {
    native_log_println::println(4, &"SoftInputWindow".to_utf16_vec(),
        &message.to_utf16_vec());
}
