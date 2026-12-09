// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ObjectAnimator's original PVH/weak-target subclass over the shared ValueAnimator owner.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_value_animator::object_abi::{AcquireTarget, FloatProperty, Get, IntProperty, Listener, Set};
use crate::native_value_animator::animator_inflater::{PropertyValue, ValueType};
use native_application_abi::{Reference,SourceLease};
use native_handler_runtime::{CallbackFailure, LooperError};
use crate::native_handler_runtime_owner::OwnerLocalValue;
use crate::native_animation_handler::{AutoCancelKey,ObjectAnimatorCallback};
use std::{any::Any, ffi::c_void, sync::{Arc, Mutex, Weak}};

struct LocalProperty {
    callbacks:Reference,
    acquire:AcquireTarget,
    operations:PropertyOperations,
    name:Option<Vec<u16>>,
    verify_name: bool,
    original_target:usize,
}
#[derive(Clone,Copy)]
enum PropertyOperations{
    Float { get: Get<f32>, set: Set<f32> },
    Int { get: Get<i32>, set: Set<i32> },
}
#[derive(Clone)]
struct Property(OwnerLocalValue<LocalProperty>);
impl Property {
    unsafe fn new_target(target:&FloatProperty<'_>)->Result<Self,CallbackFailure>{
        Self::new_parts(target.callbacks.clone(), target.acquire_target,
            PropertyOperations::Float{get:target.get,set:target.set},
            target.name,target.name_length,target.original_target, true)
    }
    unsafe fn new(property:FloatProperty)->Result<Self,CallbackFailure>{
        Self::new_parts(property.callbacks, property.acquire_target,
            PropertyOperations::Float{get:property.get,set:property.set},
            property.name,property.name_length,property.original_target, false)
    }
    unsafe fn new_int(property:IntProperty)->Result<Self,CallbackFailure>{
        Self::new_parts(property.callbacks, property.acquire_target,
            PropertyOperations::Int{get:property.get,set:property.set},
            property.name,property.name_length,property.original_target, false)
    }
    unsafe fn new_parts(callbacks:Reference,
        acquire:AcquireTarget,
        operations:PropertyOperations,name_pointer:*const u16,name_length:usize,
        original_target:usize, verify_name: bool)->Result<Self,CallbackFailure>{
        let mut name=Vec::new();
        name.try_reserve_exact(name_length).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        if !name_pointer.is_null(){
            name.extend_from_slice(std::slice::from_raw_parts(name_pointer,name_length));
        }else if name_length!=0{
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,
                "NativeBoundary: null Property name with a nonzero length")));
        }
        OwnerLocalValue::bind(LocalProperty {
            callbacks, acquire, operations, name: (!name_pointer.is_null()).then_some(name),
            verify_name, original_target,
        }, None).map(Self).map_err(|_| CallbackFailure::new(LooperError::WrongThread))
    }

    fn with<R>(&self, call: impl FnOnce(&LocalProperty) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        self.0.with(call).map_err(CallbackFailure::new)?
    }

    fn target(&self) -> Result<Option<Reference>, CallbackFailure> {
        self.with(|property| unsafe {
            let mut present = false;
            let mut output = std::mem::MaybeUninit::uninit();
            let failure = (property.acquire)(property.callbacks.as_ptr(), &mut present, output.as_mut_ptr());
            if !failure.is_null() { return Err(CallbackFailure::from_owned_handle(failure)); }
            Ok(present.then(|| output.assume_init()))
        })
    }
    fn get(&self, target: &Reference) -> Result<PropertyValue, CallbackFailure> {
        self.with(|property| unsafe {
            let data = property.callbacks.as_ptr();
            let object = target.as_ptr();
            match property.operations {
                PropertyOperations::Int { get, .. } => {
                    let mut value = 0;
                    let failure = get(data, object, &mut value);
                    if failure.is_null() { Ok(PropertyValue::Int(value)) }
                    else { Err(CallbackFailure::from_owned_handle(failure)) }
                }
                PropertyOperations::Float { get, .. } => {
                    let mut value = 0.0;
                    let failure = get(data, object, &mut value);
                    if failure.is_null() { Ok(PropertyValue::Float(value)) }
                    else { Err(CallbackFailure::from_owned_handle(failure)) }
                }
            }
        })
    }
    fn set(&self, target: &Reference, value: PropertyValue) -> Result<(), CallbackFailure> {
        self.with(|property| unsafe {
            let data = property.callbacks.as_ptr();
            let object = target.as_ptr();
            let failure = match (property.operations, value) {
                (PropertyOperations::Float { set, .. }, PropertyValue::Float(value)) => set(data, object, value),
                (PropertyOperations::Int { set, .. }, PropertyValue::Int(value)) => set(data, object, value),
                _ => unreachable!("typed Property/PVH are constructed together"),
            };
            if failure.is_null() { Ok(()) }
            else { Err(CallbackFailure::from_owned_handle(failure)) }
        })
    }
}

