// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/GestureDetector.java
// Copyright (C) 2008 The Android Open Source Project

//! Original GestureDetector constructor API fragment folded into Frame, avoiding
//! a GestureDetector owner→View→GestureDetector owner crate dependency cycle.
mod listener_abi;
use listener_abi::SimpleListener;
use native_application_abi::{DeclaredReferenceClass,Reference,SourceLease};
use crate::native_gesture_detector::{GestureDetector,OnGestureListener,OnDoubleTapListener,OnContextClickListener};
use native_handler_runtime::CallbackFailure;
use crate::native_handler_runtime_owner::{Looper, OwnerLocalValue};
use crate::native_motion_event::MotionEvent;
use std::{ffi::c_void,sync::{Arc,Weak}};
struct Local{instance:Reference,on_long_press:unsafe extern "C" fn(*const c_void,*const c_void)->*mut c_void}
struct Listener{local:OwnerLocalValue<Local>,enclosing:Weak<crate::native_view::View>,same:Weak<Self>}
impl OnGestureListener for Listener{
    fn double_tap_listener(&self)->Option<Arc<dyn OnDoubleTapListener>>{self.same.upgrade().map(|this|this as Arc<dyn OnDoubleTapListener>)}
    fn context_click_listener(&self)->Option<Arc<dyn OnContextClickListener>>{self.same.upgrade().map(|this|this as Arc<dyn OnContextClickListener>)}
    unsafe fn on_down(&self,_:Option<&MotionEvent>)->Result<bool,CallbackFailure>{Ok(false)}
    unsafe fn on_show_press(&self,_:Option<&MotionEvent>)->Result<(),CallbackFailure>{Ok(())}
    unsafe fn on_single_tap_up(&self,_:Option<&MotionEvent>)->Result<bool,CallbackFailure>{Ok(false)}
    unsafe fn on_scroll(&self,_:Option<&MotionEvent>,_:Option<&MotionEvent>,_:f32,_:f32)->Result<bool,CallbackFailure>{Ok(false)}
    unsafe fn on_fling(&self,_:Option<&MotionEvent>,_:Option<&MotionEvent>,_:f32,_:f32)->Result<bool,CallbackFailure>{Ok(false)}
    unsafe fn on_long_press(&self,event:Option<&MotionEvent>)->Result<(),CallbackFailure>{
        // The private detector's inward self-edge is admitted by the original
        // View listener field. Root before touching any APP Rc/bound method.
        let view=self.enclosing.upgrade().ok_or_else(||CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::NotFound,"GestureDetector listener lost its original enclosing View")))?;
        let view=view.reference()?;
        let source = SourceLease::from_reference(view.as_reference().clone());
        let _fence = self.local.release_fence(source).map_err(CallbackFailure::new)?;
        self.local.with(|listener| {
            let error = (listener.on_long_press)(listener.instance.as_ptr(),
                event.map_or(std::ptr::null(), |event| std::ptr::from_ref(event).cast()));
            if error.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(error)) }
        }).map_err(CallbackFailure::new)?
    }
}
impl OnDoubleTapListener for Listener{
    unsafe fn on_single_tap_confirmed(&self,_:Option<&MotionEvent>)->Result<bool,CallbackFailure>{Ok(false)}
    unsafe fn on_double_tap(&self,_:Option<&MotionEvent>)->Result<bool,CallbackFailure>{Ok(false)}
    unsafe fn on_double_tap_event(&self,_:Option<&MotionEvent>)->Result<bool,CallbackFailure>{Ok(false)}
}
impl OnContextClickListener for Listener{
    unsafe fn on_context_click(&self,_:Option<&MotionEvent>)->Result<bool,CallbackFailure>{Ok(false)}
}
struct Member{detector:Arc<GestureDetector>}
// The accepted caller source may contain APP Rc values. Retire it on the gesture's Looper,
// before its Member/code keeper, including cancellation on another thread.
struct DispatchSource { _receiver: Reference, _member: Arc<Member> }
fn dispatch_source(member: Arc<Member>, source: &Reference) -> Result<SourceLease, CallbackFailure> {
    let local = OwnerLocalValue::bind(DispatchSource { _receiver: source.clone(), _member: member }, None)
        .map_err(|_| CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))?;
    Ok(SourceLease::Rust(Arc::new(local)))
}
// API: C:android.view.GestureDetector#<init>(android.content.Context,android.view.GestureDetector.OnGestureListener)
unsafe extern "C" fn retain(value:*const c_void){Arc::increment_strong_count(value.cast::<Member>());}
// API: C:android.view.GestureDetector#<init>(android.content.Context,android.view.GestureDetector.OnGestureListener)
unsafe extern "C" fn release(value:*const c_void){drop(Arc::from_raw(value.cast::<Member>()));}
/// # Safety
/// Same Looper as the enclosing View. No Message is posted
/// by this constructor; later accepted messages own their actual enclosing source.
// API: C:android.view.GestureDetector#<init>(android.content.Context,android.view.GestureDetector.OnGestureListener)
#[no_mangle]
pub unsafe extern "C" fn native_gesture_detector_sdk_new(context:*const crate::native_view::object_abi::ConstructorContext,
    listener:*const SimpleListener,output:*mut Reference)->*mut c_void{
    let result=(||{
        let context=crate::native_view::constructor_context::arguments(context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        // Without a current Looper the original Handler constructor supplies the failure.
        let listener=listener.as_ref().filter(|_| Looper::current_queue().is_some()).map(|input|{
            if input.instance.as_ptr().is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
            
            let enclosing=input.enclosing.cast::<crate::native_view::object_abi::Weak>().as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let enclosing=crate::native_view::object_owner::weak_view(enclosing.object.as_reference())?;
            let local = OwnerLocalValue::bind(Local { instance: input.instance.clone(), on_long_press: input.on_long_press }, None)
                .map_err(|_| CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))?;
            Ok(Arc::new_cyclic(|same|Listener{local,enclosing,same:same.clone()}) as Arc<dyn OnGestureListener>)
        }).transpose()?;
        let detector=GestureDetector::new(context.context.as_ref(),&crate::native_view::ConstructorResources::framework().configuration,listener)?;
        output.write(unsafe { Reference::from_class_parts(
            Arc::into_raw(Arc::new(Member { detector })).cast(), retain, release,
            MEMBER_CLASS.identity(),
        ) });
        Ok(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

unsafe fn member<'a>(reference: *const Reference) -> Result<&'a Member, CallbackFailure> {
    let reference = reference.as_ref().filter(|reference| !reference.as_ptr().is_null())
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !reference.has_class(MEMBER_CLASS.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    Ok(&*reference.as_ptr().cast::<Member>())
}
static MEMBER_CLASS: DeclaredReferenceClass = DeclaredReferenceClass::new();
unsafe fn retained_member(reference: *const Reference) -> Result<Arc<Member>, CallbackFailure> {
    let member = member(reference)? as *const Member;
    Arc::increment_strong_count(member);
    Ok(Arc::from_raw(member))
}
unsafe fn event_reference(event: *const c_void) -> Option<Arc<MotionEvent>> {
    if event.is_null() { return None; }
    // The event was issued by Frame's MotionEvent owner, not a libinput pointer.
    Arc::increment_strong_count(event.cast::<MotionEvent>());
    Some(Arc::from_raw(event.cast::<MotionEvent>()))
}
/// # Safety
/// Same Looper, constructor-issued detector, nullable actual Frame MotionEvent and
/// source retaining the actual listener receiver AND its enclosing View/code
/// through dispatch, queued work and error RETURN; a View alone is insufficient
/// if its listener field can be replaced while messages remain queued.
// API: M:android.view.GestureDetector#onTouchEvent(android.view.MotionEvent)
#[no_mangle]
pub unsafe extern "C" fn native_gesture_detector_sdk_on_touch_event(value: *const Reference,
    event: *const c_void, source: *const Reference, handled: *mut bool) -> *mut c_void {
    let result = (|| {
        let member = retained_member(value)?;
        let detector = member.detector.clone();
        let source = source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let source = dispatch_source(member, source)?;
        let result = detector.on_touch_event(event_reference(event), source)?;
        handled.write(result); Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same detector/event/enclosing-source contract as onTouchEvent.
// API: M:android.view.GestureDetector#onGenericMotionEvent(android.view.MotionEvent)
#[no_mangle]
pub unsafe extern "C" fn native_gesture_detector_sdk_on_generic_motion_event(value: *const Reference,
    event: *const c_void, source: *const Reference, handled: *mut bool) -> *mut c_void {
    let result = (|| {
        let member = retained_member(value)?;
        let detector = member.detector.clone();
        let source = source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let source = dispatch_source(member, source)?;
        let result = detector.on_generic_motion_event(event_reference(event), source)?;
        handled.write(result); Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same retained constructor-issued detector on its owner thread.
// API: M:android.view.GestureDetector#setIsLongpressEnabled(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_gesture_detector_sdk_set_longpress(value: *const Reference,
    enabled: bool) -> *mut c_void {
    member(value).map(|member| member.detector.set_is_longpress_enabled(enabled))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same retained constructor-issued detector and writable output.
// API: M:android.view.GestureDetector#isLongpressEnabled()
#[no_mangle]
pub unsafe extern "C" fn native_gesture_detector_sdk_is_longpress(value: *const Reference,
    enabled: *mut bool) -> *mut c_void {
    member(value).map(|member| enabled.write(member.detector.is_longpress_enabled()))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
