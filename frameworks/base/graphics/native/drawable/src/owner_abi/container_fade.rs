// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DrawableContainer's original timed alpha Runnable and same-owner callback path.
#[cfg(native_framework_libcore)]
use crate::native_choreographer;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use super::super::model::{DrawableKind,container::ContainerLocal};
use native_handler_runtime::{CallbackFailure,CallbackToken};
use native_application_abi::SourceLease;

/// The same original DrawableContainer animation Runnable. The member points
/// inward; an escaped queued action independently roots its actual Drawable.
pub struct ContainerAnimationRunnable {
    owner:Mutex<Weak<Instance>>,
    token:CallbackToken,
    class_name:Vec<u16>,
    callback:native_choreographer::RunnableCallback,
}
impl ContainerAnimationRunnable {
    pub(crate) fn new(owner:Weak<Instance>)->Arc<Self>{
        Arc::new_cyclic(|same:&Weak<Self>|Self{
            owner:Mutex::new(owner),token:CallbackToken::new(),
            class_name:std::any::type_name::<Self>().to_utf16_vec(),
            callback:unsafe{crate::native_choreographer::RunnableCallback::with_original_object(same.as_ptr().cast(),{
                let same=same.clone();move||{
                    let task=same.upgrade().ok_or_else(||failure("queued Container Runnable lost its rooted allocation"))?;
                    task.run()
                }
            })},
        })
    }
    pub(crate) fn bind(&self,owner:&Arc<Instance>){*self.owner.lock().unwrap()=Arc::downgrade(owner);}
    /// Actual same Runnable Handler identity, allocated once.
    pub fn callback_token(&self)->CallbackToken{self.token}
    /// Immutable actual Native declaration descriptor; never a guessed Java synthetic name.
    pub fn class_name_utf16(&self)->&[u16]{&self.class_name}
    /// The same action used by Choreographer post/remove.
    pub fn choreographer_callback(&self)->&crate::native_choreographer::RunnableCallback{&self.callback}
    /// Independent original same Drawable/code root for a queued escape.
    pub fn source_root(&self)->Result<SourceLease,CallbackFailure>{
        let owner=self.owner.lock().unwrap().upgrade();
        owner.map(|owner|SourceLease::Rust(owner)).ok_or_else(||failure("Container Runnable lost same Drawable source"))
    }
    /// Original Runnable.run: animate(true), then invalidateSelf only on return.
    /// # Safety
    /// The existing original View/Looper invokes this action on its owning UI
    /// thread with its independent same Drawable/code root through release RETURN.
    pub unsafe fn run(&self)->Result<(),CallbackFailure>{
        let owner=self.owner.lock().unwrap().upgrade().ok_or_else(||failure("Container Runnable source retired before run"))?;
        let drawable=borrowed(&owner);
        drawable.container_animate(true)?;drawable.invalidate_self()
    }
}
fn failure(message:&str)->CallbackFailure{property_failure(super::super::DrawableError::Invalid(message.to_owned()))}
fn borrowed(owner:&Arc<Instance>)->DrawableBorrow<'_>{DrawableBorrow{handle:Arc::as_ptr(owner),lease:std::marker::PhantomData}}
fn divide(value:i32,divisor:i32)->Result<i32,CallbackFailure>{
    if divisor==0{return Err(native_throwable_sdk::arithmetic_message(Some(&"/ by zero".to_utf16_vec())));}
    Ok(value.wrapping_div(divisor))
}
/// One original animate body for constructor and published owner views. The
/// caller supplies only the actual current state's duration field read point.
pub(crate) fn animate(local:&Arc<Mutex<ContainerLocal>>,
    duration:&mut dyn FnMut(bool)->i32)->Result<(bool,i64),CallbackFailure>{
    local.lock().unwrap().has_alpha=true;
    let now=native_handler_runtime::uptime_millis()as i64;
    let mut animating=false;
    let current=local.lock().unwrap().current.clone();
    if let Some(current)=current{
        let end=local.lock().unwrap().enter_end;
        if end!=0{
            if end<=now{
                let alpha=local.lock().unwrap().alpha;borrowed(&current).set_alpha(alpha)?;
                local.lock().unwrap().enter_end=0;
            }else{
                let remaining=(end.wrapping_sub(now).wrapping_mul(255))as i32;
                let alpha=divide(remaining,duration(true))?;
                let alpha=(255i32.wrapping_sub(alpha)).wrapping_mul(local.lock().unwrap().alpha).wrapping_div(255);
                borrowed(&current).set_alpha(alpha)?;animating=true;
            }
        }
    }else{local.lock().unwrap().enter_end=0;}
    let last=local.lock().unwrap().last.clone();
    if let Some(last)=last{
        let end=local.lock().unwrap().exit_end;
        if end!=0{
            if end<=now{
                borrowed(&last).set_visible(false,false)?;
                let retired=local.lock().unwrap().last.take();drop(retired);
                local.lock().unwrap().last_index=None;local.lock().unwrap().exit_end=0;
            }else{
                let remaining=(end.wrapping_sub(now).wrapping_mul(255))as i32;
                let alpha=divide(remaining,duration(false))?;
                let alpha=alpha.wrapping_mul(local.lock().unwrap().alpha).wrapping_div(255);
                borrowed(&last).set_alpha(alpha)?;animating=true;
            }
        }
    }else{local.lock().unwrap().exit_end=0;}
    Ok((animating,now))
}