#[allow(dead_code)]
pub(in crate::native_value_animator) struct ObjectAnimator {
    property: Option<Property>,
    typed_missing_start:bool,
    auto_cancel:bool,
    same:Weak<Owner>,
    pub(in crate::native_value_animator) values: Vec<crate::native_value_animator::animator_inflater::PropertyValuesHolder>,
    listener: Option<Listener>,
    pub(in crate::native_value_animator) base: Arc<crate::native_value_animator::value_animator::ValueAnimator>,
    pub(in crate::native_value_animator) changing_configurations: u32,
    pub(in crate::native_value_animator) property_name: Option<String>,
    pub(in crate::native_value_animator) target: Option<Weak<dyn Any + Send + Sync>>,
    state_target: Option<Weak<dyn crate::native_value_animator::state_list_animator::StateListAnimatorTarget>>,
    // Duration-scale state is never stored here: ValueAnimator's original process field is shared.
}

impl ObjectAnimator {
    pub(in crate::native_value_animator) fn new() -> Self {
        let _ = crate::native_value_animator::duration_scale();
        Self { property: None, typed_missing_start:false,auto_cancel:false,same:Weak::new(),
            values: Vec::new(), listener: None,
            base: crate::native_value_animator::value_animator::ValueAnimator::new(),
            changing_configurations: 0, property_name: None,
            target: None, state_target:None }
    }
    pub(in crate::native_value_animator) fn clone_unstarted(&self) -> Self {
        Self { property: self.property.clone(),typed_missing_start:self.typed_missing_start,
            auto_cancel:self.auto_cancel,same:Weak::new(),values: self.values.clone(),
            listener: self.listener.clone(), base: self.base.clone_unstarted(),
            changing_configurations: self.changing_configurations,
            property_name: self.property_name.clone(), target: self.target.clone(), state_target:self.state_target.clone() }
    }
    pub(in crate::native_value_animator) fn bind(mut owner: Self) -> Arc<Owner> {
        let owner = Arc::new_cyclic(|same| {owner.same=same.clone();Owner(Mutex::new(owner))});
        let subclass: Arc<dyn crate::native_value_animator::value_animator::ValueAnimatorSubclass> = owner.clone();
        owner.lock().unwrap().base.set_subclass(Arc::downgrade(&subclass));
        owner
    }
    pub(in crate::native_value_animator) fn set_target(owner: &Arc<Owner>, target: Option<&Arc<dyn Any + Send + Sync>>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let (old, base) = { let object = owner.lock().unwrap();
            (object.target.as_ref().and_then(Weak::upgrade), object.base.clone()) };
        let same = match (old.as_ref(), target) {
            (None, None) => true,
            (Some(a), Some(b)) => std::ptr::eq(Arc::as_ptr(a).cast::<()>(), Arc::as_ptr(b).cast::<()>()),
            _ => false,
        };
        if !same {
            if base.is_started() { base.cancel()?; }
            { let mut fields=owner.lock().unwrap();fields.target = target.map(Arc::downgrade);fields.state_target=None; }
            base.reset_initialized();
        }
        Ok(())
    }
    pub(in crate::native_value_animator) fn set_state_list_target(owner:&Arc<Owner>,target:Option<Arc<dyn crate::native_value_animator::state_list_animator::StateListAnimatorTarget>>)
        ->Result<(),CallbackFailure>{
        let erased=target.as_ref().map(|target|target.clone().animator_target());
        Self::set_target(owner,erased.as_ref())?;
        owner.lock().unwrap().state_target=target.as_ref().map(Arc::downgrade);
        Ok(())
    }
    /// Same setTarget identity/cancel/store/reset sequence, with the actual
    /// target class's finite named declaration replacing VM method lookup.
    pub(in crate::native_value_animator) unsafe fn set_declared_float_target(owner:&Arc<Owner>,input:Option<&FloatProperty<'_>>)
        ->Result<(),CallbackFailure>{
        let incoming=input.map(|input|Property::new_target(input)).transpose()?;
        let (prior,opaque,base)={let object=owner.lock().unwrap();
            if incoming.is_some() && object.values.iter().any(|value| value.value_type() != ValueType::Float) {
                return Err(native_throwable_sdk::class_cast_message(Some(
                    &"The XML animator does not produce a Float property value".to_utf16_vec())));
            }
            (object.property.clone(),object.target.as_ref().and_then(Weak::upgrade),object.base.clone())};
        let prior_target=prior.as_ref().map(|property|property.target()).transpose()?.flatten();
        let next_target=incoming.as_ref().map(|property|property.target()).transpose()?.flatten();
        let same=match (prior_target.as_ref(),next_target.as_ref()){
            (None,None)=>opaque.is_none(),
            (Some(_),Some(_))=>prior.as_ref().unwrap().with(|value| Ok(value.original_target))?
                ==incoming.as_ref().unwrap().with(|value| Ok(value.original_target))?,
            _=>false,
        };
        if !same{
            if base.is_started(){base.cancel()?;}
            {
                let mut object=owner.lock().unwrap();
                let missing=object.values.iter().any(|value|value.needs_target_start());
                let old=std::mem::replace(&mut object.property,incoming);object.target=None;
                object.typed_missing_start=missing;drop(object);drop(old);
            }
            base.reset_initialized();
        }
        Ok(())
    }
}
impl crate::native_value_animator::value_animator::ValueAnimatorSubclass for Owner {
    fn clear_target(&self)->Result<(),CallbackFailure>{
        let owner=self.lock().unwrap().same.upgrade().expect("active original ObjectAnimator");
        ObjectAnimator::set_state_list_target(&owner,None)
    }
    fn original_api_reference(&self)->Option<Reference>{
        let same=self.lock().unwrap_or_else(std::sync::PoisonError::into_inner).same.upgrade()?;
        Some(unsafe { Reference::from_class_parts(Arc::into_raw(same).cast(),retain,release, REFERENCE_CLASS.identity()) })
    }
    fn animated_value(&self)->Option<crate::native_value_animator::animator_inflater::PropertyValue>{
        self.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values.first()
            .map(|value|value.animated_value())
    }
    fn object_animator(&self)->Option<Arc<dyn ObjectAnimatorCallback>>{
        self.lock().unwrap_or_else(std::sync::PoisonError::into_inner).same.upgrade()
            .map(|owner|owner as Arc<dyn ObjectAnimatorCallback>)
    }
    fn init_animation(&self)->Result<(),CallbackFailure>{
        let (resolver,target)={let object=self.lock().unwrap();
            (object.state_target.as_ref().and_then(Weak::upgrade),object.target.as_ref().and_then(Weak::upgrade))};
        if let (Some(resolver),Some(target))=(resolver,target){
            let count=self.lock().unwrap().values.len();
            for index in 0..count{
                let (name,kind,missing)={let object=self.lock().unwrap();let holder=&object.values[index];
                    (holder.name.clone(),holder.value_type(),holder.needs_target_start())};
                let property=resolver.animator_property(name.as_deref())?;
                if property.value_type()!=kind{return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,"ObjectAnimator typed property value type differs from resource")));}
                self.lock().unwrap().values[index].property=Some(property);
                if missing{
                    let start=property.get_value(target.as_ref())?;
                    let mut fields=self.lock().unwrap();let holder=&mut fields.values[index];
                    match start{
                        PropertyValue::Float(value)=>holder.setup_float_start(value),
                        PropertyValue::Int(value)=>holder.setup_int_start(value),
                        PropertyValue::Path(value)=>holder.setup_path_start(value),
                    }
                }
            }
        }

        let (property,missing)={
            let fields=self.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.property.clone(),fields.typed_missing_start)
        };
        if let Some(property)=property{
            property.with(|local| {
                if local.verify_name
                    &&self.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values.iter()
                        .any(|value|!value.matches_name(local.name.as_deref())){
                    return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                        "NativeBoundary: loaded named animator has an unpaired target declaration")));
                }
                Ok(())
            })?;
            if let Some(target)=property.target()? {
                if missing{
                    let value=property.get(&target)?;
                    let mut fields=self.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    for holder in &mut fields.values{
                        match &value{PropertyValue::Float(value)=>holder.setup_float_start(*value),
                            PropertyValue::Int(value)=>holder.setup_int_start(*value),
                            PropertyValue::Path(_)=>unreachable!("APP typed properties are primitive")};
                    }
                }
            }
        }
        Ok(())
    }
    fn animate_value(&self, animator: &Arc<crate::native_value_animator::value_animator::ValueAnimator>, fraction: f32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let (property, has_target, target, has_values) = {
            let object = self.lock().unwrap();
            (object.property.clone(), object.target.is_some(), object.target.as_ref().and_then(Weak::upgrade),
                !object.values.is_empty())
        };
        if let Some(property)=property{
            let Some(target)=property.target()? else{animator.cancel()?;return Ok(());};
            animator.animate_value_base(fraction, has_values, |fraction| {
                let mut fields=self.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                for value in &mut fields.values{value.calculate_value(fraction)?;}
                Ok(())
            })?;
            let count=self.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values.len();
            for index in 0..count{
                let value=self.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .values[index].animated_value();
                property.set(&target, value)?;
            }
            return Ok(());
        }
        if has_target && target.is_none() { animator.cancel()?; return Ok(()); }
        // The same promoted target survives the whole super call, including
        // arbitrary synchronous update listeners, and all following setters.
        animator.animate_value_base(fraction, has_values, |fraction| {
            let mut fields=self.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for value in &mut fields.values { value.calculate_value(fraction)?; }
            Ok(())
        })?;
        let count=self.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values.len();
        if count == 0 { return Err(native_throwable_sdk::null_pointer_failure()); }
        let target = target.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        for index in 0..count {
            let (property, value) = self.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .values[index].target_value()?;
            property.set_value(target.as_ref(), value)?;
        }
        Ok(())
    }
}
impl ObjectAnimatorCallback for Owner{
    fn auto_cancel_enabled(&self)->bool{
        self.lock().unwrap_or_else(std::sync::PoisonError::into_inner).auto_cancel
    }
    fn auto_cancel_key(&self)->Result<AutoCancelKey,CallbackFailure>{
        let (property, names, target)={
            let object=self.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let names = if object.property.is_none() {
                object.values.iter().map(|value| value.property_name_units()).collect()
            } else { Vec::new() };
            (object.property.clone(), names, object.target.as_ref().and_then(Weak::upgrade))
        };
        if let Some(property)=property{
            let target=property.target()?;
            let target_source = target.map(|target| {
                OwnerLocalValue::bind(target, None)
                    .map(|target| SourceLease::Rust(Arc::new(target)))
                    .map_err(|_| CallbackFailure::new(LooperError::WrongThread))
            }).transpose()?;
            property.with(|local| Ok(AutoCancelKey{
                target:if target_source.is_some(){local.original_target}else{0},
                names:vec![local.name.clone()],
                target_source,
            }))
        }else{
            Ok(AutoCancelKey{
                target:target.as_ref().map_or(0,|target|Arc::as_ptr(target).cast::<()>() as usize),
                names,
                target_source:target.map(SourceLease::Rust),
            })
        }
    }
    fn cancel_for_auto_cancel(&self)->Result<(),CallbackFailure>{
        let base=self.lock().unwrap_or_else(std::sync::PoisonError::into_inner).base.clone();
        base.cancel()
    }
}
// This local owner contains the original single field mutex. It adds no state,
// allocation or callback layer; the original Arc directly owns this object.
// Naming the local owner permits its original foreign Callback implementation.
pub(in crate::native_value_animator) struct Owner(Mutex<ObjectAnimator>);
impl Owner {
    pub(in crate::native_value_animator) fn lock(&self) -> std::sync::LockResult<std::sync::MutexGuard<'_, ObjectAnimator>> {
        self.0.lock()
    }
}
/// Same original ObjectAnimator allocation for internal Framework consumers.
/// It does not expose a foreign Rust target or substitute animation template.
#[derive(Clone)]
pub struct PlatformObjectAnimator(Arc<Owner>);
impl PlatformObjectAnimator {
    /// Original six named Int PVHs are fully constructed before the animator.
    /// Their reflective setup/setters remain deferred until actual start.
    pub fn of_int_properties(names:&[&str],start:i32,end:i32)->Result<Self,CallbackFailure>{
        let mut holders=Vec::new();holders.try_reserve_exact(names.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        for name in names{
            holders.push(crate::native_value_animator::animator_inflater::PropertyValuesHolder::ints(
                Some((*name).to_owned()), &[start, end],
            )?);
        }
        let mut animator=ObjectAnimator::new();animator.values=holders;Ok(Self(ObjectAnimator::bind(animator)))
    }
    /// Original null-target, named float pair used by the default fade objects.
    pub fn of_float_property(name:&str,start:f32,end:f32)->Result<Self,CallbackFailure>{
        let mut animator=ObjectAnimator::new();animator.property_name=Some(name.to_owned());
        animator.values.try_reserve_exact(1).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        animator.values.push(crate::native_value_animator::animator_inflater::PropertyValuesHolder::floats(
            Some(name.to_owned()), &[start, end],
        )?);
        Ok(Self(ObjectAnimator::bind(animator)))
    }
    fn base(&self)->Arc<crate::native_value_animator::value_animator::ValueAnimator>{self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).base.clone()}
    /// Original clone creates a new animator/base/PVH array; retain-clone does not.
    pub fn clone_original(&self)->Self{let cloned=self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone_unstarted();
        Self(ObjectAnimator::bind(cloned))}
    /// Original duration validation/assignment on the SAME base.
    pub fn set_duration(&self,value:i64)->Result<(),CallbackFailure>{self.base().set_duration(value)}
    /// Original selected nonnegative start-delay field assignment.
    pub fn set_start_delay(&self,value:i64){self.base().set_start_delay(value);}
    /// Same original nullable interpolator; null follows the real Linear branch.
    pub fn set_interpolator(&self,value:Option<native_interpolator_client::Interpolator>){self.base().set_interpolator(value);}
    /// Cancel the actual current registration, not a local running flag.
    pub fn cancel(&self)->Result<(),CallbackFailure>{self.base().cancel()}
    /// End the original animator, including actual final calculation/listeners.
    pub fn end(&self)->Result<(),CallbackFailure>{self.base().end()}
}
unsafe extern "C" fn retain(owner: *const c_void) { Arc::increment_strong_count(owner.cast::<Owner>()); }
unsafe extern "C" fn release(owner: *const c_void) { Arc::decrement_strong_count(owner.cast::<Owner>()); }

