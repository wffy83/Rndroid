// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ComposeInitializer's content-child lifecycle only. No Compose
//! rendering, Activity lifecycle substitute or non-null saved-state restore.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::launcher::Launcher;
use native_androidx_lifecycle_engine::{view_tree, LifecycleOwner, Registry, State};
use native_androidx_savedstate::{SavedStateRegistry, SavedStateRegistryController, SavedStateRegistryOwner};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_view_client::{AttachAction, AttachListener, WindowChangeAction,
    View,ViewResult,ViewWeak};
use once_cell::sync::OnceCell;
use std::{ffi::c_void, rc::Rc, sync::{Arc,Weak}};

const OWNER_CLASS:&str="com.android.launcher3.views.ComposeInitializer$ViewLifecycleOwner";
fn illegal(message:&[u16])->CallbackFailure{native_throwable_sdk::illegal_state_message(Some(message))}
fn released()->CallbackFailure{crate::boundary("original Compose ViewLifecycleOwner source is not live")}
fn put<T>(slot:&OnceCell<T>,value:T){slot.set(value).unwrap_or_else(|_|unreachable!("one original constructor assignment"));}

// The original callback argument supplies the live View at attachment.
// Its saved binding records identity only and does not own the hierarchy.
struct AttachCallback{same_view:ViewWeak}
impl AttachAction for AttachCallback {
    fn attached(&self, _view: &View<'_>) -> Result<(), CallbackFailure> {
        unsafe { on_attached(&self.same_view.rooted()?) }
    }

    fn detached(&self, view: &View<'_>) -> Result<(), CallbackFailure> {
        unsafe { on_detached(view) }
    }
}

/// Installs the listener only. The original does not synthesize an attach if
/// called for an already-attached content child.
pub unsafe fn init_compose(launcher:&Launcher)->Result<(),CallbackFailure>{
    let mut child=launcher.drag_layer()?.rooted()?;
    while let Some(parent)=child.view().parent()?.map(|parent|parent.as_view()).transpose()?.flatten(){
        if parent.view().id()?==crate::r::ANDROID_CONTENT_ID as i32{return install(&child);}
        child=parent;
    }
    install(&child)
}
fn install(view: &ViewResult) -> Result<(), CallbackFailure> {
    let callback = Rc::new(AttachCallback { same_view: view.weak_binding()? });
    view.view().add_attach_listener(Some(&AttachListener::new(callback, None)))
}
unsafe fn on_attached(original:&ViewResult)->Result<(),CallbackFailure>{
    let root=original.view();
    if view_tree::get(root,crate::r::VIEW_TREE_LIFECYCLE_OWNER as i32)?.is_some(){
        let mut message="View ".to_utf16_vec();
        message.extend(root.to_string_units()?);message.extend(" already has a LifecycleOwner".encode_utf16());
        return Err(illegal(&message));
    }
    if let Some(parent)=root.parent()?.map(|parent|parent.as_view()).transpose()?.flatten(){
        if parent.view().id()?!=crate::r::ANDROID_CONTENT_ID as i32{
            return Err(illegal(&concat!("ComposeInitializer.onContentChildAttachedToWindow(View) must be called on ",
                "the content child. Outside of activities and dialogs, this is ",
                "usually the top-most View of a window.").to_utf16_vec()));
        }
    }
    // Construction locals own both callbacks until their original registration
    // points. Afterward Observer owns them; Owner keeps only removal identities.
    let (owner, _focus, _visibility)=ViewLifecycleOwner::new(original)?;
    owner.on_create()?;
    let owner:Arc<dyn LifecycleOwner>=owner;
    // Both original keys strongly retain this SAME owner/interface facet, not
    // two registries. A failure of the second store preserves the first tag.
    let tag=view_tree::OwnerTag::new(owner);
    view_tree::set(root,crate::r::VIEW_TREE_LIFECYCLE_OWNER as i32,Some(&tag))?;
    native_androidx_savedstate::view_tree::set(root,crate::r::VIEW_TREE_SAVED_STATE_REGISTRY_OWNER as i32,Some(&tag))
}
unsafe fn on_detached(root:&View)->Result<(),CallbackFailure>{
    if let Some(value)=view_tree::get(root,crate::r::VIEW_TREE_LIFECYCLE_OWNER as i32)?{
        let same=value.owner().clone().original_reference();
        if !same.has_class(OWNER_REFERENCE_CLASS.identity()){
            return Err(native_throwable_sdk::class_cast_message(Some(
                &format!("LifecycleOwner cannot be cast to {OWNER_CLASS}").to_utf16_vec())));
        }
        unsafe { (*same.as_ptr().cast::<ViewLifecycleOwner>()).on_destroy() }?;
    }
    view_tree::set(root,crate::r::VIEW_TREE_LIFECYCLE_OWNER as i32,None)?;
    native_androidx_savedstate::view_tree::set(root,crate::r::VIEW_TREE_SAVED_STATE_REGISTRY_OWNER as i32,None)
}

