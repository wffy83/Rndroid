// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ViewOutlineProvider callbacks and its three shared constant objects.
//! They populate the same AttachInfo temporary; this is not a shape registry.
use super::{construction, View, ViewReference};
use native_application_abi::{Reference, SourceLease};
use crate::native_handler_runtime_owner::OwnerLocalValue;
use std::{ffi::c_void, sync::Weak};
use crate::native_graphics_outline::Outline;
use native_handler_runtime::CallbackFailure;
use once_cell::sync::Lazy;
use std::sync::Arc;

/// The original ViewOutlineProvider object, called on the actual View owner.
pub trait ViewOutlineProvider: Send + Sync {
    /// Stable identity of the same original provider used by the setter's
    /// reference guard; a foreign wrapper returns its underlying object identity.
    fn identity(&self)->usize{self as *const Self as *const () as usize}
    /// Complete source for an independent captured provider, never a path borrow.
    fn source_root(&self)->Result<Option<Reference>,CallbackFailure>;
    /// Populates the same initially empty/alpha1 Outline. No field loan spans
    /// this call; reentry may change the temporary or provider again. Native
    /// builtins borrow this View; a foreign provider independently roots its
    /// actual parameter before exposing it outside this synchronous call.
    /// # Safety
    /// The actual receiver, provider allocation and captured data remain
    /// alive on the View's serialized Looper throughout callbacks and drop.
    unsafe fn get_outline(&self, view: &Arc<View>, outline: &Arc<Outline>)
        -> Result<(), CallbackFailure>;
}

enum Builtin { Background, Bounds, PaddedBounds }
impl ViewOutlineProvider for Builtin {
    // These three original singletons capture no View, callback or APP object.
    fn source_root(&self)->Result<Option<Reference>,CallbackFailure>{Ok(None)}
    unsafe fn get_outline(&self, view: &Arc<View>, outline: &Arc<Outline>)
        -> Result<(), CallbackFailure> {
        match self {
            Self::Background => {
                if let Some(background) = view.background() {
                    construction::with_drawable(&background, |drawable| drawable.get_outline(outline))?;
                } else {
                    let right = view.width();
                    let bottom = view.height();
                    outline.set_rect(crate::native_rect::Rect { left: 0, top: 0, right, bottom });
                    outline.set_alpha(0.0);
                }
            }
            Self::Bounds => {
                let right = view.width();
                let bottom = view.height();
                outline.set_rect(crate::native_rect::Rect { left: 0, top: 0, right, bottom });
            }
            Self::PaddedBounds => {
                // Preserve original argument evaluation: left,top,width,right,height,bottom.
                let left = view.padding()[0];
                let top = view.padding()[1];
                let right = view.width().wrapping_sub(view.padding()[2]);
                let bottom = view.height().wrapping_sub(view.padding()[3]);
                outline.set_rect(crate::native_rect::Rect { left, top, right, bottom });
            }
        }
        Ok(())
    }
}

static BACKGROUND: Lazy<Arc<dyn ViewOutlineProvider>> = Lazy::new(|| Arc::new(Builtin::Background));
static BOUNDS: Lazy<Arc<dyn ViewOutlineProvider>> = Lazy::new(|| Arc::new(Builtin::Bounds));
static PADDED_BOUNDS: Lazy<Arc<dyn ViewOutlineProvider>> = Lazy::new(|| Arc::new(Builtin::PaddedBounds));

/// Same original ViewOutlineProvider.BACKGROUND singleton, not a fresh wrapper.
pub fn background() -> Arc<dyn ViewOutlineProvider> { BACKGROUND.clone() }
/// Same original ViewOutlineProvider.BOUNDS singleton.
pub fn bounds() -> Arc<dyn ViewOutlineProvider> { BOUNDS.clone() }
/// Same original ViewOutlineProvider.PADDED_BOUNDS singleton.
pub fn padded_bounds() -> Arc<dyn ViewOutlineProvider> { PADDED_BOUNDS.clone() }

