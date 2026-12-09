// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View constructor/getter result and resident inward field metadata.
//! Ordinary public View references stay strong and keep their full Context/image.
use super::View;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlParserSdkView;
use std::{ffi::c_void, marker::PhantomData, mem::MaybeUninit};
use super::object_abi as abi;
/// Constructor-issued same Context/object facet for actual View super calls.
pub use abi::ConstructorContext;
/// Actual inward Activity metadata obtained from the same Context declaration.
/// It is not an outward root; `field_source` is the inward component token that
/// listener descriptors pass so Frame can hold the Activity at a real escape.
#[derive(Clone)]
pub struct ContextComponent {
    allocation_identity: usize,
    object: native_application_abi::Reference,
    root: unsafe extern "C" fn(*const c_void, bool, *mut bool, *mut native_application_abi::Reference) -> *mut c_void,
    field_source: native_application_abi::Reference,
}

impl ContextComponent {
    /// Identity of the same constructor-issued Activity allocation.
    pub fn allocation_identity(&self) -> usize { self.allocation_identity }

    /// Passes the original paired values to the Activity SDK's source owner.
    pub fn into_activity_source_parts(self) -> (native_application_abi::Reference,
        unsafe extern "C" fn(*const c_void, bool, *mut bool, *mut native_application_abi::Reference) -> *mut c_void,
        native_application_abi::Reference, usize) {
        (self.object, self.root, self.field_source, self.allocation_identity)
    }
}
/// Same original declaration, sufficient for finite APP instanceof checks.
pub struct ContextClass{
    /// Actual constructor declaration's original binary name.
    pub name:Vec<u16>,
    /// Original ContextWrapper ancestry, independent of the requested class name.
    pub is_wrapper:bool,
    /// Same constructor's nullable Activity component metadata.
    pub component:Option<ContextComponent>,
}

impl ConstructorContext {
    /// Retains this constructor's original Context and APP image through a shared callback.
    pub fn shared_callback_source(&self) -> native_application_abi::SharedReference {
        // This is the constructor's complete object lease, using the same
        // resident retain/release operations accepted by Thread and Handler.
        self.object.clone()
    }