pub(crate) unsafe fn forward_schedule(parent:Arc<Instance>,who:*const c_void,
    task:Arc<ContainerAnimationRunnable>,when:Option<i64>)->Result<(),CallbackFailure>{
    let (kind,local)={let parent=parent.lock().unwrap();
        (parent.constant.kind.clone(),parent.container_local.clone())};
    let forward=match kind{
        DrawableKind::LiveContainer(_)=>local.and_then(|local|local.lock().unwrap().current.clone())
            .map_or(false,|current|Arc::as_ptr(&current).cast::<c_void>()==who),
        DrawableKind::Layer(_)|DrawableKind::Ripple(_)|DrawableKind::Wrapper{..}|DrawableKind::PlainWrapper|DrawableKind::ScrollBar
            |DrawableKind::NativeAnimatedVector(_)|DrawableKind::LiveAdaptive(_)=>true,
        _=>return Err(failure("this parent Drawable Runnable callback is not paired")),
    };
    if !forward{return Ok(());}
    let callback=parent.lock().unwrap().background_callback();
    if let Some(callback)=callback{
        let who=Arc::as_ptr(&parent).cast();
        let result=match when{Some(when)=>callback.schedule(who,task,when),None=>callback.unschedule(who,task)};
        return result;
    }Ok(())
}
impl DrawableBorrow<'_>{
    /// Same resident Drawable allocation, used only as its original queued token root.
    pub fn source_lease(&self)->SourceLease{SourceLease::Rust(self.retained_object())}
    pub(super) fn container_local(&self)->Arc<Mutex<ContainerLocal>>{
        self.instance().lock().unwrap().container_local.as_ref().expect("actual Container local fields").clone()
    }
    pub(super) fn container_animate(&self,schedule:bool)->Result<(),CallbackFailure>{
        let local=self.container_local();
        let (animating,now)=animate(&local,&mut|enter|{
            let state=self.instance().lock().unwrap().selector_state();let state=state.lock().unwrap();
            if enter{state.enter_fade}else{state.exit_fade}
        })?;
        if schedule&&animating{
            let task=local.lock().unwrap().runnable.clone().expect("selectDrawable issued its actual Runnable");
            self.schedule_container_task(task,Some(now.wrapping_add(1000/60)))?;
        }Ok(())
    }
    pub(super) fn schedule_container_task(&self,task:Arc<ContainerAnimationRunnable>,when:Option<i64>)->Result<(),CallbackFailure>{
        let callback=self.instance().lock().unwrap().background_callback();
        match callback{Some(callback)=>unsafe{match when{Some(when)=>callback.schedule(self.handle.cast(),task,when),None=>callback.unschedule(self.handle.cast(),task)}},None=>Ok(())}
    }
}