/// Each registered callback owns its actual Owner. Owner stores only Weak
/// removal handles, so neither registration nor a detached COW snapshot cycles.
struct WindowCallback{owner:Arc<ViewLifecycleOwner>}
impl WindowCallback{
    fn new(owner:&Arc<ViewLifecycleOwner>)->Arc<Self>{Arc::new(Self{owner:owner.clone()})}
}

impl WindowChangeAction for WindowCallback {
    fn window_changed(&self, _value: i32) -> Result<(), CallbackFailure> {
        self.owner.update_state()
    }
}

struct Api34Impl{visibility:Weak<WindowCallback>}

pub struct ViewLifecycleOwner{
    focus:OnceCell<Weak<WindowCallback>>,
    registry:OnceCell<Arc<Registry>>,
    controller:OnceCell<Arc<SavedStateRegistryController>>,
    view:OnceCell<ViewWeak>,
    api34:OnceCell<Option<Api34Impl>>,
    
}
// API: M:android.view.View#getTag(int)
unsafe extern "C" fn retain_owner(data:*const c_void){unsafe { Arc::increment_strong_count(data.cast::<ViewLifecycleOwner>()) };}
// API: M:android.view.View#getTag(int)
unsafe extern "C" fn release_owner(data:*const c_void){drop(unsafe { Arc::from_raw(data.cast::<ViewLifecycleOwner>()) });}
impl ViewLifecycleOwner{
    fn new(view:&ViewResult)->Result<(Arc<Self>,Arc<WindowCallback>,Option<Arc<WindowCallback>>),CallbackFailure>{
        let owner=Arc::new(Self{focus:OnceCell::new(),registry:OnceCell::new(),
            controller:OnceCell::new(),view:OnceCell::new(),api34:OnceCell::new()});
        let focus=WindowCallback::new(&owner);
        put(&owner.focus,Arc::downgrade(&focus));
        let provider:Arc<dyn LifecycleOwner>=owner.clone();
        put(&owner.registry,Registry::for_owner(Arc::downgrade(&provider))?);
        let provider:Arc<dyn SavedStateRegistryOwner>=owner.clone();
        put(&owner.controller,SavedStateRegistryController::create(Arc::downgrade(&provider)));
        // mView assignment follows the original Registry/Controller initializers.
        put(&owner.view,view.weak_binding()?);
        let visibility=if crate::utilities::Utilities::get()?.atleast_u{
            Some(WindowCallback::new(&owner))
        }else{None};
        put(&owner.api34,visibility.as_ref().map(|callback|Api34Impl{visibility:Arc::downgrade(callback)}));
        owner.controller().perform_restore(None)?;
        Ok((owner,focus,visibility))
    }

    fn controller(&self)->&Arc<SavedStateRegistryController>{self.controller.get().expect("original controller field")}
    fn view(&self)->&ViewWeak{self.view.get().expect("original mView assigned")}

    fn on_create(&self) -> Result<(), CallbackFailure> {
        self.lifecycle().set_current_state(State::Created)?;
        if let Some(api) = self.api34.get().unwrap() {
            let callback = api.visibility.upgrade().ok_or_else(released)?;
            self.view().rooted()?.view().view_tree_observer()?.add_window_visibility_action(callback)?;
        }
        let callback = self.focus.get().unwrap().upgrade().ok_or_else(released)?;
        self.view().rooted()?.view().view_tree_observer()?.add_window_focus_action(callback)?;
        self.update_state()
    }

    fn on_destroy(&self) -> Result<(), CallbackFailure> {
        if let Some(api) = self.api34.get().unwrap() {
            let observer = self.view().rooted()?.view().view_tree_observer()?;
            if let Some(callback) = api.visibility.upgrade() {
                observer.remove_window_visibility_action(callback)?;
            }
        }
        let observer = self.view().rooted()?.view().view_tree_observer()?;
        if let Some(callback) = self.focus.get().unwrap().upgrade() {
            observer.remove_window_focus_action(callback)?;
        }
        self.lifecycle().set_current_state(State::Destroyed)
    }
    fn update_state(&self)->Result<(),CallbackFailure>{
        let view=self.view().rooted()?;
        let state=if view.view().window_visibility()?!=0{State::Created}
            else if !view.view().has_window_focus()?{State::Started}else{State::Resumed};
        self.lifecycle().set_current_state(state)
    }
}
impl LifecycleOwner for ViewLifecycleOwner{
    fn lifecycle(&self)->Arc<Registry>{self.registry.get().expect("same LifecycleRegistry").clone()}


    fn original_reference(self: Arc<Self>) -> Reference {
        unsafe { Reference::from_class_parts(Arc::into_raw(self).cast(), retain_owner, release_owner, OWNER_REFERENCE_CLASS.identity()) }
    }

    fn object_string(&self)->Result<Vec<u16>,CallbackFailure>{
        native_object_sdk::default_to_string(OWNER_CLASS,(self as *const Self as usize) as u32 as i32)
    }
}
impl SavedStateRegistryOwner for ViewLifecycleOwner{
    fn saved_state_registry(&self)->Result<Arc<SavedStateRegistry>,CallbackFailure>{Ok(self.controller().saved_state_registry())}
}

static OWNER_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