/// The inherited API's SAME Frame-issued ObjectAnimator receiver. The
/// borrowed public input continues to retain this complete subclass during
/// the synchronous base operation; no Any/TypeId or APP layout is consulted.
pub(in crate::native_value_animator) unsafe fn base_for_reference(value:&Reference)->Option<Arc<crate::native_value_animator::value_animator::ValueAnimator>>{
    let object = owner_for_reference(value)?;
    let base = object.lock().unwrap_or_else(std::sync::PoisonError::into_inner).base.clone();
    Some(base)
}

pub(in crate::native_value_animator) unsafe fn owner_for_reference(value: &Reference) -> Option<Arc<Owner>> {
    if !value.has_class(REFERENCE_CLASS.identity()) {
        return None;
    }
    let owner = value.as_ptr().cast::<Owner>();
    Arc::increment_strong_count(owner);
    Some(Arc::from_raw(owner))
}
pub(in crate::native_value_animator) fn start_original(owner:&Arc<Owner>,original:SourceLease)->Result<(),CallbackFailure>{
    start_original_pulsing(owner,original,true)
}
pub(in crate::native_value_animator) fn start_original_pulsing(owner:&Arc<Owner>,original:SourceLease,pulse:bool)->Result<(),CallbackFailure>{
    struct ActiveObject{_owner:Arc<Owner>,_original:SourceLease}
    crate::native_animation_handler::AnimationHandler::get_instance()?.auto_cancel_based_on(owner.as_ref())?;
    let base=owner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).base.clone();
    let source=SourceLease::Rust(Arc::new(ActiveObject{_owner:owner.clone(),_original:original}));
    if pulse{base.start(&source)}else{base.start_without_pulsing(&source)}
}
pub(in crate::native_value_animator) unsafe fn start_for_reference(value:&Reference,original:SourceLease)->Option<Result<(),CallbackFailure>>{
    let owner = owner_for_reference(value)?;
    Some(start_original(&owner,original))
}

