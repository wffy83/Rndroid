// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original detector API for a View-owned field; all gesture state remains in Framework.
mod listener_abi;
use listener_abi::SimpleListener;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_motion_event_client::BorrowedMotionEvent;
use native_view_client::{ConstructorContext, TouchDispatch, TypedView};
use std::{ffi::c_void,marker::PhantomData,mem::MaybeUninit,rc::Rc};

/// The existing SimpleOnGestureListener long-press override.
pub trait LongPressAction: 'static {
    /// Handles the original nullable event on the detector's own Looper.
    fn long_press(&self, event: Option<BorrowedMotionEvent<'_>>) -> Result<(), CallbackFailure>;
}

// API: C:android.view.GestureDetector#<init>(android.content.Context,android.view.GestureDetector.OnGestureListener)
unsafe extern "C" fn retain_action<T>(data: *const c_void) {
    unsafe { Rc::increment_strong_count(data.cast::<T>()) };
}

// API: C:android.view.GestureDetector#<init>(android.content.Context,android.view.GestureDetector.OnGestureListener)
unsafe extern "C" fn release_action<T>(data: *const c_void) {
    drop(unsafe { Rc::from_raw(data.cast::<T>()) });
}

// API: M:android.view.GestureDetector.OnGestureListener#onLongPress(android.view.MotionEvent)
unsafe extern "C" fn call_long_press<T: LongPressAction>(data: *const c_void, event: *const c_void)
    -> *mut c_void {
    let action = unsafe { &*data.cast::<T>() };
    let event = (!event.is_null()).then(|| unsafe { BorrowedMotionEvent::from_raw(event) });
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| action.long_press(event)))
        .unwrap_or_else(|_| Err(CallbackFailure::new(std::io::Error::other("GestureDetector listener panicked"))))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Same detector held by the actual listener's private original field. The
/// enclosing View/root is required for every use and retirement of this member;
/// there is deliberately no outward clone/reference conversion on this type.
pub struct GestureDetectorMember {
    object: Reference,
    receiver_identity: usize,
    _owner: PhantomData<Rc<()>>,
}
impl GestureDetectorMember {
    /// Constructs the original detector on the actual enclosing View's Looper.
    pub fn new<T: LongPressAction, V>(
        context: &ConstructorContext, receiver: &TypedView<'_, '_, V>, action: Rc<T>,
    )
        -> Result<Self, CallbackFailure> {
        let enclosing = receiver.downgrade()?;
        let listener = SimpleListener {
            instance: unsafe {
                Reference::from_raw_parts(Rc::into_raw(action).cast(), retain_action::<T>, release_action::<T>)
            },
            enclosing: std::ptr::from_ref(enclosing.as_metadata()).cast(),
            on_long_press: call_long_press::<T>,
        };
        let mut value = MaybeUninit::uninit();
        let error = unsafe { native_gesture_detector_sdk_new(context, &listener, value.as_mut_ptr()) };
        if !error.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(error) });
        }
        Ok(Self { object: unsafe { value.assume_init() },
            receiver_identity: receiver.member().identity(), _owner: PhantomData })
    }
}
extern "C"{fn native_gesture_detector_sdk_new(context:*const native_view_client::ConstructorContext,
    listener:*const SimpleListener,output:*mut Reference)->*mut c_void;}

impl GestureDetectorMember {
    /// Dispatches the actual event with the installed listener and View held through queued work.
    pub fn on_touch_event(&self, event: BorrowedMotionEvent<'_>, source: &TouchDispatch<'_>)
        -> Result<bool, CallbackFailure> {
        let source = source.source_for(self.receiver_identity)?;
        let mut handled = false;
        let failure = unsafe { native_gesture_detector_sdk_on_touch_event(&self.object, event.as_raw(), source, &mut handled) };
        if failure.is_null() { Ok(handled) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// # Safety
    /// Same original owner/event/enclosing-source contract as on_touch_event.
    pub unsafe fn on_generic_motion_event(&self, event: *const c_void, source: &Reference)
        -> Result<bool, CallbackFailure> {
        let mut handled = false;
        let failure = unsafe { native_gesture_detector_sdk_on_generic_motion_event(&self.object, event, source, &mut handled) };
        if failure.is_null() { Ok(handled) } else { Err(CallbackFailure::from_owned_handle(failure)) }
    }
    /// Original setter leaves already-posted LONG_PRESS messages unchanged.
    pub fn set_is_longpress_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        let failure = unsafe { native_gesture_detector_sdk_set_longpress(&self.object, enabled) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original independent flag query.
    pub fn is_longpress_enabled(&self) -> Result<bool, CallbackFailure> {
        let mut enabled = false;
        let failure = unsafe { native_gesture_detector_sdk_is_longpress(&self.object, &mut enabled) };
        if failure.is_null() { Ok(enabled) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
extern "C" {
    fn native_gesture_detector_sdk_on_touch_event(value: *const Reference, event: *const c_void,
        source: *const Reference, handled: *mut bool) -> *mut c_void;
    fn native_gesture_detector_sdk_on_generic_motion_event(value: *const Reference, event: *const c_void,
        source: *const Reference, handled: *mut bool) -> *mut c_void;
    fn native_gesture_detector_sdk_set_longpress(value: *const Reference, enabled: bool) -> *mut c_void;
    fn native_gesture_detector_sdk_is_longpress(value: *const Reference, enabled: *mut bool) -> *mut c_void;
}
