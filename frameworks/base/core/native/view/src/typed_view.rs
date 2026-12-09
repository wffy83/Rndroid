// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View declaring fields, with separate handle and owner lifetimes.
use super::{
    class_abi::{ClassOperations, DeclarationName}, object_abi::TransferredView,
    ConstructorContext, ScopedViewResult, View, ViewMember, ViewResult, ViewWeak,
};
use native_application_abi::Reference;
use native_handler_runtime::{CallbackFailure, Handler, LooperError, MessageQueue};
use native_system_resources_client::XmlParserSdkView;
use native_throwable_sdk::class_cast_message;
use std::{ffi::c_void, marker::PhantomData, rc::Rc, sync::atomic::AtomicU8};

/// Static class constructor slot in the original Application image descriptor.
#[doc(hidden)]
pub type DeclaredViewConstructor = unsafe extern "C" fn(
    *const u16, usize, *const c_void, *const c_void, *mut bool, *mut Reference,
) -> *mut c_void;

/// The Application image's declared View constructors, used by LayoutInflater.
pub trait DeclaredViewFactory: Sized {
    /// The same constructor slot, with argument and result transport supplied by the SDK.
    const CREATE: DeclaredViewConstructor = create_declared_view::<Self>;

    /// Creates the named View when the class is provided by this image.
    /// The original constructor Context and XML cursor are borrowed for this call.
    fn construct(
        name: &[u16],
        context: Option<&ConstructorContext>,
        attributes: Option<&XmlParserSdkView>,
    ) -> Result<Option<ViewResult>, CallbackFailure>;
}

// The image host lends each nonnull input through this call and owns its exclusive outputs.
// API: M:android.view.LayoutInflater#createView(android.content.Context,String,String,android.util.AttributeSet)
unsafe extern "C" fn create_declared_view<F: DeclaredViewFactory>(
    name: *const u16,
    length: usize,
    context: *const c_void,
    attributes: *const c_void,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    unsafe { present.write(false) };
    let name = if length == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(name, length) }
    };
    let context = unsafe { context.cast::<ConstructorContext>().as_ref() };
    let attributes = unsafe { attributes.cast::<XmlParserSdkView>().as_ref() };
    match F::construct(name, context, attributes) {
        Ok(Some(view)) => {
            unsafe {
                output.write(view.view().as_reference().clone());
                present.write(true);
            }
            std::ptr::null_mut()
        }
        Ok(None) => std::ptr::null_mut(),
        Err(error) => error.into_owned_handle(),
    }
}

/// Permission to enter View operations on the executing UI thread.
///
/// A View's original owner still admits each independent handle or handoff.
/// This proof borrows the entry and cannot move to another thread or escape it.
pub struct ViewOwner<'entry>(PhantomData<&'entry View<'entry>>);

impl<'entry> ViewOwner<'entry> {
    pub(super) fn from_view(_view: &'entry View<'_>) -> Self {
        Self(PhantomData)
    }

    /// Establishes the thread at an ordinary Handler entry.
    pub fn on_handler(handler: &'entry Handler) -> Result<Self, CallbackFailure> {
        if !handler.is_current_thread() {
            return Err(CallbackFailure::new(LooperError::WrongThread));
        }
        Ok(Self(PhantomData))
    }

    /// Establishes the thread through the original Looper's queue.
    pub fn on_queue(queue: &'entry MessageQueue) -> Result<Self, CallbackFailure> {
        if !queue.is_current_thread() {
            return Err(CallbackFailure::new(LooperError::WrongThread));
        }
        Ok(Self(PhantomData))
    }
}

impl View<'_> {
    /// Carries the current entry while using this local View handle.
    /// A different View is independently admitted at its ownership boundary.
    pub fn owner(&self) -> ViewOwner<'_> {
        ViewOwner::from_view(self)
    }
}

impl TransferredView {
    /// Receives the same original result and checks its declaration and current owner.
    pub fn receive<T: 'static>(
        mut self,
        _owner: &ViewOwner<'_>,
        class: &'static ViewClass<T>,
    ) -> Result<Option<OwnedView<T>>, CallbackFailure> {
        let failure = unsafe { (self.member.finish_handoff)(self.member.object.as_ptr(), true) };
        unsafe { super::result(failure) }?;
        self.received = true;
        class.own_admitted(ViewResult::from_owned(super::object_abi::Object {
            member: self.member.clone(),
            declaring_class: self.declaring_class.clone(),
            object: self.object.as_reference().clone(),
        }))
    }
}

/// SDK declaration pairing a View's erased return with its original Rust fields.
pub struct ViewClass<T> {
    identity: AtomicU8,
    fields: PhantomData<fn(T) -> T>,
}