/// # Safety
/// Inputs transfer their reference ownership; values are borrowed synchronously, non-null.
/// This creates an unstarted animator and never reports frame scheduling or animation completion.
// API: M:android.animation.ObjectAnimator#ofFloat(T,android.util.Property<T,java.lang.Float>,float...)
#[no_mangle]
pub unsafe extern "C" fn native_object_animator_float_create(property: FloatProperty,
    values: *const f32, length: usize,output:*mut Reference) -> *mut c_void {
    let result=(||{
        let mut animator=ObjectAnimator::new();
        let property=Property::new(property)?;
        if length==0{return Err(native_throwable_sdk::array_index_out_of_bounds_message(
            Some(&"length=0; index=0".to_utf16_vec())));}
        if values.is_null(){return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,"NativeBoundary: nonempty FloatProperty values have a null payload")));}
        let values=std::slice::from_raw_parts(values,length);
        let holder = crate::native_value_animator::animator_inflater::PropertyValuesHolder::floats(None, values)?;
        let bad=if length==1{values[0].is_nan()}else{values[1..].iter().any(|value|value.is_nan())};
        if bad{crate::native_log_output::warning(crate::native_log_output::MAIN,"Animator","Bad value (NaN) in float animator");}
        animator.typed_missing_start=length==1;
        animator.property=Some(property);
        animator.values.try_reserve_exact(1).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        animator.values.push(holder);
        let owner=ObjectAnimator::bind(animator);
        output.write(unsafe { Reference::from_class_parts(Arc::into_raw(owner).cast(),retain,release, REFERENCE_CLASS.identity()) });
        Ok::<_,CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original typed IntProperty constructor on the SAME ObjectAnimator/PVH owner.
