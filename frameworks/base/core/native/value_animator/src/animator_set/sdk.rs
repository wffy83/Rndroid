// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Public API view of this SAME Frame Set. Its external listener field owns
//! original resident capabilities through the one shared Core ArrayList.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use super::AnimatorSet;
#[cfg(not(native_framework_libcore))]
#[path="../animator_set_abi.rs"]mod abi;
#[cfg(native_framework_libcore)]
use crate::native_value_animator::animator_set_abi as abi;
use abi::Listener;
use crate::native_handler_runtime_owner::OwnerLocalValue;
use native_application_abi::{Reference, SourceBinding};
use native_core_oj::native_array_list::{ArrayList,Element};
use native_handler_runtime::{CallbackFailure, LooperError};
use std::{ffi::c_void,sync::{Arc,Mutex}};
type Result<T>=std::result::Result<T,CallbackFailure>;
type Array=Arc<Mutex<Vec<Option<Arc<Element>>>>>;
pub(super) struct External{listeners:Option<Arc<ArrayList>>,cached:Option<Array>}
struct Stored {
    value: OwnerLocalValue<Reference>,
    invoke: unsafe extern "C" fn(*const c_void, &Reference, u32) -> *mut c_void,
}
impl Stored{
    unsafe fn from_element(element:&Element)->Result<Arc<Self>>{
        let value=element.as_reference();
        if !value.has_class(LISTENER_REFERENCE_CLASS.identity()){
            return Err(native_throwable_sdk::class_cast_message(None));
        }
        Arc::increment_strong_count(value.as_ptr().cast::<Self>());Ok(Arc::from_raw(value.as_ptr().cast()))
    }
    fn reference(value:&Arc<Self>)->Reference{unsafe { Reference::from_class_parts(Arc::into_raw(value.clone()).cast(),retain_listener,release_listener, LISTENER_REFERENCE_CLASS.identity()) }}
    fn invoke(&self, animator: &Reference, event: u32) -> Result<()> {
        self.value.with(|object| checked(unsafe { (self.invoke)(object.as_ptr(), animator, event) }))
            .map_err(CallbackFailure::new)?
    }
}
// API: M:android.animation.Animator#addListener(android.animation.Animator.AnimatorListener)
unsafe extern "C" fn retain_listener(data:*const c_void){Arc::increment_strong_count(data.cast::<Stored>());}
// API: M:android.animation.Animator#addListener(android.animation.Animator.AnimatorListener)
unsafe extern "C" fn release_listener(data:*const c_void){drop(Arc::from_raw(data.cast::<Stored>()));}
impl AnimatorSet{
    pub(super) fn notify_external_start(owner:&Arc<Mutex<Self>>)->Result<()>{
        let old={let mut same=owner.lock().unwrap();let old=same.start_listeners_called;same.start_listeners_called=true;old};
        if old{Ok(())}else{Self::notify_external(owner,0)}
    }
    pub(super) fn notify_external_end(owner:&Arc<Mutex<Self>>)->Result<()>{
        let old={let mut same=owner.lock().unwrap();let old=same.start_listeners_called;same.start_listeners_called=false;old};
        if old{Self::notify_external(owner,2)}else{Ok(())}
    }
    pub(super) fn notify_external(owner:&Arc<Mutex<Self>>,event:u32)->Result<()>{unsafe{
        let list={let same=owner.lock().unwrap();same.external.as_ref().and_then(|external|external.listeners.clone())};
        let Some(list)=list else{return Ok(());};let size=list.size();if size==0{return Ok(());}
        let cached={let mut same=owner.lock().unwrap();let external=same.external.as_mut().expect("same Set API fields");
            if external.cached.as_ref().map_or(false,|array|array.lock().unwrap().len()>=size as usize){external.cached.take()}else{None}};
        let array=match cached{Some(array)=>array,None=>{let mut slots=Vec::new();
            slots.try_reserve_exact(size as usize).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            slots.resize_with(size as usize,||None);Arc::new(Mutex::new(slots))}};
        // Successful prior notifications clear every cached slot. The Core
        // copy therefore cannot finally retire a foreign value under its loan.
        {let mut slots=array.lock().unwrap();let ignored=list.to_array_into(&mut slots)?;drop(ignored);}
        let animator = reference(owner.clone());
        let result = (|| {
            for index in 0..size {
                let element=array.lock().unwrap()[index as usize].clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                // The snapshot owns each Stored and its accepted Looper value.
                // Reentrant removal cannot retire the current callback data.
                let listener=Stored::from_element(&element)?;
                listener.invoke(&animator, event)?;
                // Original null store happens only after this callback succeeds.
                let old=array.lock().unwrap()[index as usize].take();drop(old);
            }
            Ok::<(), CallbackFailure>(())
        })();
        if let Err(error) = result { drop(array); return Err(error); }
        let old={let mut same=owner.lock().unwrap();same.external.as_mut().expect("same Set API fields").cached.replace(array)};
        drop(old);Ok(())
    }}
}
unsafe fn add(owner:&Arc<Mutex<AnimatorSet>>,input:&Listener)->Result<()>{
    // Original mListeners=new ArrayList is a committed prefix before add/grow.
    let list={let mut same=owner.lock().unwrap();let external=same.external.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        external.listeners.get_or_insert_with(ArrayList::new).clone()};
    let value = OwnerLocalValue::bind(input.object.clone(), None)
        .map_err(|_| CallbackFailure::new(LooperError::WrongThread))?;
    let incoming = Arc::new(Stored { value, invoke: input.invoke });
    let element=Element::new_with_original_identity(Stored::reference(&incoming),input.identity);
    // The element owns the listener's Looper value; the list owns its elements.
    list.add(Some(element)).map(drop)
}
fn reference(same:Arc<Mutex<AnimatorSet>>)->Reference{unsafe { Reference::from_class_parts(Arc::into_raw(same).cast(),retain,release, REFERENCE_CLASS.identity()) }}
// API: C:android.animation.AnimatorSet#<init>()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<Mutex<AnimatorSet>>());}
// API: C:android.animation.AnimatorSet#<init>()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<Mutex<AnimatorSet>>()));}
unsafe fn receiver(value:*const Reference)->Result<Arc<Mutex<AnimatorSet>>>{
    let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity()){
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    retain(value.as_ptr());Ok(Arc::from_raw(value.as_ptr().cast()))
}
fn checked(error:*mut c_void)->Result<()>{if error.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(error)})}}
fn finish(result:Result<()>)->*mut c_void{result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)}
/// # Safety
/// Writable owned result, initialized on success.
// API: C:android.animation.AnimatorSet#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_animator_set_sdk_new(out:*mut Reference)->*mut c_void{
    finish((||{
        let same=AnimatorSet::new()?;same.lock().unwrap().external=Some(External{listeners:None,cached:None});
        out.write(reference(same));Ok(())})())
}
/// # Safety
/// Same local listener, original identity/code and current declaring fields.
// API: M:android.animation.Animator#addListener(android.animation.Animator.AnimatorListener)
#[no_mangle]
pub unsafe extern "C" fn native_animator_set_sdk_add(value:*const Reference,input:*const Listener)->*mut c_void{
    finish((||{let same=receiver(value)?;let input=input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;add(&same,input)})())
}
/// # Safety
/// Same original Set API lease remains independently rooted through this call.
// API: M:android.animation.Animator#start()
#[no_mangle]
pub unsafe extern "C" fn native_animator_set_sdk_start(value:*const Reference)->*mut c_void{finish(receiver(value).and_then(|same|AnimatorSet::start(&same,true)))}
/// # Safety
/// Same original live Set; cancellation is not success and keeps failure prefix.
// API: M:android.animation.Animator#cancel()
#[no_mangle]
pub unsafe extern "C" fn native_animator_set_sdk_cancel(value:*const Reference)->*mut c_void{finish(receiver(value).and_then(|same|AnimatorSet::cancel(&same)))}
/// # Safety
/// Same original started/delay fields and writable primitive result.
// API: M:android.animation.AnimatorSet#isRunning()
#[no_mangle]
pub unsafe extern "C" fn native_animator_set_sdk_running(value:*const Reference,out:*mut bool)->*mut c_void{
    finish(receiver(value).map(|same|out.write(AnimatorSet::is_running(&same))))
}

