// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View API results reuse the existing resident ViewBinding/ViewReference.
//! There is no object registry, reachability scan, new thread or APP-local View owner.
use crate::native_view::{object_abi as abi, View, ViewBinding, ViewReference};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc, Weak}};

// Issued member payload. The diagnostic id only names this member in the opt-in
// leak report; it retains nothing beyond the original ViewBinding.
struct MemberCell { binding: ViewBinding, diag: u64 }
impl Drop for MemberCell {
    fn drop(&mut self) { crate::native_view::leak_report::unregister_member(self.diag); }
}
// API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
unsafe extern "C" fn retain_member(data: *const c_void) {
    crate::native_view::leak_report::note_retain(&(*data.cast::<MemberCell>()).binding.view);
    Arc::increment_strong_count(data.cast::<MemberCell>());
}
// API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
unsafe extern "C" fn release_member(data: *const c_void) {
    crate::native_view::leak_report::note_release(&(*data.cast::<MemberCell>()).binding.view);
    drop(Arc::from_raw(data.cast::<MemberCell>()));
}
// API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
unsafe extern "C" fn retain_weak(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Weak<View>>());
}
// API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
unsafe extern "C" fn release_weak(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Weak<View>>()));
}

// API: C:android.app.Activity#<init>()
unsafe extern "C" fn retain_component_source(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Arc<dyn ComponentFieldSource>>());
}
// API: C:android.app.Activity#<init>()
unsafe extern "C" fn release_component_source(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Arc<dyn ComponentFieldSource>>()));
}
/// Inward edge to an enclosing component (Activity/Fragment/dialog owner). It
/// holds only that component's weak metadata; an actual escape promotes it.
pub trait ComponentFieldSource: Send + Sync {
    /// Strong source of this same component for an escaping holder, or None
    /// for a declared leaf without lifetime obligations.
    fn root_independent(&self) -> Result<Option<Reference>, CallbackFailure>;
}
/// Opaque inward component token handed to the APP.
pub fn component_field_source(source: Arc<dyn ComponentFieldSource>) -> Reference {
    unsafe { Reference::from_class_parts( Arc::into_raw(Arc::new(source)).cast(),
        retain_component_source, release_component_source, native_application_abi::ReferenceClass::VIEW_COMPONENT_SOURCE) }
}

/// Paired result at the original constructor/getter publication point.
/// It retains the same full allocation and the same independently acquired source.
pub fn result(view: ViewReference) -> abi::Object {
    result_binding(view.inward_binding(), view.as_reference())
}

impl ViewReference {
    /// Publishes this already accepted Framework View to the paired SDK.
    ///
    /// # Safety
    /// Use on this View's original hierarchy thread, including for its final release.
    pub unsafe fn into_sdk_result(self) -> native_view_client::ViewResult {
        // Both Object types implement the existing repr(C) constructor/getter result
        // ABI. Move its original member, class and outward lease exactly once.
        let output: ::native_view_client::ViewObjectResult = unsafe { std::mem::transmute(result(self)) };
        native_view_client::ViewResult::from_owned(output)
    }
}

impl abi::Object {
    /// Obtains the same resident weak binding from this issued View result.
    pub fn weak_binding(&self) -> Result<abi::Weak, CallbackFailure> {
        let mut weak = std::mem::MaybeUninit::uninit();
        unsafe {
            let failure = (self.member.weaken)(self.member.object.as_ptr(), weak.as_mut_ptr());
            if failure.is_null() {
                Ok(weak.assume_init())
            } else {
                Err(CallbackFailure::from_owned_handle(failure))
            }
        }
    }