/// # Safety
/// Same constructor-issued weak target/callback ownership contract as ofFloat;
/// borrowed integer values are copied before returning, including one endpoint.
// API: M:android.animation.ObjectAnimator#ofInt(T,android.util.Property<T,java.lang.Integer>,int...)
#[no_mangle]
pub unsafe extern "C" fn native_object_animator_int_create(property:IntProperty,
    values:*const i32,length:usize,output:*mut Reference)->*mut c_void{
    create_integer_animator(property, values, length, output, false)
}

/// Original ObjectAnimator.ofArgb using the same typed property's PVH.
/// # Safety
/// Original weak target and callbacks are paired with this owning Looper.
// API: M:android.animation.ObjectAnimator#ofArgb(T,android.util.Property<T,java.lang.Integer>,int...)
#[no_mangle]
pub unsafe extern "C" fn native_object_animator_argb_create(property: IntProperty,
    values: *const i32, length: usize, output: *mut Reference) -> *mut c_void {
    create_integer_animator(property, values, length, output, true)
}

unsafe fn create_integer_animator(property: IntProperty, values: *const i32, length: usize,
    output: *mut Reference, argb: bool) -> *mut c_void {
    let result=(||{
        let mut animator=ObjectAnimator::new();
        let property=Property::new_int(property)?;
        if length==0{return Err(native_throwable_sdk::array_index_out_of_bounds_message(
            Some(&"length=0; index=0".to_utf16_vec())));}
        if values.is_null(){return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,"NativeBoundary: nonempty IntProperty values have a null payload")));}
        let values=std::slice::from_raw_parts(values,length);
        animator.typed_missing_start=length==1;animator.property=Some(property);
        animator.values.try_reserve_exact(1).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        let holder = if argb {
            crate::native_value_animator::animator_inflater::PropertyValuesHolder::argb(values)?
        } else {
            crate::native_value_animator::animator_inflater::PropertyValuesHolder::ints(None, values)?
        };
        animator.values.push(holder);
        let owner=ObjectAnimator::bind(animator);
        output.write(unsafe { Reference::from_class_parts(Arc::into_raw(owner).cast(),retain,release, REFERENCE_CLASS.identity()) });Ok::<_,CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// # Safety