    /// Same actual Context.getDisplay, preserving verified visual-context
    /// semantics rather than substituting View.getDisplay or DisplayManager.
    pub fn display(&self)->Result<Option<native_display_client::Display>,CallbackFailure>{
        extern "C"{fn native_view_context_sdk_display(input:*const ConstructorContext,
            present:*mut bool,output:*mut native_display_client::Display)->*mut c_void;}
        unsafe {
            let mut present=false;let mut output=MaybeUninit::uninit();
            checked(native_view_context_sdk_display(self,&mut present,output.as_mut_ptr()))?;
            Ok(present.then(||output.assume_init()))
        }
    }
    /// Original SAME incoming Context's display-scoped IMM getter.
    pub fn input_method_manager(&self)->Result<Option<native_input_method_manager_client::InputMethodManager>,CallbackFailure>{
        extern "C"{fn native_view_context_sdk_input_method_manager(input:*const ConstructorContext,
            present:*mut bool,output:*mut native_input_method_manager_client::InputMethodManager)->*mut c_void;}
        unsafe {
            let mut present=false;let mut output=MaybeUninit::uninit();
            checked(native_view_context_sdk_input_method_manager(self,&mut present,output.as_mut_ptr()))?;
            Ok(present.then(||output.assume_init()))
        }
    }
    /// Original nullable service from this SAME incoming Context/cache.
    pub fn accessibility_manager(&self)
        ->Result<Option<native_accessibility_manager_client::AccessibilityManager>,CallbackFailure>{
        extern "C"{fn native_view_context_sdk_accessibility_manager(input:*const ConstructorContext,present:*mut bool,output:*mut native_application_abi::Reference)->*mut c_void;}
        unsafe {
            let mut present=false;let mut output=std::mem::MaybeUninit::uninit();
            let failure=native_view_context_sdk_accessibility_manager(self,&mut present,output.as_mut_ptr());
            if !failure.is_null(){return Err(CallbackFailure::from_owned_handle(failure));}
            Ok(if present{Some(native_accessibility_manager_client::AccessibilityManager::from_reference(output.assume_init()))}else{None})
        }
    }
    /// Original finite same-object class metadata, not a Context lookup.
    pub fn declaring_class(&self)->Result<ContextClass,CallbackFailure>{
        // API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
        unsafe extern "C" fn receive(output:*mut c_void,name:*const u16,length:usize,wrapper:bool,
            object:*const native_application_abi::Reference,
            root:Option<unsafe extern "C" fn(*const c_void,bool,*mut bool,*mut native_application_abi::Reference)->*mut c_void>,
            fields:*const native_application_abi::Reference,allocation_identity:usize)->*mut c_void{
            let result=(||{
                let mut text=Vec::new();text.try_reserve_exact(length).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
                if length!=0{text.extend_from_slice(std::slice::from_raw_parts(name,length));}
                let component=match(object.as_ref(),root,fields.as_ref()){
                    (None,None,None) if allocation_identity==0=>None,
                    (Some(object),Some(root),Some(fields)) if allocation_identity!=0=>Some(ContextComponent{allocation_identity,object:object.clone(),root,field_source:fields.clone()}),
                    _=>return Err(CallbackFailure::new(InvalidContextClassMetadata)),
                };
                *output.cast::<Option<ContextClass>>()=Some(ContextClass{name:text,is_wrapper:wrapper,component});
                Ok::<_,CallbackFailure>(())
            })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
        }
        let mut output = None;
        unsafe {
            checked((self.class_metadata)(self, (&mut output as *mut Option<ContextClass>).cast(), receive))?;
        }
        output.ok_or_else(||CallbackFailure::new(InvalidContextClassMetadata))
    }
    /// Original nullable ContextWrapper.getBaseContext. Only call after its
    /// actual declaring metadata proved ContextWrapper ancestry.
    pub fn base_context(&self)->Result<Option<Self>,CallbackFailure>{
        extern "C"{fn native_view_context_sdk_base_context(argument:*const ConstructorContext,
            present:*mut bool,output:*mut ConstructorContext)->*mut c_void;}
        unsafe {
            let mut present=false;let mut output=MaybeUninit::uninit();
            checked(native_view_context_sdk_base_context(self,&mut present,output.as_mut_ptr()))?;
            Ok(present.then(||output.assume_init()))
        }
    }
    /// Retains this original Context's same Application and its attached Context.
    pub fn application_context(&self)
        -> Result<Option<native_application_abi::ApplicationContextResult>, CallbackFailure> {
        extern "C" {
            fn native_view_context_sdk_application_context(
                argument: *const ConstructorContext, present: *mut bool,
                output: *mut native_application_abi::ApplicationContextResult,
            ) -> *mut c_void;
        }
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        unsafe {
            checked(native_view_context_sdk_application_context(self, &mut present, output.as_mut_ptr()))?;
            Ok(present.then(|| output.assume_init()))
        }
    }
    /// Original final Context.getDrawable: evaluate the same resources, then
    /// the same theme, before dereferencing a possibly null Resources result.
    pub fn drawable(&self,id:u32)->Result<Option<native_drawable_client::Drawable>,CallbackFailure>{
        let resources=self.resources()?;
        let theme=self.theme()?;
        resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .drawable_for_density(id,0,theme.as_ref())
    }
    /// Original WallpaperManager.getInstance's same Context service getter.
    pub fn wallpaper_manager(&self)
        ->Result<Option<native_wallpaper_manager_client::ContextWallpaperManager>,CallbackFailure>{
        extern "C"{fn native_view_context_sdk_wallpaper_manager(context:*const ConstructorContext,
            present:*mut bool,output:*mut native_wallpaper_manager_client::WallpaperManagerSdkView)->*mut c_void;}
        unsafe {
            let mut output=MaybeUninit::uninit();let mut present=false;
            checked(native_view_context_sdk_wallpaper_manager(self,&mut present,output.as_mut_ptr()))?;
            Ok(present.then(||native_wallpaper_manager_client::ContextWallpaperManager::from_sdk_view(output.assume_init())))
        }
    }
    /// Actual Context.getResources, retaining the same themed Context's result.
    pub fn resources(&self)->Result<Option<native_system_resources_client::Resources>,CallbackFailure>{
        extern "C"{fn native_view_context_sdk_resources(context:*const ConstructorContext,
            present:*mut bool,output:*mut native_system_resources_client::ResourcesSdkView)->*mut c_void;}
        unsafe {
            let mut output=MaybeUninit::uninit();let mut present=false;
            checked(native_view_context_sdk_resources(self,&mut present,output.as_mut_ptr()))?;
            Ok(present.then(||native_system_resources_client::Resources::from_sdk_view(output.assume_init())))
        }
    }
    /// Actual original Context.getTheme, including themed XML wrappers and legal null.
    pub fn theme(&self)->Result<Option<native_system_resources_client::Theme>,CallbackFailure>{
        extern "C"{
            fn native_view_context_sdk_theme(context:*const ConstructorContext,present:*mut bool,
                output:*mut native_system_resources_client::Theme)->*mut c_void;
        }
        unsafe {
            let mut output=MaybeUninit::uninit();let mut present=false;
            checked(native_view_context_sdk_theme(self,&mut present,output.as_mut_ptr()))?;
            if !present{return Ok(None);}
            Ok(Some(output.assume_init()))
        }
    }
}
/// A deferred lookup of the same Context's ContentResolver on an Android worker.
pub struct ContentResolverLookup {
    projection: native_application_abi::SharedReference,
    object: native_application_abi::SharedReference,
    class_metadata: abi::ContextClassProject,
}

impl ConstructorContext {
    /// Retains this Context for a deferred ContentResolver lookup on a worker.
    pub fn into_content_resolver_lookup(self) -> ContentResolverLookup {
        ContentResolverLookup {
            projection: self.projection,
            object: self.object,
            class_metadata: self.class_metadata,
        }
    }
}

impl ContentResolverLookup {
    /// Looks up the resolver on the original Context when the worker needs it.
    pub fn content_resolver(&self)
        -> Result<native_content_resolver_sdk::ContentResolverClient, CallbackFailure> {
        // These are the paired owner leases of the original constructor argument.
        let context = unsafe { ConstructorContext::from_owner_parts(
            self.projection.clone(), self.object.clone(), self.class_metadata,
        ) };
        context.content_resolver()
    }
}

#[derive(Debug)]
struct InvalidContextClassMetadata;
impl std::fmt::Display for InvalidContextClassMetadata{fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
    out.write_str("Context constructor returned unpaired actual declaring metadata")
}}
impl std::error::Error for InvalidContextClassMetadata{}
/// Same original View constructor/getter's paired C return layout.
pub use abi::Object as ViewObjectResult;

/// A real returned View with the same resident owner's field projection.
/// The extra metadata is never itself a replacement public View reference.
pub struct ScopedViewResult<'source> {
    member: ViewMember,
    declaring_class: abi::ClassFacet,
    view: View<'source>,
}
/// View result independently accepted by an original constructor or getter.
pub type ViewResult = ScopedViewResult<'static>;