/// Adds the actual child node; the caller discards the original Builder.
/// # Safety
/// Both original API leases remain valid through RETURN on their owning Looper.
// API: M:android.animation.AnimatorSet#play(android.animation.Animator)
#[no_mangle]
pub unsafe extern "C" fn native_animator_set_sdk_play_value(set: *const Reference,
    child: *const Reference) -> *mut c_void {
    finish((|| {
        use crate::native_value_animator::{animator_inflater::{Animator, from_api_reference}, object_animator, value_sdk};
        let set = receiver(set)?;
        let child = child.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let animator = if let Some(object) = object_animator::owner_for_reference(child) {
            Animator::from_object(object)
        } else if let Some(inflated) = from_api_reference(child).filter(|value| value.object_base().is_some()) {
            inflated
        } else {
            Animator::from_value(value_sdk::owner(child)?)
        };
        set.lock().unwrap_or_else(std::sync::PoisonError::into_inner).play(&animator);
        Ok(())
    })())
}

/// Same start call with the real APP target and enclosing source retained by
/// AnimationHandler through the last frame and child/listener retirement.
/// # Safety
/// The supplied bound source and complete target stay live on this Looper.
// API: M:android.animation.Animator#start()
#[no_mangle]
pub unsafe extern "C" fn native_animator_set_sdk_start_rooted(set: *const Reference,
    root: *const Reference, source: *const SourceBinding) -> *mut c_void {
    finish((|| {
        let set = receiver(set)?;
        let source = crate::native_value_animator::value_sdk::source_for_start(root, source)?;
        AnimatorSet::start_rooted(&set, true, &source)
    })())
}

/// Same duration override, including rejection of negative durations.
/// # Safety
/// Original Set reference on its owning Looper.
// API: M:android.animation.AnimatorSet#setDuration(long)
#[no_mangle]
pub unsafe extern "C" fn native_animator_set_sdk_duration(set: *const Reference,
    duration: i64) -> *mut c_void {
    finish((|| {
        let set = receiver(set)?;
        if duration < 0 {
            use native_utf16::EncodeUtf16 as _;
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &format!("Animators cannot have negative duration: {duration}").to_utf16_vec())));
        }
        set.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_duration(duration);
        Ok(())
    })())
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static LISTENER_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