struct Local{
    instance:Reference,
    invoke:unsafe extern "C" fn(*const c_void,&crate::native_view::object_abi::Object,*const Reference)->*mut c_void,
    
}
struct Foreign{identity:usize,enclosing:Option<Weak<View>>,local:OwnerLocalValue<Local>}
struct Root{_local:OwnerLocalValue<OwnerLocalValue<Local>>,_view:ViewReference}
// API: M:android.view.View#setOutlineProvider(android.view.ViewOutlineProvider)
unsafe extern "C" fn retain_root(data:*const c_void){Arc::increment_strong_count(data.cast::<Root>());}
// API: M:android.view.View#setOutlineProvider(android.view.ViewOutlineProvider)
unsafe extern "C" fn release_root(data:*const c_void){drop(Arc::from_raw(data.cast::<Root>()));}
impl Foreign{
    unsafe fn new(input:&crate::native_view::outline_provider_abi::Provider)->Result<Arc<Self>,CallbackFailure>{
        if input.instance.as_ptr().is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
        let enclosing=input.enclosing.as_ref().map(|value|crate::native_view::object_owner::weak_view(value.object.as_reference()))
            .transpose()?;
        let local = OwnerLocalValue::bind(Local {
            instance: input.instance.clone(),
            invoke: input.get_outline,
        }, None).map_err(|_| CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))?;
        Ok(Arc::new(Self { identity: input.instance.as_ptr() as usize, enclosing, local }))
    }
}
impl ViewOutlineProvider for Foreign{
    fn identity(&self)->usize{self.identity}

    fn source_root(&self)->Result<Option<Reference>,CallbackFailure>{
        let Some(enclosing)=&self.enclosing else{return Ok(None);};
        let target=enclosing.upgrade().ok_or_else(||CallbackFailure::new(crate::native_view::ReleasedViewAllocation))?;
        let view=target.reference()?;
        let source = unsafe { SourceLease::from_reference(view.as_reference()) };
        let local = self.local.release_fence(source).map_err(CallbackFailure::new)?;
        Ok(Some(unsafe { Reference::from_raw_parts(Arc::into_raw(Arc::new(Root{_local:local,_view:view})).cast(),
            retain_root,release_root) }))
    }
    unsafe fn get_outline(&self,view:&Arc<View>,outline:&Arc<Outline>)->Result<(),CallbackFailure>{
        // This original APP provider may retain its View parameter. Obtain the
        // independent source before any owner-local borrow or foreign call.
        let view=view.reference()?;
        let source = SourceLease::from_reference(view.as_reference());
        let _fence = self.local.release_fence(source).map_err(CallbackFailure::new)?;
        let receiver = crate::native_view::object_owner::result(view);
        let outline = crate::native_graphics_outline::sdk::reference(outline);
        let failure = self.local.with(|local| (local.invoke)(local.instance.as_ptr(), &receiver, &outline))
            .map_err(CallbackFailure::new)?;
        if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
    }
}
fn same(a:&Option<Arc<dyn ViewOutlineProvider>>,b:&Option<Arc<dyn ViewOutlineProvider>>)->bool{
    match(a,b){(None,None)=>true,(Some(a),Some(b))=>a.identity()==b.identity(),_=>false}
}
impl View {
    /// Same original provider data, independently owned by the returned Arc.
    /// # Safety
    /// Use on the original View owner. Calling a captured provider additionally
    /// accepts source_root; a passive alias does not retain its enclosing UI.
    pub unsafe fn get_outline_provider(&self)->Option<Arc<dyn ViewOutlineProvider>>{
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).outline_provider.clone()
    }
    /// Original identity guard -> assignment -> invalidateOutline.
    /// # Safety
    /// Same original hierarchy/MAIN owner and actual provider. Callback capture
    /// acceptance is at invocation, with no field lock spanning a callback.
    pub unsafe fn set_outline_provider(&self,incoming:Option<Arc<dyn ViewOutlineProvider>>)->Result<(),CallbackFailure>{
        let old={
            let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if same(&fields.outline_provider,&incoming){return Ok(());}
            std::mem::replace(&mut fields.outline_provider,incoming.clone())
        };
        drop(old);
        self.invalidate_outline()
    }
}
/// # Safety
/// Original View/nullable provider on its Looper, independently resident APP code.
/// Provider capture metadata describes its SAME original enclosing allocation.
// API: M:android.view.View#setOutlineProvider(android.view.ViewOutlineProvider)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_outline_provider(view:*const Reference,
    provider:*const crate::native_view::outline_provider_abi::Provider)->*mut c_void{
    let result=(||{
        let view=crate::native_view::sdk::receiver(view)?;
        crate::native_view::object_owner::check_ui_owner(view.view())?;
        let provider=provider.as_ref().map(|value|Foreign::new(value)).transpose()?
            .map(|value|value as Arc<dyn ViewOutlineProvider>);
        view.view().set_outline_provider(provider)
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