impl<'source> ScopedViewResult<'source> {
    /// Same constructor/getter's immutable actual superclass fact. This is
    /// metadata, not a functional ViewGroup operation or a nullable child probe.
    pub fn is_view_group(&self)->bool{self.member.is_view_group()}
    /// Constructor-issued actual TextView ancestry of this SAME allocation.
    pub fn is_text_view(&self)->bool{self.member.is_text_view()}
    /// Original Button ancestry of this same constructor/getter allocation.
    pub fn is_button(&self)->bool{self.member.is_button()}
    /// This actual View's constructor-issued runtime binary name, including
    /// builtin receivers without an APP declaring-class facet. No root runs.
    pub fn class_name(&self) -> &[u16] { self.member.class_name() }
    /// Original outward result, valid independently of the receiver's later field changes.
    pub fn view(&self) -> &View<'source> { &self.view }
    /// Borrow this SAME result's inward field member while its complete API
    /// root is live. An actual field store still prepares its original source.
    pub fn member(&self)->&ViewMember{&self.member}
    /// Weak metadata for the same constructor/getter allocation.
    pub fn weak_binding(&self)->Result<ViewWeak,CallbackFailure>{self.member.weak_binding()}

    pub(super) fn sdk_class_identity(&self) -> usize {
        self.declaring_class.sdk_class_identity
    }

    pub(super) fn interfaces(&self) -> abi::InterfaceFacet { self.declaring_class.interfaces }

    pub(super) fn check_owner(&self) -> Result<(), CallbackFailure> {
        let member = &self.member.0;
        unsafe { checked((member.check_owner)(member.object.as_ptr())) }
    }

    pub(super) fn declaring_instance(&self) -> Result<Option<native_application_abi::Reference>, CallbackFailure> {
        let Some(project) = self.declaring_class.project else {
            return Ok(None);
        };
        let mut output = MaybeUninit::uninit();
        unsafe {
            checked(project(self.declaring_class.data, output.as_mut_ptr()))?;
            Ok(Some(output.assume_init()))
        }
    }
    /// Keeps the original strong public View; no lifetime obligation is weakened.
    pub fn into_view(self) -> View<'source> { self.view }
    /// Retain the inward member and release the outward API lease. Code that needs
    /// an independent View through a callback or queued operation must keep the lease.
    pub fn into_member(self) -> ViewMember { self.member }
    /// Borrows the original result through the issuing callback or field read.
    pub fn borrowed(value: &'source abi::Object) -> Self {
        Self {
            member: ViewMember::erased(value.member.clone()),
            declaring_class: value.declaring_class.clone(),
            view: View::issue(value.object.clone(), value),
        }
    }
}

impl ViewResult {
    /// Holds the original independently accepted View through a queued callback and its release.
    pub fn shared_callback_source(&self) -> native_application_abi::SharedReference {
        // Independently admitted results carry the resident View lease, whose
        // local fields retire on their original Looper even on off-thread release.
        unsafe { native_application_abi::SharedReference::from_owned(self.view().as_reference().clone()) }
    }

    /// Adopt one owned, owner-issued View result on its issuing thread.
    pub fn from_owned(value: abi::Object) -> Self {
        Self { member: ViewMember::erased(value.member), declaring_class: value.declaring_class,
            // The private transport ties this Reference to the original View issuer.
            view: View::issue(value.object, &()) }
    }

}

/// A nullable strong field captured under its declaring owner for synchronous use.
pub struct ViewFieldRead<'source, T = ()> {
    member: Option<ViewMember<T>>,
    enclosing: &'source View<'source>,
}
impl<'source, T> ViewFieldRead<'source, T> {
    /// Capture the current field while its storage is borrowed. The enclosing View
    /// remains held. End the storage borrow before calling the field's owner.
    pub fn capture(enclosing: &'source View<'source>, member: Option<&ViewMember<T>>) -> Self {
        Self { member: member.cloned(), enclosing }
    }

    /// Uses the captured declared fields on the enclosing View's admitted owner.
    pub fn with_fields<R>(&self, call: impl FnOnce(&T, &View) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        self.with_result_fields(|fields, result| call(fields, result.view()))
    }

    /// Uses the same typed member while its accepted object and source remain live.
    pub fn with_result_fields<R>(&self, call: impl FnOnce(&T, &ViewResult) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        let target = self.member.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .acquire(&self.enclosing.owner())?;
        call(target.fields(), target.result())
    }
}

impl ViewFieldRead<'_> {
    /// Same nullable field consumed synchronously.
    pub fn with_result<R>(&self,
        call: impl FnOnce(Option<&ViewResult>) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        match &self.member {
            None => call(None),
            Some(member) => {
                let target = member.rooted()?;
                call(Some(&target))
            },
        }
    }
    /// Same captured field at an original non-null dereference.
    pub fn with_non_null_result<R>(&self,
        call: impl FnOnce(&ViewResult) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        self.with_result(|target| call(target.ok_or_else(native_throwable_sdk::null_pointer_failure)?))
    }
    /// Original independent nullable admission for an escape.
    pub fn rooted(&self) -> Result<Option<ViewResult>, CallbackFailure> {
        self.member.as_ref().map(ViewMember::rooted).transpose()
    }
}

/// Original inward strong View member; it retains the COMPLETE native allocation.
/// It is neither a weak public root nor a publicly callable View without admission.
pub struct ViewMember<T = ()>(abi::Member, PhantomData<fn(T) -> T>);
impl<T> Clone for ViewMember<T> {
    fn clone(&self) -> Self { Self(self.0.clone(), PhantomData) }
}
impl ViewMember {
    fn erased(mut value: abi::Member) -> Self {
        value.typed = false;
        Self(value, PhantomData)
    }
    pub(super) fn typed<T>(mut self) -> ViewMember<T> {
        self.0.typed = true;
        ViewMember(self.0, PhantomData)
    }
    /// Adopt only the same resident constructor/getParent-issued inward facet.
    /// # Safety
    /// Paired allocating issuer and receiver's complete outer source cover use.
    pub(super) unsafe fn from_abi(value:abi::Member)->Self{Self::erased(value)}
}
impl<T> ViewMember<T> {
    /// Borrow the actual child on its UI owner, retaining its full API source.
    pub fn acquire(&self, _owner: &super::ViewOwner<'_>) -> Result<super::OwnedView<T>, CallbackFailure> {
        self.acquire_on_owner()
    }