/// Same owner-issued animator; no APP operation runs under its field lock.
// API: M:android.animation.ObjectAnimator#setAutoCancel(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_object_animator_set_auto_cancel(owner:*const c_void,value:bool){
    (*owner.cast::<Owner>()).lock().unwrap_or_else(std::sync::PoisonError::into_inner).auto_cancel=value;
}
/// # Safety
/// Same original serialized animator/Looper owner.
// API: M:android.animation.ValueAnimator#setStartDelay(long)
#[no_mangle]
pub unsafe extern "C" fn native_object_animator_set_start_delay(owner:*const c_void,delay:i64){
    let base=(*owner.cast::<Owner>()).lock().unwrap_or_else(std::sync::PoisonError::into_inner).base.clone();
    base.set_start_delay(delay);
}
/// # Safety
/// Same actual ObjectAnimator on its original Looper. Registrations retain this
/// complete subclass/property until timing/cancel/last release returns.
// API: M:android.animation.Animator#start()
#[no_mangle]
pub unsafe extern "C" fn native_object_animator_start(owner:*const c_void,root:*const Reference,
    source:*const native_application_abi::SourceBinding)->*mut c_void{
    Arc::increment_strong_count(owner.cast::<Owner>());
    let owner=Arc::from_raw(owner.cast::<Owner>());
    let result=(||{
        let original=crate::native_value_animator::value_sdk::source_for_start(root,source)?;
        start_original(&owner,original)
    })();
    result.err().map_or(std::ptr::null_mut(),|error:CallbackFailure|
        error.into_owned_handle())
}

/// # Safety
/// Owner is a retained ObjectAnimator. Only its constructing thread mutates it on this path.
// API: M:android.animation.ObjectAnimator#setDuration(long)
#[no_mangle]
pub unsafe extern "C" fn native_object_animator_set_duration(owner: *const c_void, duration: i64) -> *mut c_void {
    let base=(*owner.cast::<Owner>()).lock().unwrap_or_else(std::sync::PoisonError::into_inner).base.clone();
    base.set_duration(duration).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// # Safety
/// Owner is retained; listener transfers its owner reference. This is the first listener add.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub unsafe extern "C" fn native_object_animator_add_first_listener(owner: *const c_void, listener: Listener) {
    let mut fields = (*owner.cast::<Owner>()).lock().unwrap();
    assert!(fields.listener.is_none(), "first Animator.addListener");
    fields.listener = Some(listener);
}

/// # Safety
/// Owner is a retained ObjectAnimator on its original calling thread.
#[no_mangle]
pub unsafe extern "C" fn native_object_animator_is_started(owner: *const c_void) -> bool {
    (*owner.cast::<Owner>()).lock().unwrap().base.is_started()
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