impl<T: 'static> ViewClass<T> {
    /// Defines a declaration in its actual APP image.
    pub const fn new() -> Self {
        Self {
            identity: AtomicU8::new(0),
            fields: PhantomData,
        }
    }

    fn identity(&'static self) -> usize {
        // Writable statics keep distinct declaration identities even when
        // generic retain/release functions are merged by the linker.
        std::ptr::from_ref(&self.identity) as usize
    }

    /// Admits an erased original constructor or SDK getter result on its owner.
    pub fn borrow<'a, 'source>(
        &'static self,
        result: &'a ScopedViewResult<'source>,
    ) -> Result<Option<TypedView<'a, 'source, T>>, CallbackFailure> {
        if result.sdk_class_identity() != self.identity() {
            return Ok(None);
        }
        result.check_owner()?;
        Ok(Some(TypedView::from_admitted_result(result)?))
    }

    /// Takes ownership of the same accepted result without re-rooting it.
    pub fn own(&'static self, result: ViewResult) -> Result<Option<OwnedView<T>>, CallbackFailure> {
        result.check_owner()?;
        self.own_admitted(result)
    }

    fn own_admitted(
        &'static self,
        result: ViewResult,
    ) -> Result<Option<OwnedView<T>>, CallbackFailure> {
        if result.sdk_class_identity() != self.identity() {
            return Ok(None);
        }
        Ok(Some(OwnedView::from_typed_result(result)?))
    }

    pub(super) fn owner_operations(
        &'static self,
        fields: T,
        name: &'static str,
    ) -> ClassOperations {
        let instance = super::class_abi::owner_reference(fields);
        let mut operations = ClassOperations::inherited(instance);
        operations.declaration_name = DeclarationName::from_static_name(name);
        operations.sdk_class_identity = self.identity();
        operations
    }
}

/// Identity of an APP's immutable interface table format. Concrete classes
/// register their own implementations through their original declaration.
pub struct ViewInterfaces<I> {
    identity: AtomicU8,
    interface: PhantomData<fn(I) -> I>,
}

impl<I: Sync + 'static> ViewInterfaces<I> {
    /// Defines one static interface format in its declaring APP.
    pub const fn new() -> Self {
        Self {
            identity: AtomicU8::new(0),
            interface: PhantomData,
        }
    }

    fn identity(&'static self) -> usize {
        std::ptr::from_ref(&self.identity) as usize
    }

    pub(super) fn facet(&'static self, table: &'static I) -> super::object_abi::InterfaceFacet {
        super::object_abi::InterfaceFacet {
            identity: self.identity(),
            table: std::ptr::from_ref(table).cast(),
        }
    }

    /// Recovers this declaration's interface table at an erased View boundary.
    pub fn get<'a>(&'static self, view: &'a ScopedViewResult<'_>) -> Option<&'a I> {
        let facet = view.interfaces();
        if facet.identity != self.identity() {
            return None;
        }
        // A matching table was issued by this static identity; the View
        // retains its actual declaring code for the entire borrow.
        Some(unsafe { &*facet.table.cast::<I>() })
    }
}

fn instance(result: &ScopedViewResult<'_>) -> Result<Reference, CallbackFailure> {
    result
        .declaring_instance()?
        .ok_or_else(|| class_cast_message(None))
}

/// Same-thread strong public View, suitable for a local field or deferred use
/// on its admitted owner. Its complete original source stays alive.
pub struct OwnedView<T> {
    // Retire the class fields before the full View/code source.
    instance: Reference,
    result: ViewResult,
    fields: PhantomData<Rc<T>>,
}

impl<T> OwnedView<T> {
    pub(super) fn from_typed_result(result: ViewResult) -> Result<Self, CallbackFailure> {
        Ok(Self {
            instance: instance(&result)?,
            result,
            fields: PhantomData,
        })
    }

    /// Borrow the already admitted fields. This does not take another View root.
    pub fn fields(&self) -> &T {
        unsafe { &*self.instance.as_ptr().cast::<T>() }
    }

    /// The functional View retains its original Window and Context source.
    pub fn view(&self) -> &View<'static> {
        self.result.view()
    }

    /// Access the original result without repeating declaration checks.
    pub fn result(&self) -> &ViewResult {
        &self.result
    }

    /// Pass the same full View to an API that takes an untyped result.
    pub fn into_result(self) -> ViewResult {
        self.result
    }

    /// Record a strong child/member without retaining the outward source graph.
    pub fn member(&self) -> ViewMember<T> {
        self.result.member().clone().typed()
    }

    /// Derive the original weak edge on the same object.
    pub fn downgrade(&self) -> Result<ViewWeak<T>, CallbackFailure> {
        self.result.weak_binding().map(ViewWeak::typed)
    }
}

/// A typed borrow of an already accepted result or a finite callback object.
pub struct TypedView<'a, 'source, T> {
    instance: Reference,
    result: &'a ScopedViewResult<'source>,
    fields: PhantomData<Rc<T>>,
}

impl<'value, 'source, T> TypedView<'value, 'source, T> {
    pub(super) fn from_admitted_result(result: &'value ScopedViewResult<'source>)
        -> Result<Self, CallbackFailure> {
        Ok(Self { instance: instance(result)?, result, fields: PhantomData })
    }

    /// The class was checked once when the erased value entered this scope.
    pub fn fields(&self) -> &T {
        unsafe { &*self.instance.as_ptr().cast::<T>() }
    }

    /// The same functional View scoped to the original result.
    pub fn view(&self) -> &View<'source> {
        self.result.view()
    }

    /// Existing owner admission for this result's current invocation.
    pub fn owner(&self) -> ViewOwner<'_> {
        ViewOwner::from_view(self.view())
    }

    /// Hold the actual child allocation without closing an outward graph cycle.
    pub fn member(&self) -> ViewMember<T> {
        self.result.member().clone().typed()
    }

    /// Original weak reference suitable for a self or parent edge.
    pub fn downgrade(&self) -> Result<ViewWeak<T>, CallbackFailure> {
        self.result.weak_binding().map(ViewWeak::typed)
    }
}