    /// Admits a declared member on the original View owner when the caller has no View argument.
    pub fn acquire_on_owner(&self) -> Result<super::OwnedView<T>, CallbackFailure> {
        if !self.0.typed {
            return Err(native_throwable_sdk::class_cast_message(None));
        }
        super::OwnedView::from_typed_result(self.rooted()?)
    }

    /// Use a live original result if it belongs to this same declared member.
    pub fn borrow_in_source<'value, 'source>(&self, result: &'value ScopedViewResult<'source>)
        -> Result<Option<super::TypedView<'value, 'source, T>>, CallbackFailure> {
        if !self.0.typed {
            return Err(native_throwable_sdk::class_cast_message(None));
        }
        if !self.is_same_object(result.member()) {
            return Ok(None);
        }
        result.check_owner()?;
        Ok(Some(super::TypedView::from_admitted_result(result)?))
    }

    /// Same owner-issued complete allocation's original instanceof ViewGroup.
    pub fn is_view_group(&self)->bool{self.0.is_view_group}
    /// Original same-object TextView ancestry, not a checkcast by class name.
    pub fn is_text_view(&self)->bool{self.0.is_text_view}
    /// Constructor-issued Button ancestry, without promoting this inward member.
    pub fn is_button(&self)->bool{self.0.is_button}
    /// Immutable actual runtime name retained by this member's opaque owner.
    pub fn class_name(&self) -> &[u16] {
        if self.0.class_name_length == 0 { return &[]; }
        // Only the original Frame result issuer constructs this Member. Its
        // retained binding keeps the immutable View name alive for this borrow.
        unsafe { std::slice::from_raw_parts(self.0.class_name_address as *const u16, self.0.class_name_length) }
    }
    /// Borrow the independently rooted field on its verified UI owner.
    pub fn with_rooted<R>(&self,
        call: impl FnOnce(&ViewResult) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        call(&self.rooted()?)
    }
    /// Reacquires the original object and Context on its current UI owner.
    pub fn rooted(&self) -> Result<ViewResult, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        // This private descriptor retains the allocating View's checked projection.
        unsafe {
            checked((self.0.root)(self.0.object.as_ptr(), output.as_mut_ptr()))?;
            Ok(ViewResult::from_owned(output.assume_init()))
        }
    }
    /// Allocation identity of this original View member.
    pub fn identity(&self) -> usize { self.0.identity }
    /// Exact native allocation identity, not a wrapper address or Java identity hash.
    pub fn is_same_object<U>(&self, other: &ViewMember<U>) -> bool { self.0.identity == other.0.identity }
    /// Derives weak metadata from the retained resident allocation.
    /// The metadata carries no permission to root or invoke the View.
    pub fn weak_binding(&self) -> Result<ViewWeak<T>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        // The private member descriptor retains the allocation for its paired projection.
        unsafe {
            checked((self.0.weaken)(self.0.object.as_ptr(), output.as_mut_ptr()))?;
            let mut weak = output.assume_init();
            weak.typed = self.0.typed;
            Ok(ViewWeak(weak, PhantomData))
        }
    }
}

/// Same-allocation inward self/back-edge, issued by the original View result.
pub struct ViewWeak<T = ()>(abi::Weak, PhantomData<fn(T) -> T>);
impl<T> Clone for ViewWeak<T> {
    fn clone(&self) -> Self { Self(self.0.clone(), PhantomData) }
}
impl ViewWeak {
    pub(super) fn typed<T>(mut self) -> ViewWeak<T> {
        self.0.typed = true;
        ViewWeak(self.0, PhantomData)
    }
}
impl<T> ViewWeak<T> {
    /// Admit the same original weak View on its UI owner.
    pub fn upgrade(&self, _owner: &super::ViewOwner<'_>) -> Result<super::OwnedView<T>, CallbackFailure> {
        self.upgrade_on_owner()
    }

    /// Admit a declared View from callbacks whose original API supplies no View argument.
    pub fn upgrade_on_owner(&self) -> Result<super::OwnedView<T>, CallbackFailure> {
        self.upgrade_with(|| self.rooted())
    }

    /// Borrow the declaration from an already accepted result for the same View.
    pub fn upgrade_in_source(&self, source: &View) -> Result<super::OwnedView<T>, CallbackFailure> {
        self.upgrade_with(|| {
            let result = self.result_in_source(source)?;
            result.check_owner()?;
            Ok(result)
        })
    }

    fn upgrade_with(&self, root: impl FnOnce() -> Result<ViewResult, CallbackFailure>)
        -> Result<super::OwnedView<T>, CallbackFailure> {
        if !self.0.typed { return Err(native_throwable_sdk::class_cast_message(None)); }
        super::OwnedView::from_typed_result(root()?)
    }
    /// Retain the same weak metadata for an original untyped callback.
    pub fn erase(&self) -> ViewWeak {
        self.clone().into_erased()
    }