impl DrawableBorrow<'_>{
    fn container_duration(&self,enter:bool)->i32{
        let state=self.instance().lock().unwrap().selector_state();let state=state.lock().unwrap();
        if enter{state.enter_fade}else{state.exit_fade}
    }
    pub(super) fn container_select(&self,index:Option<usize>)->Result<bool,CallbackFailure>{
        if self.instance().lock().unwrap().selected==index{return Ok(false);}
        let now=native_handler_runtime::uptime_millis()as i64;
        let local=self.container_local();
        if self.container_duration(false)>0{
            let last=local.lock().unwrap().last.clone();
            if let Some(last)=last{borrowed(&last).set_visible(false,false)?;}
            let current=local.lock().unwrap().current.clone();
            if let Some(current)=current{
                let retired=std::mem::replace(&mut local.lock().unwrap().last,Some(current));drop(retired);
                let index=self.instance().lock().unwrap().selected;local.lock().unwrap().last_index=index;
                let end=now.wrapping_add(i64::from(self.container_duration(false)));local.lock().unwrap().exit_end=end;
            }else{
                let retired=local.lock().unwrap().last.take();drop(retired);
                local.lock().unwrap().last_index=None;local.lock().unwrap().exit_end=0;
            }
        }else{
            let current=local.lock().unwrap().current.clone();
            if let Some(current)=current{borrowed(&current).set_visible(false,false)?;}
        }
        let parent=self.retained_object();let state=parent.lock().unwrap().selector_state();
        let count=state.lock().unwrap().children.len();
        if let Some(index)=index.filter(|index|*index<count){
            let current=self.container_child(&state,&parent,index)?;
            let retired=std::mem::replace(&mut local.lock().unwrap().current,Some(current.clone()));drop(retired);
            parent.lock().unwrap().selected=Some(index);
            if self.container_duration(true)>0{
                let end=now.wrapping_add(i64::from(self.container_duration(true)));local.lock().unwrap().enter_end=end;
            }
            let state=parent.lock().unwrap().selector_state();let callback=state.lock().unwrap().callback_state.clone();
            super::super::DrawableInstance::selector_set_current_callback(&callback,Some(&current));
            self.container_initialize_child(&parent,&current)?;
        }else{
            let retired=local.lock().unwrap().current.take();drop(retired);parent.lock().unwrap().selected=None;
            let state=parent.lock().unwrap().selector_state();let callback=state.lock().unwrap().callback_state.clone();
            super::super::DrawableInstance::selector_set_current_callback(&callback,None);
        }
        let active={let local=local.lock().unwrap();local.enter_end!=0||local.exit_end!=0};
        if active{
            let old=local.lock().unwrap().runnable.clone();
            if let Some(task)=old{self.schedule_container_task(task,None)?;}
            else{let task=ContainerAnimationRunnable::new(Arc::downgrade(&parent));local.lock().unwrap().runnable=Some(task);}
            self.container_animate(true)?;
        }
        self.invalidate_self()?;Ok(true)
    }
    pub(super) fn container_set_alpha(&self,alpha:i32)->Result<(),CallbackFailure>{
        let local=self.container_local();
        let changed={let local=local.lock().unwrap();!local.has_alpha||local.alpha!=alpha};
        if changed{
            {let mut local=local.lock().unwrap();local.has_alpha=true;local.alpha=alpha;}
            let current=local.lock().unwrap().current.clone();
            if let Some(current)=current{
                if local.lock().unwrap().enter_end==0{borrowed(&current).set_alpha(alpha)?;}
                else{self.container_animate(false)?;}
            }
        }Ok(())
    }
    pub(super) fn container_jump(&self)->Result<(),CallbackFailure>{
        let local=self.container_local();let mut changed=false;
        let last=local.lock().unwrap().last.clone();
        if let Some(last)=last{
            borrowed(&last).jump_to_current_state()?;
            let retired=local.lock().unwrap().last.take();drop(retired);local.lock().unwrap().last_index=None;changed=true;
        }
        let current=local.lock().unwrap().current.clone();
        if let Some(current)=current{
            borrowed(&current).jump_to_current_state()?;
            let has_alpha=local.lock().unwrap().has_alpha;
            if has_alpha{let alpha=local.lock().unwrap().alpha;borrowed(&current).set_alpha(alpha)?;}
        }
        {let mut local=local.lock().unwrap();if local.exit_end!=0{local.exit_end=0;changed=true;}
            if local.enter_end!=0{local.enter_end=0;changed=true;}}
        if changed{self.invalidate_self()?;}
        let active = local.lock().unwrap().transition.as_deref().cloned();
        if let Some(active) = active {
            borrowed(&active.child).stop_animatable()?;
            local.lock().unwrap().transition = None;
            self.container_select(Some(active.to))?;
        }
        Ok(())
    }
}