    /// Access the original View reference during an existing callback.
    ///
    /// # Safety
    /// Keep the original callback and its enclosing source alive through use
    /// and release. A finite callback reference cannot escape this scope.
    #[inline]
    pub unsafe fn as_callback_reference(&self) -> &Reference {
        &self.object
    }
}
// The finite C field transport's private source holds the
// selected child/old pair; it is never accepted as an independent Full issuer.
pub(super) fn read_result(read: &crate::native_view::ViewReadSource) -> abi::Object {
    result_binding(read.receiver.clone(), read_reference(read))
}
// Same functional read transport without constructing outward API metadata.
// This is an operation/CF guard, never a completed ViewReference issuer.
pub(super) fn read_reference(read: &crate::native_view::ViewReadSource) -> Reference {
    borrow_reference(&Arc::new(read.clone()))
}
fn result_binding(binding: ViewBinding, object: Reference) -> abi::Object {
    let is_view_group=binding.allocation.as_ref().map_or(false,|allocation|allocation.inherited_group().is_some());
    let is_text_view=binding.allocation.as_ref().map_or(false,|allocation|allocation.text_view_superclass().is_some());
    let is_button=binding.allocation.as_ref().and_then(|allocation|allocation.text_view_superclass()).map_or(false,|text|text.is_button());
    let identity = Arc::as_ptr(binding.inherited_view()) as usize;
    let cell = MemberCell { diag: crate::native_view::leak_report::register_member(&binding.view), binding: binding.clone() };
    let member = abi::Member { object: unsafe { native_application_abi::SharedReference::from_owned(Reference::from_class_parts( Arc::into_raw(Arc::new(cell)).cast(),
        retain_member, release_member, native_application_abi::ReferenceClass::VIEW_MEMBER)) }, identity,
        root: root_member, check_owner: check_member_owner, finish_handoff: finish_member_handoff,
        weaken,is_view_group,is_text_view,is_button, typed: false,
        class_name_address: binding.view.class_name.as_ptr() as usize, class_name_length: binding.view.class_name.len() };
    let declaring_class = match binding.view.application_class() {
        Some(class) => abi::ClassFacet {
            sdk_class_identity: class.sdk_class_identity(),
            interfaces: class.interfaces(),
            data: Arc::into_raw(class).cast(),
            retain: Some(retain_class),
            release: Some(release_class),
            project: Some(project_class),
        },
        None => abi::ClassFacet {
            data: std::ptr::null(),
            retain: None,
            release: None,
            project: None,
            sdk_class_identity: 0,
            interfaces: abi::InterfaceFacet::EMPTY,
        },
    };
    abi::Object { member, declaring_class, object }
}

/// Same issuer's actual member, used by the selected original SparseArray
/// object API. Only resident ViewBinding metadata is interpreted, never APP
/// payload or a guessed Reference prefix/layout.
/// # Safety
/// value is a live constructor/getter-issued borrow through this call.
pub unsafe fn acquire_member(value:&abi::Member)->Result<ViewBinding,CallbackFailure>{
    if value.object.as_ptr().is_null()
        ||!value.object.as_reference().has_class(native_application_abi::ReferenceClass::VIEW_MEMBER)
        ||value.root as usize!=root_member as usize||value.weaken as usize!=weaken as usize{
        return Err(CallbackFailure::new(InvalidFieldSource));}
    let binding=&(*value.object.as_ptr().cast::<MemberCell>()).binding;
    if value.identity!=Arc::as_ptr(binding.inherited_view()) as usize{
        return Err(CallbackFailure::new(InvalidFieldSource));}
    Ok(binding.clone())
}

/// Decode the constructor-issued weak View metadata (ViewWeak) of this issuer.
/// No APP payload, Reference operation or guessed class layout is inspected.
/// # Safety
/// `reference` is a live borrow from this same owner's constructor or getter.
pub unsafe fn weak_view(reference: &Reference) -> Result<Weak<View>, CallbackFailure> {
    if reference.has_class(native_application_abi::ReferenceClass::VIEW_WEAK) {
        Ok((*reference.as_ptr().cast::<Weak<View>>()).clone())
    } else { Err(CallbackFailure::new(InvalidFieldSource)) }
}
/// Decode an inward component token issued by component_field_source.
/// # Safety
/// Same live-borrow contract as weak_view.
pub unsafe fn component_backedge(reference: &Reference) -> Result<Arc<dyn ComponentFieldSource>, CallbackFailure> {
    if reference.has_class(native_application_abi::ReferenceClass::VIEW_COMPONENT_SOURCE) {
        Ok((*reference.as_ptr().cast::<Arc<dyn ComponentFieldSource>>()).clone())
    } else { Err(CallbackFailure::new(InvalidFieldSource)) }
}
/// Decode the constructor-issued strong member metadata (ViewMember).
/// # Safety
/// Same live-borrow contract as weak_view.
pub unsafe fn member_view(reference: &Reference) -> Result<ViewBinding, CallbackFailure> {
    if reference.has_class(native_application_abi::ReferenceClass::VIEW_MEMBER) {
        Ok((*reference.as_ptr().cast::<MemberCell>()).binding.clone())
    } else { Err(CallbackFailure::new(InvalidFieldSource)) }
}