    /// Pass this weak reference to an API that accepts any View.
    pub fn into_erased(self) -> ViewWeak {
        let mut weak = self.0;
        weak.typed = false;
        ViewWeak(weak, PhantomData)
    }
    /// Resident-only original weak liveness. It does not promote the key or
    /// take a complete View/source root; no APP operation is invoked.
    pub fn is_alive(&self)->bool{unsafe{(self.0.is_alive)(self.0.object.as_ptr())}}
    /// Immutable actual base fact; does not promote or borrow the APP object.
    pub fn is_view_group(&self)->bool{self.0.is_view_group}
    /// Original immutable TextView base fact; it does not promote this weak edge.
    pub fn is_text_view(&self)->bool{self.0.is_text_view}
    /// Immutable original Button ancestry; does not promote this weak edge.
    pub fn is_button(&self)->bool{self.0.is_button}
    /// Allocation identity from the original View issuer.
    pub fn identity(&self) -> usize { self.0.identity }
    /// The original View's inward capture for a listener registration.
    pub fn listener_capture(&self) -> native_application_abi::fields::ComponentPayloadSource {
        use native_application_abi::fields::{ComponentPayloadKind, ComponentPayloadSource};
        unsafe { ComponentPayloadSource::from_owner(ComponentPayloadKind::View, self.0.object.clone()) }
    }
    /// Transfers this weak capture and its liveness operation to a weak-key collection.
    pub fn into_liveness_binding(self) -> (native_application_abi::Reference, usize,
        unsafe extern "C" fn(*const c_void) -> bool) {
        (self.0.object.into_reference(), self.0.identity, self.0.is_alive)
    }
    /// Borrow same resident metadata for an actual API callback's captured field.
    pub fn as_metadata(&self)->&abi::Weak{&self.0}
    /// Borrow an independently rooted View on its original owner for this call.
    pub fn with_rooted<R>(&self,
        call: impl FnOnce(&ViewResult) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        call(&self.rooted()?)
    }
    /// Project this same receiver's metadata from an already accepted Full.
    /// No root or Context/field factory runs. A finite loan or another receiver
    /// cannot supply this result; it is never completed as a fallback.
    /// The supplied View must be the same already accepted receiver.
    pub fn result_in_source(&self, source: &View) -> Result<ViewResult, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            // Both descriptors were issued by the View SDK. The original owner
            // returns metadata only for the exact accepted receiver.
            checked((self.0.same_source)(
                self.0.object.as_ptr(), source.as_reference(), output.as_mut_ptr(),
            ))?;
            Ok(ViewResult::from_owned(output.assume_init()))
        }
    }
    /// Reacquires the exact original object on its current UI owner.
    pub fn rooted(&self) -> Result<ViewResult, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        // The original View owner checks both liveness and the calling thread.
        unsafe {
            checked((self.0.root)(self.0.object.as_ptr(), output.as_mut_ptr()))?;
            Ok(ViewResult::from_owned(output.assume_init()))
        }
    }
}

/// Inward edge from an APP object to its own non-View owner: only that owner's
/// Weak<T>. An escaping holder promotes it once with `rooted`; the edge itself
/// never keeps the owner alive. No Frame declaration is involved.
#[derive(Clone)]
pub struct OwnerBackedge {
    weak: std::sync::Arc<dyn Fn() -> Option<native_application_abi::SharedReference> + Send + Sync>,
    identity: usize,
}
impl OwnerBackedge {
    /// Same owner's inward edge. A `Arc::new_cyclic` Weak is accepted: this
    /// does not upgrade or read the partially constructed owner.
    pub fn new<T: Send + Sync + 'static>(owner: &std::sync::Weak<T>) -> Self {
        // API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
        unsafe extern "C" fn retain<T>(data: *const c_void) { std::sync::Arc::increment_strong_count(data.cast::<T>()); }
        // API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
        unsafe extern "C" fn release<T>(data: *const c_void) { drop(std::sync::Arc::from_raw(data.cast::<T>())); }
        let weak = owner.clone();
        Self { identity: owner.as_ptr() as usize, weak: std::sync::Arc::new(move || weak.upgrade().map(|owner|
            unsafe {
                let lease = native_application_abi::Reference::from_raw_parts(
                    std::sync::Arc::into_raw(owner).cast(), retain::<T>, release::<T>);
                // T is the original Send + Sync owner kept by this atomic Arc.
                native_application_abi::SharedReference::from_owned(lease)
            })) }
    }
    /// Actual owner allocation identity, not a metadata wrapper address.
    pub fn allocation_identity(&self) -> usize { self.identity }
    /// Strong owner Reference for one escaping holder; an ended owner is an error.
    pub fn rooted(&self) -> Result<native_application_abi::Reference, CallbackFailure> {
        self.rooted_shared().map(native_application_abi::SharedReference::into_reference)
    }

    /// Acquires the original non-View owner for an accepted worker task.
    pub fn rooted_shared(&self) -> Result<native_application_abi::SharedReference, CallbackFailure> {
        (self.weak)().ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
            "original non-View owner ended before its escape")))
    }
}
/// The Application-issued operation for self-owned MAIN data. Only the
/// resident function pointer is retained; it holds no declaration.
#[derive(Clone, Copy)]
pub struct MainValueFactory(native_application_abi::fields::LocalValueIssue);

/// The issuing application's same MAIN-local payload retained by its original carrier.
pub struct MainLocalValue<T> {
    value: native_application_abi::LocalFieldValue,
    payload: std::marker::PhantomData<fn(T) -> T>,
}

impl<T> Clone for MainLocalValue<T> {
    fn clone(&self) -> Self {
        Self { value: self.value.clone(), payload: self.payload }
    }
}

impl<T: 'static> MainLocalValue<T> {
    /// Borrows the original payload after its owner checks the current thread.
    pub fn with<R>(&self, call: impl FnOnce(&T) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        with_main_payload(&self.value, call)
    }

    /// Transfers the issuer's same owned field value to a container.
    pub fn into_field_value(self) -> native_application_abi::LocalFieldValue {
        self.value
    }

    /// Carries only the original weak metadata into a callback or queue.
    pub fn weak_binding(&self) -> MainLocalBinding<T> {
        MainLocalBinding {
            binding: self.value.binding().clone(),
            upgrade: self.value.upgrade_operation(),
            payload: self.payload,
        }
    }
}

/// A typed weak declaration for one original MAIN-local value.
pub struct MainLocalBinding<T> {
    binding: native_application_abi::SharedReference,
    upgrade: unsafe extern "C" fn(*const c_void, *mut native_application_abi::LocalFieldValue) -> *mut c_void,
    payload: std::marker::PhantomData<fn(T) -> T>,
}