impl DrawableBorrow<'_>{
    pub(crate) fn container_initialize_auto_mirrored(&self,mirrored:bool)->Result<(),CallbackFailure>{
        let kind=self.instance().lock().unwrap().constant.kind.clone();
        match kind{
            DrawableKind::LiveContainer(state)=>{
                let changed={let mut state=state.lock().unwrap();let changed=state.auto_mirrored!=mirrored;state.auto_mirrored=mirrored;changed};
                if changed{if let Some(current)=self.container_current()?{borrowed(&current).container_initialize_auto_mirrored(mirrored)?;}}Ok(())
            }
            DrawableKind::Layer(state)|DrawableKind::Ripple(state)=>{
                state.lock().unwrap().auto_mirrored=mirrored;let count=state.lock().unwrap().children.len();
                for index in 0..count{let child=state.lock().unwrap().children[index].drawable.clone();
                    if let Some(child)=child{borrowed(&child).container_initialize_auto_mirrored(mirrored)?;}}Ok(())
            }
            DrawableKind::LiveAdaptive(state)=>{
                state.lock().unwrap()._auto_mirrored=mirrored;
                for index in 0..3{if let Some(child)=self.adaptive_child(index){child.borrowed().container_initialize_auto_mirrored(mirrored)?;}}Ok(())
            }
            DrawableKind::NativeImage(state)=>{
                let (changed,patch)={let mut state=state.lock().unwrap();let changed=state.auto_mirrored!=mirrored;state.auto_mirrored=mirrored;(changed,state.is_patch)};
                if changed&&!patch{self.invalidate_self()?;}Ok(())
            }
            DrawableKind::NativeVector(state)=>{
                let changed={let mut state=state.lock().unwrap();let state=state.as_mut().expect("constructed Vector");
                    let changed=state.properties.auto_mirrored!=mirrored;state.properties.auto_mirrored=mirrored;changed};
                if changed{self.invalidate_self()?;}Ok(())
            }
            DrawableKind::Color(_)|DrawableKind::ColorStateList(_)|DrawableKind::Gradient(_)|DrawableKind::Wrapper{..}
                |DrawableKind::PlainWrapper|DrawableKind::ScrollBar|DrawableKind::NativeAnimatedVector(_)|DrawableKind::NativeShape(_)=>Ok(()),
            _=>Err(failure("this Drawable setAutoMirrored dispatch is not paired")),
        }
    }
    pub(crate) fn container_initialize_hotspot_bounds(&self,bounds:super::super::Rect)->Result<(),CallbackFailure>{
        let kind=self.instance().lock().unwrap().constant.kind.clone();
        match kind{
            DrawableKind::LiveContainer(_)=>{
                self.instance().lock().unwrap().hotspot_bounds=Some(bounds);
                if let Some(current)=self.container_current()?{borrowed(&current).container_initialize_hotspot_bounds(bounds)?;}Ok(())
            }
            DrawableKind::Layer(state)=>{
                let count=state.lock().unwrap().children.len();for index in 0..count{
                    let child=state.lock().unwrap().children[index].drawable.clone();
                    if let Some(child)=child{borrowed(&child).container_initialize_hotspot_bounds(bounds)?;}}Ok(())
            }
            DrawableKind::Wrapper{..}|DrawableKind::PlainWrapper=>{
                if let Some(child)=self.plain_child(){child.borrowed().container_initialize_hotspot_bounds(bounds)?;}Ok(())
            }
            DrawableKind::NativeAnimatedVector(_)=>{
                let child=self.instance().lock().unwrap().animated_vector_child();
                if let Some(child)=child{borrowed(&child).container_initialize_hotspot_bounds(bounds)?;}Ok(())
            }
            DrawableKind::Ripple(_)=>{
                let mut instance=self.instance().lock().unwrap();instance.hotspot_bounds=Some(bounds);instance.ripple_local.override_bounds=true;
                // Same admitted idle Ripple has no issued foreground/background/session
                // objects; their active bounds callbacks remain an explicit P1.
                let active=instance.ripple_local.active||instance.ripple_local.exiting_animation;drop(instance);
                if active{return Err(failure("active Ripple hotspot bounds callbacks are not paired"));}Ok(())
            }
            DrawableKind::ScrollBar|DrawableKind::NativeVector(_)|DrawableKind::NativeImage(_)|DrawableKind::Color(_)|DrawableKind::ColorStateList(_)
                |DrawableKind::Gradient(_)|DrawableKind::NativeShape(_)|DrawableKind::LiveAdaptive(_)=>Ok(()),
            _=>Err(failure("this Drawable setHotspotBounds dispatch is not paired")),
        }
    }
}