#[derive(Debug)]
pub(in crate::native_view) struct InvalidFieldSource;
impl std::fmt::Display for InvalidFieldSource {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("declaring View field has no paired resident member metadata")
    }
}
impl std::error::Error for InvalidFieldSource {}

/// Original virtual requestLayout on the same supported View allocation.
/// # Safety
/// Same MAIN receiver/hierarchy with its Full or explicitly selected functional
/// field read through RETURN. Scalar API inputs retain their original acceptance.
// API: M:android.view.View#requestLayout()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_request_layout(reference:*const Reference)->*mut c_void{
    let result=(||{
        let reference=reference.as_ref().ok_or_else(||CallbackFailure::new(InvalidFieldSource))?;
        with_reference_read(reference, |value| ViewReference::acquire_from_reference(value)?
            .ok_or_else(||CallbackFailure::new(InvalidFieldSource)),
            |read|read.view().request_layout_in_read(read))
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original explicit View super.requestLayout for a declaring APP override.
/// # Safety
/// Same main View/context/image and actual Full or selected functional field
/// source through hierarchy call and failure release; never scalar as a loan.
// API: M:android.view.View#requestLayout()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_super_request_layout(reference:*const Reference)->*mut c_void{
    let result=(||{
        let reference=reference.as_ref().ok_or_else(||CallbackFailure::new(InvalidFieldSource))?;
        with_reference_read(reference, |value| ViewReference::acquire_from_reference(value)?
            .ok_or_else(||CallbackFailure::new(InvalidFieldSource)),
            |read|read.view().request_layout_super())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original getContext, with the same receiver's existing constructor facet.
/// The returned API object is outward; it is not stored back in View fields.
/// # Safety
/// The receiver is a live Framework-issued View. Output is writable,
/// uninitialized Context API storage. Only the final Context field is read.
// API: M:android.view.View#getContext()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_get_context(reference:*const Reference,
    output:*mut abi::ConstructorContext)->*mut c_void{
    let result=(||{
        let reference=reference.as_ref().ok_or_else(||CallbackFailure::new(InvalidFieldSource))?;
        // mContext is a synchronous field read under this actual Full/loan.
        // Only its returned Context is independently accepted by its owner;
        // reading the receiver does not require issuing another whole View.
        let view=capture_receiver(reference)?;
        (||{
            let context=view.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let object=context.retained_context()?;
            output.write(crate::native_view::constructor_context::for_inflation(context.clone(),object));
            Ok::<_,CallbackFailure>(())
        })()
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original protected static mergeDrawableStates on its same int[] object.
/// # Safety
/// Primitive additional array is borrowed for this synchronous call; base is
/// an original creator-issued capability and output is writable uninitialized.
// API: M:android.view.View#mergeDrawableStates(int[],int[])
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_merge_drawable_states(base:*const Reference,additional:*const u32,
    length:usize,present:bool,output:*mut Reference)->*mut c_void{
    let result=(||{
        let array=base.as_ref().map(|base|crate::native_view::drawable_state_from_reference(base)).transpose()?;
        crate::native_view::drawable_state::merge_drawable_state_borrowed(array.as_ref(),additional,length,present)?;
        output.write(base.as_ref().expect("merge checked original base.length").clone());
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

// API: M:android.view.View#findViewById(int)
unsafe extern "C" fn retain_class(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<crate::native_view::ApplicationClass>());
}
// API: M:android.view.View#findViewById(int)
unsafe extern "C" fn release_class(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<crate::native_view::ApplicationClass>()));
}
// API: M:android.view.View#findViewById(int)
unsafe extern "C" fn project_class(data: *const c_void, output: *mut Reference) -> *mut c_void {
    match (*data.cast::<crate::native_view::ApplicationClass>()).declaring_instance() {
        Ok(instance) => {
            output.write(instance);
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}

pub(crate) use super::owned_class::during_detached_construction;

pub(crate) fn check_ui_owner(view: &View) -> Result<(), CallbackFailure> {
    let on_owner = {
        let fields = view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match &fields.attach_info {
            Some(info) => info.handler.is_current_thread(),
            None => fields.detached_owner == std::thread::current().id(),
        }
    };
    if !on_owner {
        return Err(CallbackFailure::new(native_handler_runtime::LooperError::WrongThread));
    }
    Ok(())
}

// API: M:android.view.View#findViewById(int)
unsafe extern "C" fn check_member_owner(data: *const c_void) -> *mut c_void {
    let binding = &unsafe { &*data.cast::<MemberCell>() }.binding;
    check_ui_owner(binding.inherited_view())
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Issues a pending transfer after assigning the detached subtree to its recipient.
pub(crate) fn hand_off_inflated_view(root: ViewReference, owner: std::thread::ThreadId,
    parent: Option<native_application_abi::SharedReference>) -> Result<abi::TransferredView, CallbackFailure> {
    let views = detached_tree(root.allocation()?)?;
    let producer = std::thread::current().id();
    for allocation in &views {
        let view = allocation.inherited_view();
        if producer != owner && (view.application_class().is_some_and(|class| !class.can_handoff())
            || allocation.text_view_superclass().is_some_and(|text| text.has_owner_bound_text_callbacks())) {
            return Err(CallbackFailure::new(native_handler_runtime::LooperError::WrongThread));
        }
        let fields = view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.attach_info.is_some() || fields.detached_owner != producer {
            return Err(CallbackFailure::new(native_handler_runtime::LooperError::WrongThread));
        }
    }
    // Commit only after every target has passed owner, loan and attachment checks.
    for allocation in views {
        let view = allocation.inherited_view();
        if producer != owner {
            if let Some(class) = view.application_class() { class.prepare_handoff(owner); }
        }
        view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).detached_owner = owner;
    }
    let view = result(root);
    Ok(abi::TransferredView {
        member: view.member,
        declaring_class: view.declaring_class,
        // Full View leases retire via the resident owner even off-thread.
        object: unsafe { native_application_abi::SharedReference::from_owned(view.object) },
        _inflater_parent: parent.map_or(abi::TransferParent::Absent, abi::TransferParent::Present),
        received: false,
    })
}

fn detached_tree(root: Arc<dyn crate::native_view::ViewObject>)
    -> Result<Vec<Arc<dyn crate::native_view::ViewObject>>, CallbackFailure> {
    let mut pending = Vec::new();
    pending.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    pending.push(root);
    let mut views = Vec::new();
    while let Some(allocation) = pending.pop() {
        if let Some(group) = allocation.inherited_group() {
            let (children, count) = group.child_array();
            pending.try_reserve(count).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            let children = children.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            pending.extend(children.iter().take(count).flatten().cloned());
        }
        views.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        views.push(allocation);
    }
    Ok(views)
}

// API: M:android.view.LayoutInflater#inflate(int,android.view.ViewGroup,boolean)
unsafe extern "C" fn finish_member_handoff(data: *const c_void, receive: bool) -> *mut c_void {
    let binding = &unsafe { &*data.cast::<MemberCell>() }.binding;
    if !receive {
        if let Some(root) = &binding.allocation {
            abandon_detached_handoff(root.as_ref());
        }
        return std::ptr::null_mut();
    }
    let result = (|| {
        check_ui_owner(binding.inherited_view())?;
        let root = binding.allocation.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let views = detached_tree(root.clone())?;
        for allocation in &views { check_ui_owner(&allocation.inherited_view())?; }
        // The receiving owner is fixed for the entire unpublished tree before
        // any of its fields become accessible to an APP on this Looper.
        for allocation in views {
            let view = allocation.inherited_view();
            if let Some(class) = view.application_class() { class.receive_handoff()?; }
        }
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

fn abandon_detached_handoff(allocation: &dyn crate::native_view::ViewObject) {
    if let Some(group) = allocation.inherited_group() {
        let (children, count) = group.child_array();
        for index in 0..count {
            let child = children.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index).and_then(Option::clone);
            if let Some(child) = child {
                abandon_detached_handoff(child.as_ref());
            }
        }
    }
    if let Some(class) = allocation.inherited_view().application_class() {
        class.abandon_handoff();
    }
}

// API: M:android.view.View#findViewById(int)
unsafe extern "C" fn root_member(data: *const c_void, output: *mut abi::Object) -> *mut c_void {
    let binding = &(*data.cast::<MemberCell>()).binding;
    match check_ui_owner(binding.inherited_view()).and_then(|()| binding.rooted()) {
        Ok(view) => { output.write(result(view)); std::ptr::null_mut() },
        Err(error) => error.into_owned_handle(),
    }
}
// API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
unsafe extern "C" fn weaken(data: *const c_void, output: *mut abi::Weak) -> *mut c_void {
    let binding=&(*data.cast::<MemberCell>()).binding;
    let view = binding.inherited_view();
    let is_view_group=binding.allocation.as_ref().map_or(false,|allocation|allocation.inherited_group().is_some());
    let is_text_view=binding.allocation.as_ref().map_or(false,|allocation|allocation.text_view_superclass().is_some());
    let is_button=binding.allocation.as_ref().and_then(|allocation|allocation.text_view_superclass()).map_or(false,|text|text.is_button());
    output.write(abi::Weak { object: unsafe { native_application_abi::SharedReference::from_owned(Reference::from_class_parts(
        Arc::into_raw(Arc::new(Arc::downgrade(view))).cast(),
        retain_weak, release_weak, native_application_abi::ReferenceClass::VIEW_WEAK)) }, identity: Arc::as_ptr(view) as usize,
        root: root_weak,is_view_group,is_text_view,is_button, typed: false,
        is_alive:weak_is_alive,same_source:weak_same_source });
    std::ptr::null_mut()
}
// API: M:android.view.View#findViewById(int)
unsafe extern "C" fn root_weak(data: *const c_void, output: *mut abi::Object) -> *mut c_void {
    let result = (*data.cast::<Weak<View>>()).upgrade()
        .ok_or_else(|| CallbackFailure::new(crate::native_view::ReleasedViewAllocation))
        .and_then(|view| {
            check_ui_owner(&view)?;
            view.reference()
        });
    match result {
        Ok(view) => { output.write(self::result(view)); std::ptr::null_mut() },
        Err(error) => error.into_owned_handle(),
    }
}
// API: M:android.view.View#findViewById(int)
unsafe extern "C" fn weak_is_alive(data:*const c_void)->bool{
    // A temporary upgrade/drop could be the last strong reference and invoke
    // final field retirement here. Read only the resident weak count instead.
    (*data.cast::<Weak<View>>()).strong_count()!=0
}
// API: M:android.view.View#findViewById(int)
unsafe extern "C" fn weak_same_source(data: *const c_void, source: *const Reference,
    output: *mut abi::Object) -> *mut c_void {
    let projected = (|| {
        let source = source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let full = ViewReference::from_borrowed_reference(source)
            .ok_or_else(|| CallbackFailure::new(InvalidFieldSource))?;
        let weak = &*data.cast::<Weak<View>>();
        if !std::ptr::eq(weak.as_ptr(), Arc::as_ptr(full.view())) {
            return Err(CallbackFailure::new(InvalidFieldSource));
        }
        output.write(result(full));
        Ok(())
    })();
    projected.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// The finite C field-read transport holds the original selected field and receiver.
type ApiBorrow = crate::native_view::ViewReadSource;
// API: M:android.view.View#findViewById(int)
unsafe extern "C" fn retain_borrow(data: *const c_void) { Arc::increment_strong_count(data.cast::<ApiBorrow>()); }
// API: M:android.view.View#findViewById(int)
unsafe extern "C" fn release_borrow(data: *const c_void) { drop(Arc::from_raw(data.cast::<ApiBorrow>())); }
fn borrow_reference(value: &Arc<ApiBorrow>) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(value.clone()).cast(), retain_borrow, release_borrow, native_application_abi::ReferenceClass::VIEW_API_BORROW) }
}
unsafe fn api_borrow(value: &Reference) -> Option<Arc<ApiBorrow>> {
    if !value.has_class(native_application_abi::ReferenceClass::VIEW_API_BORROW) { return None; }
    Arc::increment_strong_count(value.as_ptr().cast::<ApiBorrow>());
    Some(Arc::from_raw(value.as_ptr().cast::<ApiBorrow>()))
}
pub(in crate::native_view) unsafe fn complete_api_borrow(value: &Reference) -> Option<Result<ViewReference, CallbackFailure>> {
    api_borrow(value).map(|borrow| borrow.receiver.rooted())
}
// Reuse an existing field loan, or prepare operation-local fields for an independent receiver.
#[track_caller]
unsafe fn functional_read(value: &Reference) -> Result<Option<crate::native_view::ViewReadSource>, CallbackFailure> {
    if let Some(full) = ViewReference::from_borrowed_reference(value) { return full.local_read_source().map(Some); }
    Ok(api_borrow(value).map(|borrow| (*borrow).clone()))
}
/// Execute the complete UI operation with its original receiver guard. A
/// functional field read stays relative. Other API inputs still perform their
/// original independent acceptance.
/// # Safety
/// Invoke only the original serialized UI owner with a live Framework-issued
/// receiver. The operation and its callbacks retain this same target to RETURN.
pub(in crate::native_view) unsafe fn with_receiver_read<R>(value: *const Reference,
    operation: impl FnOnce(&crate::native_view::ViewReadLoan<'_>) -> Result<R, CallbackFailure>)
    -> Result<R, CallbackFailure> {
    let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    with_reference_read(value, |value| crate::native_view::sdk::receiver(value), operation)
}
// The operation chooses its original independent acceptance/error contract.
// All share only the existing Full/functional-read execution and old-pair guard.
unsafe fn with_reference_read<R>(value: &Reference,
    accept: impl FnOnce(&Reference) -> Result<ViewReference, CallbackFailure>,
    operation: impl FnOnce(&crate::native_view::ViewReadLoan<'_>) -> Result<R, CallbackFailure>)
    -> Result<R, CallbackFailure> {
    let read = match functional_read(value)? {
        Some(read) => read,
        None => accept(value)?.local_read_source()?,
    };
    // Keep this actual old selection, not only a Full whose current may be
    // replaced by the operation's callbacks, until the original CF RETURN.
    operation(&crate::native_view::ViewReadLoan::new(&read))
}
// Only the finite nonvirtual capture getters use this internal read facade.
// The caller retains the original thread permission and exact old outer pair.
pub(in crate::native_view) struct ApiRead { binding: ViewBinding, _source: Reference,
    _thread: std::marker::PhantomData<std::rc::Rc<()>> }
impl ApiRead {
    pub(in crate::native_view) fn view(&self) -> &Arc<View> { &self.binding.view }
    // Only immutable native framework metadata, from the same allocation
    // already admitted into this finite SA read. No MAIN APP payload is read.
    pub(in crate::native_view) fn framework_declaration_name(&self) -> Result<&'static [u16], CallbackFailure> {
        match &self.binding.allocation {
            Some(allocation) => allocation.declaration_name(),
            None => crate::native_view::ViewObject::declaration_name(self.binding.view.as_ref()),
        }
    }
}
pub(in crate::native_view) unsafe fn capture_receiver(input: *const Reference) -> Result<ApiRead, CallbackFailure> {
    let input = input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if let Some(full) = ViewReference::from_borrowed_reference(input) {
        return Ok(ApiRead { binding: full.inward_binding(), _source: full.as_reference(), _thread: std::marker::PhantomData });
    }
    let borrow = api_borrow(input).ok_or_else(|| CallbackFailure::new(InvalidFieldSource))?;
    Ok(ApiRead { binding: borrow.receiver.clone(), _source: borrow_reference(&borrow), _thread: std::marker::PhantomData })
}

// Unique physical capture data. Fallible allocation occurs BEFORE weak target
// promotions; complete/error/release always move this record outside key locks.
struct PhysicalViewCapture {
    binding: ViewBinding,
    _allocation_owner: Option<crate::native_view::ContextOwnerPayloadPin>,
    _context_owner: Option<crate::native_view::ContextOwnerPayloadPin>,
    context: Option<crate::native_view::ContextPayloadPin>,
    status: native_application_abi::fields::PayloadCaptureStatus,
    capacity: usize,
}
unsafe fn take_physical_view(data: *mut c_void) -> Vec<PhysicalViewCapture> {
    let data = data.cast::<PhysicalViewCapture>();
    Vec::from_raw_parts(data, 1, (*data).capacity)
}
fn guard_physical_view(value: Vec<PhysicalViewCapture>) -> crate::native_view::ContextSupported<Vec<PhysicalViewCapture>> {
    let owner = value[0].context.as_ref().and_then(crate::native_view::ContextPayloadPin::component_pin)
        .expect("captured View physical context has original component retirement");
    unsafe { owner.pair_outward(value) }
}
unsafe fn complete_physical_view(data: *mut c_void, output: *mut Reference) -> *mut c_void {
    let value = take_physical_view(data);
    // Only Captured reaches completion. A malformed private caller remains a
    // Native boundary failure and never becomes an Android weak-key expiry.
    if value[0].status != native_application_abi::fields::PayloadCaptureStatus::Captured {
        return crate::native_view::construction::unpaired("physical View capture is incomplete").into_owned_handle();
    }
    let guard = guard_physical_view(value);
    match guard[0].binding.rooted() {
        Ok(source) => { output.write(source.as_reference()); drop(guard); std::ptr::null_mut() },
        Err(error) => error.into_owned_handle(),
    }
}
unsafe fn release_physical_view(data: *mut c_void) {
    let value = take_physical_view(data);
    if value[0].context.as_ref().and_then(crate::native_view::ContextPayloadPin::component_pin).is_some() {
        // Whole record retires on original MAIN after snapshot locks ended.
        // Target pin is declared before Context support; original per-target
        // class/code release fences remain intact through actual foreign RETURN.
        drop(guard_physical_view(value));
    } else { drop(value); }
}
/// SharedPreferences API adapter's internal same-View physical capture.
/// It validates original Weak metadata and never calls APP/Fields/full rooted.
pub fn capture_payload(input: &Reference) -> native_application_abi::fields::PayloadCapture {
    use native_application_abi::fields::{PayloadCapture, PayloadCaptureStatus as Status, PhysicalPayloadPin};
    let absent = |status| PayloadCapture { status, pin: PhysicalPayloadPin::absent() };
    if !input.has_class(native_application_abi::ReferenceClass::VIEW_WEAK) { return absent(Status::InvalidIssuer); }
    let mut record = Vec::<PhysicalViewCapture>::new();
    if record.try_reserve_exact(1).is_err() { return absent(Status::OutOfMemory); }
    // All owned promotions below move to output, including a partial/error
    // record. No last target/code drops while the original key mutex is held.
    let Some(view) = (unsafe { &*input.as_ptr().cast::<Weak<View>>() }).upgrade() else {
        return absent(Status::TargetRetired);
    };
    let allocation = view.allocation.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let (allocation, mut status) = match allocation {
        Some(allocation) => match allocation.upgrade() {
            Some(allocation) => (Some(allocation), Status::Captured),
            None => (None, Status::RequiredContextRetired),
        },
        None => {
            // Only the actual plain base allocation may have no derived facet.
            // The constructor-issued declaration fact is scalar metadata; no
            // business/APP holder lock, clone or drop occurs inside the key mutex.
            let plain = view.class_name.iter().copied().eq("android.view.View".encode_utf16())
                && view.application_class.is_none();
            (None, if plain { Status::Captured } else { Status::Unpaired })
        },
    };
    let context = match &view.context {
        Some(context) => match context.capture_context_payload() {
            Ok(context) if context.component_pin().is_some() => Some(context),
            Ok(context) => {
                // Keep the actual wrapper pin too; absence of required actor
                // retirement is unpaired support, never a fabricated leaf.
                status = Status::Unpaired;
                Some(context)
            },
            Err(error) => { status = error; None },
        },
        None => { status = Status::Unpaired; None },
    };
    // Actor/Context capture is already owned by this record. A missing old
    // Window cannot finally release that partial Actor inside the key mutex.
    let context_owner = match &view.context {
        Some(context) => match context.capture_context_owner() {
            Ok(owner) => owner,
            Err(error) => { if status == Status::Captured { status = error; } None },
        },
        None => None,
    };
    let allocation_owner = match allocation.as_ref() {
        Some(allocation) => match allocation.capture_decor_window() {
            Ok(owner) => owner,
            Err(error) => { if status == Status::Captured { status = error; } None },
        },
        None => None,
    };
    let capacity = record.capacity();
    record.push(PhysicalViewCapture { binding: ViewBinding { view, allocation }, _allocation_owner: allocation_owner, _context_owner: context_owner, context, status, capacity });
    let data = record.as_mut_ptr();
    std::mem::forget(record);
    PayloadCapture { status, pin: unsafe { PhysicalPayloadPin::from_raw(data.cast(),
        complete_physical_view, release_physical_view) } }
}