impl<T> Clone for MainLocalBinding<T> {
    fn clone(&self) -> Self {
        Self { binding: self.binding.clone(), upgrade: self.upgrade, payload: self.payload }
    }
}

impl<T: 'static> MainLocalBinding<T> {
    /// Holds the same live value on MAIN for the entire callback.
    pub fn with<R>(&self, call: impl FnOnce(&T) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        if !native_handler_runtime::Looper::is_current_main_thread() {
            return Err(CallbackFailure::new(native_handler_runtime::LooperError::WrongThread));
        }
        let mut output = MaybeUninit::uninit();
        // The issuer pairs this weak binding and upgrade with one payload.
        let value = unsafe {
            checked((self.upgrade)(self.binding.as_ptr(), output.as_mut_ptr()))?;
            output.assume_init()
        };
        with_main_payload(&value, call)
    }
}

fn with_main_payload<T: 'static, R>(
    value: &native_application_abi::LocalFieldValue,
    call: impl FnOnce(&T) -> Result<R, CallbackFailure>,
) -> Result<R, CallbackFailure> {
    let reference = unsafe { value.borrow_reference() }
        .map_err(|error| unsafe { CallbackFailure::from_owned_handle(error) })?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    // create_typed paired this value with its Rc<T>. The owner checked its
    // thread and retains the payload through the synchronous borrow.
    call(unsafe { &*reference.as_ptr().cast::<T>() })
}

impl MainValueFactory {
    /// Adopt the operation issued with the Application constructor.
    /// # Safety
    /// `issue` is the same Framework's issued operation.
    pub unsafe fn from_issue(issue: native_application_abi::fields::LocalValueIssue) -> Self { Self(issue) }
    /// Issues an owned payload with the original MAIN carrier and its typed weak binding.
    pub fn create_typed<T: 'static>(&self, value: std::rc::Rc<T>) -> Result<MainLocalValue<T>, CallbackFailure> {
        use std::rc::Rc;

        // API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
        unsafe extern "C" fn retain<T>(value: *const c_void) {
            unsafe { Rc::increment_strong_count(value.cast::<T>()) };
        }
        // API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
        unsafe extern "C" fn release<T>(value: *const c_void) {
            drop(unsafe { Rc::from_raw(value.cast::<T>()) });
        }