impl DrawableBorrow<'_>{
    pub(super) fn container_mutate(&self)->Result<(),CallbackFailure>{
        if self.instance().lock().unwrap().mutated{return Ok(());}
        let parent=self.retained_object();let old=parent.lock().unwrap().selector_state();
        let original=old.lock().unwrap().clone();
        let same=matches!(original.selection,super::super::model::container::ContainerSelection::AnimationScaleList(_));
        let state=if same{old}else{
            let mut copy=original.clone();
            let authority={let parent=parent.lock().unwrap();parent.authority.clone()};
            let authority=authority.ok_or_else(||failure("Container mutation lacks original resource authority"))?;
            copy.base=original.base.copied(None,&authority).map_err(property_failure)?;
            Arc::new(Mutex::new(copy))
        };
        let count=state.lock().unwrap().children.len();
        for index in 0..count{
            let child=state.lock().unwrap().children[index].clone();
            if let super::super::model::container::ContainerChild::Live(child)=child{borrowed(&child).mutate()?;}
        }
        let callback=state.lock().unwrap().callback_state.clone();
        super::super::DrawableInstance::selector_set_cache_target(&callback,&state);
        let mut constant=(*parent.lock().unwrap().constant).clone();constant.kind=DrawableKind::LiveContainer(state.clone());
        let retired=std::mem::replace(&mut parent.lock().unwrap().constant,Arc::new(constant));drop(retired);
        let index=parent.lock().unwrap().selected;
        if let Some(index)=index{
            let child=self.container_child(&state,&parent,index)?;
            let retired=std::mem::replace(&mut self.container_local().lock().unwrap().current,Some(child.clone()));drop(retired);
            super::super::DrawableInstance::selector_set_current_callback(&callback,Some(&child));
            self.container_initialize_child(&parent,&child)?;
        }
        let local=self.container_local();local.lock().unwrap().last_index=None;
        let retired=local.lock().unwrap().last.take();drop(retired);
        // The original base flag precedes the StateList/AnimatedStateList suffix.
        parent.lock().unwrap().mutated=true;
        let current=parent.lock().unwrap().selector_state();
        let selection=current.lock().unwrap().selection.clone();
        match selection{
            super::super::model::container::ContainerSelection::StateList(mut list)=>{
                if let Some(animated)=&mut list.animated{animated.mutate();animated.mutate();}
                else{
                    let old_rows=list.state_sets.lock().unwrap().clone();
                    let mut rows=vec![None;old_rows.len()];
                    for index in (0..old_rows.len()).rev(){rows[index]=old_rows[index].as_ref().map(|row|Arc::from(row.to_vec()));}
                    list.state_sets=Arc::new(Mutex::new(rows));list.theme_attrs=list.theme_attrs.as_ref().map(|attrs|Arc::from(attrs.to_vec()));
                }
                let retired={let mut current=current.lock().unwrap();std::mem::replace(&mut current.selection,
                    super::super::model::container::ContainerSelection::StateList(list))};drop(retired);
            }
            super::super::model::container::ContainerSelection::AnimationScaleList(mut scale)=>{
                scale.mutate();let retired={let mut current=current.lock().unwrap();std::mem::replace(&mut current.selection,
                    super::super::model::container::ContainerSelection::AnimationScaleList(scale))};drop(retired);
            }
        }
        super::progress::bind_children(&parent);Ok(())
    }
}