        let payload = Rc::into_raw(value).cast();
        // The issuer checks MAIN before retaining the payload. On error the original
        // local reference is dropped here on the calling thread.
        let reference = unsafe {
            native_application_abi::Reference::from_raw_parts(payload, retain::<T>, release::<T>)
        };
        let mut output = MaybeUninit::uninit();
        let value = unsafe {
            checked((self.0)(&reference, output.as_mut_ptr()))?;
            output.assume_init()
        };
        Ok(MainLocalValue { value, payload: std::marker::PhantomData })
    }
}
impl View<'_> {
    /// Original computeHorizontalScrollRange virtual on this same complete View.
    pub fn compute_horizontal_scroll_range(&self) -> Result<i32, CallbackFailure> {
        extern "C" { fn native_view_sdk_compute_horizontal_scroll_range(input:*const native_application_abi::Reference,output:*mut i32)->*mut c_void; }
        let mut output=MaybeUninit::uninit();
        unsafe {
            checked(native_view_sdk_compute_horizontal_scroll_range(self.as_reference(),output.as_mut_ptr()))?;
            Ok(output.assume_init())
        }
    }
    /// Original computeHorizontalScrollOffset virtual on this same complete View.
    pub fn compute_horizontal_scroll_offset(&self) -> Result<i32, CallbackFailure> {
        extern "C" { fn native_view_sdk_compute_horizontal_scroll_offset(input:*const native_application_abi::Reference,output:*mut i32)->*mut c_void; }
        let mut output=MaybeUninit::uninit();
        unsafe {
            checked(native_view_sdk_compute_horizontal_scroll_offset(self.as_reference(),output.as_mut_ptr()))?;
            Ok(output.assume_init())
        }
    }
    /// Original computeHorizontalScrollExtent virtual on this same complete View.
    pub fn compute_horizontal_scroll_extent(&self) -> Result<i32, CallbackFailure> {
        extern "C" { fn native_view_sdk_compute_horizontal_scroll_extent(input:*const native_application_abi::Reference,output:*mut i32)->*mut c_void; }
        let mut output=MaybeUninit::uninit();
        unsafe {
            checked(native_view_sdk_compute_horizontal_scroll_extent(self.as_reference(),output.as_mut_ptr()))?;
            Ok(output.assume_init())
        }
    }
    /// Original computeVerticalScrollRange virtual on this same complete View.
    pub fn compute_vertical_scroll_range(&self) -> Result<i32, CallbackFailure> {
        extern "C" { fn native_view_sdk_compute_vertical_scroll_range(input:*const native_application_abi::Reference,output:*mut i32)->*mut c_void; }
        let mut output=MaybeUninit::uninit();
        unsafe {
            checked(native_view_sdk_compute_vertical_scroll_range(self.as_reference(),output.as_mut_ptr()))?;
            Ok(output.assume_init())
        }
    }
    /// Original computeVerticalScrollOffset virtual on this same complete View.
    pub fn compute_vertical_scroll_offset(&self) -> Result<i32, CallbackFailure> {
        extern "C" { fn native_view_sdk_compute_vertical_scroll_offset(input:*const native_application_abi::Reference,output:*mut i32)->*mut c_void; }
        let mut output=MaybeUninit::uninit();
        unsafe {
            checked(native_view_sdk_compute_vertical_scroll_offset(self.as_reference(),output.as_mut_ptr()))?;
            Ok(output.assume_init())
        }
    }
    /// Original computeVerticalScrollExtent virtual on this same complete View.
    pub fn compute_vertical_scroll_extent(&self) -> Result<i32, CallbackFailure> {
        extern "C" { fn native_view_sdk_compute_vertical_scroll_extent(input:*const native_application_abi::Reference,output:*mut i32)->*mut c_void; }
        let mut output=MaybeUninit::uninit();
        unsafe {
            checked(native_view_sdk_compute_vertical_scroll_extent(self.as_reference(),output.as_mut_ptr()))?;
            Ok(output.assume_init())
        }
    }
    /// Original computeHorizontalScrollRange native superclass body, without reentering the APP override.
    pub fn super_compute_horizontal_scroll_range(&self) -> Result<i32, CallbackFailure> {
        extern "C" { fn native_view_sdk_super_compute_horizontal_scroll_range(input:*const native_application_abi::Reference,output:*mut i32)->*mut c_void; }
        let mut output=MaybeUninit::uninit();
        unsafe {
            checked(native_view_sdk_super_compute_horizontal_scroll_range(self.as_reference(),output.as_mut_ptr()))?;
            Ok(output.assume_init())
        }
    }
    /// Original computeHorizontalScrollOffset native superclass body, without reentering the APP override.
    pub fn super_compute_horizontal_scroll_offset(&self) -> Result<i32, CallbackFailure> {
        extern "C" { fn native_view_sdk_super_compute_horizontal_scroll_offset(input:*const native_application_abi::Reference,output:*mut i32)->*mut c_void; }
        let mut output=MaybeUninit::uninit();
        unsafe {
            checked(native_view_sdk_super_compute_horizontal_scroll_offset(self.as_reference(),output.as_mut_ptr()))?;
            Ok(output.assume_init())
        }
    }
    /// Original computeHorizontalScrollExtent native superclass body, without reentering the APP override.
    pub fn super_compute_horizontal_scroll_extent(&self) -> Result<i32, CallbackFailure> {
        extern "C" { fn native_view_sdk_super_compute_horizontal_scroll_extent(input:*const native_application_abi::Reference,output:*mut i32)->*mut c_void; }
        let mut output=MaybeUninit::uninit();
        unsafe {
            checked(native_view_sdk_super_compute_horizontal_scroll_extent(self.as_reference(),output.as_mut_ptr()))?;
            Ok(output.assume_init())
        }
    }
    /// Original computeVerticalScrollRange native superclass body, without reentering the APP override.
    pub fn super_compute_vertical_scroll_range(&self) -> Result<i32, CallbackFailure> {
        extern "C" { fn native_view_sdk_super_compute_vertical_scroll_range(input:*const native_application_abi::Reference,output:*mut i32)->*mut c_void; }
        let mut output=MaybeUninit::uninit();
        unsafe {
            checked(native_view_sdk_super_compute_vertical_scroll_range(self.as_reference(),output.as_mut_ptr()))?;
            Ok(output.assume_init())
        }
    }
    /// Original computeVerticalScrollOffset native superclass body, without reentering the APP override.
    pub fn super_compute_vertical_scroll_offset(&self) -> Result<i32, CallbackFailure> {
        extern "C" { fn native_view_sdk_super_compute_vertical_scroll_offset(input:*const native_application_abi::Reference,output:*mut i32)->*mut c_void; }
        let mut output=MaybeUninit::uninit();
        unsafe {
            checked(native_view_sdk_super_compute_vertical_scroll_offset(self.as_reference(),output.as_mut_ptr()))?;
            Ok(output.assume_init())
        }
    }
    /// Original computeVerticalScrollExtent native superclass body, without reentering the APP override.
    pub fn super_compute_vertical_scroll_extent(&self) -> Result<i32, CallbackFailure> {
        extern "C" { fn native_view_sdk_super_compute_vertical_scroll_extent(input:*const native_application_abi::Reference,output:*mut i32)->*mut c_void; }
        let mut output=MaybeUninit::uninit();
        unsafe {
            checked(native_view_sdk_super_compute_vertical_scroll_extent(self.as_reference(),output.as_mut_ptr()))?;
            Ok(output.assume_init())
        }
    }
    /// The original ViewGroup superclass constructor for this typed declaration.
    pub fn new_group_subclass(context: &ConstructorContext, attributes: Option<&XmlParserSdkView>,
        style: u32, name: &[u16], declaration: super::ViewDeclaration)
        -> Result<ViewResult, CallbackFailure> {
        extern "C" {
            fn native_view_group_sdk_new(context: *const ConstructorContext, attributes: *const XmlParserSdkView,
                style: u32, name: *const u16, length: usize, declaration: *const super::ViewDeclaration,
                output: *mut abi::Object) -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        unsafe {
            checked(native_view_group_sdk_new(context, attributes.map_or(std::ptr::null(), std::ptr::from_ref),
                style, name.as_ptr(), name.len(), &declaration, output.as_mut_ptr()))?;
            Ok(ViewResult::from_owned(output.assume_init()))
        }
    }
    /// Original View(Context, AttributeSet) superconstructor of this declaring class.
    pub fn new_subclass(context: &ConstructorContext, attributes: Option<&XmlParserSdkView>,
        name: &[u16], declaration: super::ViewDeclaration) -> Result<ViewResult, CallbackFailure> {
        extern "C" {
            fn native_view_sdk_new(context: *const ConstructorContext, attributes: *const XmlParserSdkView,
                name: *const u16, length: usize, declaration: *const super::ViewDeclaration,
                output: *mut abi::Object) -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        unsafe {
            checked(native_view_sdk_new(context, attributes.map_or(std::ptr::null(), std::ptr::from_ref),
                name.as_ptr(), name.len(), &declaration, output.as_mut_ptr()))?;
            Ok(ViewResult::from_owned(output.assume_init()))
        }
    }
    /// Original View(Context, AttributeSet, int) for a typed subclass.
    pub fn new_styled_subclass(
        context: &ConstructorContext,
        attributes: Option<&XmlParserSdkView>,
        def_style_attribute: u32,
        name: &[u16],
        declaration: super::ViewDeclaration,
    ) -> Result<ViewResult, CallbackFailure> {
        extern "C" {
            fn native_view_sdk_new_with_style(
                context: *const ConstructorContext,
                attributes: *const XmlParserSdkView,
                def_style_attribute: u32,
                name: *const u16,
                length: usize,
                declaration: *const super::ViewDeclaration,
                output: *mut abi::Object,
            ) -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        unsafe {
            checked(native_view_sdk_new_with_style(
                context,
                attributes.map_or(std::ptr::null(), |value| value),
                def_style_attribute,
                name.as_ptr(),
                name.len(),
                &declaration,
                output.as_mut_ptr(),
            ))?;
            Ok(ViewResult::from_owned(output.assume_init()))
        }
    }

    /// Original hierarchy traversal and nullable return, not a cached APP class lookup.
    pub fn find_view_by_id(&self, id: i32) -> Result<Option<ViewResult>, CallbackFailure> {
        extern "C" {
            fn native_view_sdk_find_view_by_id(view: *const native_application_abi::Reference,
                id: i32, present: *mut bool, output: *mut abi::Object, data: *mut c_void,
                receive: Option<unsafe extern "C" fn(*mut c_void, *const abi::Object) -> *mut c_void>) -> *mut c_void;
        }
        unsafe {
            let mut output = MaybeUninit::uninit();
            let mut present = false;
            checked(native_view_sdk_find_view_by_id(self.as_reference(), id,
                &mut present, output.as_mut_ptr(), std::ptr::null_mut(), None))?;
            Ok(present.then(|| ViewResult::from_owned(output.assume_init())))
        }
    }
    /// Use the first actual findViewById match within this synchronous source.
    /// The ordinary getter above still independently accepts its returned View.
    /// NO_ID/miss calls once with None; a match calls once and stops even on CF.
    /// The Framework owner checks the original hierarchy thread before this
    /// scoped callback. A consumer that retains a View acquires its own lease.
    pub fn with_found_view_by_id<R, F>(&self, id: i32, call: F) -> Result<R, CallbackFailure>
        where F: FnOnce(Option<&ScopedViewResult<'_>>) -> Result<R, CallbackFailure> {
        struct Read<F, R> { call: Option<F>, output: Option<R> }
        // API: M:android.view.View#findViewById(int)
        unsafe extern "C" fn receive<F, R>(data: *mut c_void, value: *const abi::Object) -> *mut c_void
            where F: FnOnce(Option<&ScopedViewResult<'_>>) -> Result<R, CallbackFailure> {
            let read = unsafe { &mut *data.cast::<Read<F, R>>() };
            let value = unsafe { value.as_ref() }.map(ScopedViewResult::borrowed);
            match read.call.take().expect("same findViewById consumer runs once")(value.as_ref()) {
                Ok(value) => { read.output = Some(value); std::ptr::null_mut() },
                Err(error) => error.into_owned_handle(),
            }
        }
        extern "C" {
            fn native_view_sdk_find_view_by_id(view: *const native_application_abi::Reference,
                id: i32, present: *mut bool, output: *mut abi::Object, data: *mut c_void,
                receive: Option<unsafe extern "C" fn(*mut c_void, *const abi::Object) -> *mut c_void>) -> *mut c_void;
        }
        let mut read = Read { call: Some(call), output: None };
        let mut unused = MaybeUninit::uninit(); let mut present = false;
        unsafe {
            checked(native_view_sdk_find_view_by_id(self.as_reference(), id, &mut present,
                unused.as_mut_ptr(), (&mut read as *mut Read<F, R>).cast(), Some(receive::<F, R>)))?;
        }
        Ok(read.output.expect("successful findViewById consumed its same nullable result"))
    }
}
unsafe fn checked(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(error)) }
}

impl ConstructorContext{
    /// Original virtual resolver getter on this exact incoming Context.
    pub fn content_resolver(&self)->Result<native_content_resolver_sdk::ContentResolverClient,CallbackFailure>{
        extern "C"{fn native_view_context_sdk_content_resolver(input:*const ConstructorContext,
            output:*mut native_application_abi::ContentResolver)->*mut c_void;}
        unsafe {
            let mut output=MaybeUninit::uninit();
            checked(native_view_context_sdk_content_resolver(self,output.as_mut_ptr()))?;
            Ok(native_content_resolver_sdk::ContentResolverClient::from_owned(output.assume_init()))
        }
    }
    /// Original same receiver's cached SearchManager with its real null result.
    pub fn search_manager(&self)->Result<Option<native_search_manager_client::SearchManager>,CallbackFailure>{
        extern "C"{fn native_view_context_sdk_search_manager(input:*const ConstructorContext,
            present:*mut bool,output:*mut native_search_manager_client::SearchManager)->*mut c_void;}
        unsafe {
            let mut present=false;let mut output=MaybeUninit::uninit();
            checked(native_view_context_sdk_search_manager(self,&mut present,output.as_mut_ptr()))?;
            Ok(present.then(|| output.assume_init()))
        }
    }
    /// Original AppWidgetManager.getInstance(this), preserving this Context cache.
    pub fn app_widget_manager_handle(&self)
        -> Result<Option<native_context_sdk_abi::AppWidgetManagerHandle>, CallbackFailure> {
        extern "C"{fn native_view_context_sdk_app_widget_manager(input:*const ConstructorContext,
            present:*mut bool,output:*mut native_context_sdk_abi::AppWidgetManagerHandle)->*mut c_void;}
        unsafe {
            let mut present=false;let mut output=MaybeUninit::uninit();
            checked(native_view_context_sdk_app_widget_manager(self,&mut present,output.as_mut_ptr()))?;
            Ok(present.then(||output.assume_init()))
        }
    }
}
