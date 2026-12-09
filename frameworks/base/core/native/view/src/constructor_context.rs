// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Context argument facet used by actual View/Frame constructors.
//! This contains no Android state, class lookup cache, registry or new authority.
use crate::native_view::ViewContext;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

/// Original Context class supplies its OWN allocation/virtual View facet.
/// Implementations keep inward self edges; actual constructor use roots the
/// same complete object before invoking any virtual getter or APP callback.
pub trait ConstructorContextSource: Send + Sync {
    /// Validate the same original Context object, then retain its existing class facet.
    fn project(&self, argument: &Reference) -> Result<ConstructorArguments, CallbackFailure>;
}
/// One actual constructor invocation; context/code/object guards outlive failure returns.
pub struct ConstructorArguments {
    /// Same actual Context/Activity/themed-wrapper allocation; no state is copied.
    pub context: Arc<dyn ViewContext>,
    /// Same complete object held for this original synchronous constructor call.
    pub active_owner: Reference,
}
struct Projection {
    source: Arc<dyn ConstructorContextSource>,
    issuer_thread: std::thread::ThreadId,
}

/// Original inflater's current themed Context argument, only for this actual
/// constructor invocation. No projection is cached in the View/Context owner.
pub(crate) fn for_inflation(context: Arc<dyn ViewContext>, object: SharedReference)
    -> crate::native_view::object_abi::ConstructorContext {
    let projection = projection(Arc::new(InflationArgument { context, object: object.clone() }));
    from_projection(projection,object)
}
/// Same owner-issued constructor projection and its paired finite declaration.
pub(crate) fn from_projection(projection: SharedReference, object: SharedReference)
    -> crate::native_view::object_abi::ConstructorContext {
    // Both constructors pair the Context with the projection they just issued.
    unsafe { crate::native_view::object_abi::ConstructorContext::from_owner_parts(
        projection, object, class_metadata,
    ) }
}
struct InflationArgument { context: Arc<dyn ViewContext>, object: SharedReference }
impl ConstructorContextSource for InflationArgument {
    fn project(&self, argument: &Reference) -> Result<ConstructorArguments, CallbackFailure> {
        if !argument.same_allocation(self.object.as_reference()) {
            return Err(CallbackFailure::new(InvalidContextProjection));
        }
        Ok(ConstructorArguments { context: self.context.clone(), active_owner: self.object.clone().into_reference() })
    }
}

/// Issued only by the original allocating Context/Activity constructor or
/// the selected LayoutInflater's same-context constructor argument projection.
pub(crate) fn projection(source: Arc<dyn ConstructorContextSource>) -> SharedReference {
    let projection = Projection { source, issuer_thread: std::thread::current().id() };
    unsafe { SharedReference::from_owned(Reference::from_class_parts(
        Arc::into_raw(Arc::new(projection)).cast(), retain, release,
        native_application_abi::ReferenceClass::CONSTRUCTOR_CONTEXT,
    )) }
}
// API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<Projection>()); }
// API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<Projection>())); }

/// Consume this original API argument without a current Activity/Context lookup.
/// # Safety
/// argument is the paired same-version constructor value, borrowed live through
/// the synchronous call. The concrete owner performs its same-object validation.
pub unsafe fn arguments(argument: &crate::native_view::object_abi::ConstructorContext)
    -> Result<ConstructorArguments, CallbackFailure> {
    let projection = checked_projection(argument)?;
    if projection.issuer_thread != std::thread::current().id() {
        return Err(CallbackFailure::new(native_handler_runtime::LooperError::WrongThread));
    }
    projection.source.project(argument.object.as_reference())
}

fn checked_projection(argument: &crate::native_view::object_abi::ConstructorContext)
    -> Result<&Projection, CallbackFailure> {
    let reference = argument.projection.as_reference();
    if !reference.has_class(native_application_abi::ReferenceClass::CONSTRUCTOR_CONTEXT) {
        return Err(CallbackFailure::new(InvalidContextProjection));
    }
    // The sealed input retains the issuing Projection while this borrow lives.
    Ok(unsafe { &*reference.as_ptr().cast::<Projection>() })
}
/// Original verified Context.getDisplay on this exact View.getContext result.
/// The real Context owner preserves its visual check, display and configuration.
/// # Safety
/// Same-version input is borrowed live; present/output are exclusive writable
/// nullable result slots. A nonnull error owns the original CallbackFailure.
// API: M:android.content.Context#getDisplay()
#[no_mangle]
pub unsafe extern "C" fn native_view_context_sdk_display(input:*const crate::native_view::object_abi::ConstructorContext,
    present:*mut bool,output:*mut native_display_client::Display)->*mut c_void{
    let result=(||{
        let input=input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let active=arguments(input)?;
        let display=active.context.display()?;
        present.write(display.is_some());
        if let Some(display)=display{output.write(display);}
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Same Context.getSystemService(ACCESSIBILITY_SERVICE), with real cache/null.
/// # Safety
/// Same argument/source through getter and owned output transfer.
// API: M:android.content.Context#getSystemService(String)
#[no_mangle]
pub unsafe extern "C" fn native_view_context_sdk_accessibility_manager(input:*const crate::native_view::object_abi::ConstructorContext,
    present:*mut bool,output:*mut Reference)->*mut c_void{
    let result=(||{let input=input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let active=arguments(input)?;
        let manager=active.context.accessibility_manager()?;
        present.write(manager.is_some());if let Some(manager)=manager{output.write(manager.into_reference());}
        Ok::<_,CallbackFailure>(())})();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
// No Android C symbol is introduced for instanceof/type metadata. This tail
// belongs to the same original constructor argument; both actual readers and
// producers change together. It never exposes a foreign Rust class layout.
// API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
unsafe extern "C" fn class_metadata(argument:*const crate::native_view::object_abi::ConstructorContext,
    output:*mut c_void,receive:crate::native_view::object_abi::ContextClassReceive)->*mut c_void{
    let result=(||{
        let argument=argument.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let active=arguments(argument)?;
        let facts=active.context.context_class()?;
        let failure=receive(output,facts.name.as_ptr(),facts.name.len(),facts.is_wrapper,
            facts.component.as_ref().map_or(std::ptr::null(),|source|&source.object),
            facts.component.as_ref().map(|source|source.root),
            facts.component.as_ref().map_or(std::ptr::null(),|source|&source.field_source),
            facts.component.as_ref().map_or(0,|source|source.allocation_identity));
        if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original wrapper getter; null is real null, not an unsupported nonwrapper.
/// # Safety
/// Same constructing Context/image through virtual call and output transfer.
// API: M:android.content.ContextWrapper#getBaseContext()
#[no_mangle]
pub unsafe extern "C" fn native_view_context_sdk_base_context(argument:*const crate::native_view::object_abi::ConstructorContext,
    present:*mut bool,output:*mut crate::native_view::object_abi::ConstructorContext)->*mut c_void{
    let result=(||{
        let argument=argument.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let active=arguments(argument)?;
        let base=active.context.wrapper_base_context()?;
        present.write(base.is_some());if let Some((base,object))=base{output.write(for_inflation(base,object));}
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
#[derive(Debug)]
struct InvalidContextProjection;
/// Same original API on an actual View-constructor Context. Both outputs are
/// owned only for a true nonnull result; no Application-client dependency is
/// introduced into the View SDK and no Context state is copied.
/// # Safety
/// Original synchronous owner; nullable paired outputs are uninitialized.
// API: M:android.content.Context#getApplicationContext()
#[no_mangle]
pub unsafe extern "C" fn native_view_context_sdk_application_context(argument:*const crate::native_view::object_abi::ConstructorContext,
    present: *mut bool, output: *mut native_application_abi::ApplicationContextResult) -> *mut c_void {
    let result = (|| {
        let argument = argument.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let active = arguments(argument)?;
        let value = active.context.application_context_sdk()?;
        present.write(value.is_some());
        if let Some(value) = value {
            output.write(value);
        }
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
impl std::fmt::Display for InvalidContextProjection {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("View constructor Context is not its original allocating-owner facet")
    }
}
impl std::error::Error for InvalidContextProjection {}

fn finish_context(result:Result<(),CallbackFailure>)->*mut c_void{
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Same incoming Context IMM, with no View/IMM owner crate cycle or relookup.
/// # Safety
/// Same live constructor argument and writable nullable original SDK result.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_view_context_sdk_input_method_manager(input:*const crate::native_view::object_abi::ConstructorContext,
    present:*mut bool,output:*mut native_input_method_manager_client::InputMethodManager)->*mut c_void{
    finish_context((||{
        let input=input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let active=arguments(input)?;
        let value=active.context.input_method_manager_sdk()?;
        present.write(value.is_some());if let Some(value)=value{output.write(value);}Ok(())
    })())
}
/// Same original Context.getContentResolver; output owns its actual resolver.
/// # Safety
/// Live paired constructor Context and writable original Resolver output.
// API: M:android.content.Context#getContentResolver()
#[no_mangle]
pub unsafe extern "C" fn native_view_context_sdk_content_resolver(input:*const crate::native_view::object_abi::ConstructorContext,
    output:*mut native_application_abi::ContentResolver)->*mut c_void{
    finish_context((||{
        let input=input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // ContentResolver is looked up on the original Context from workers as well.
        let active=checked_projection(input)?.source.project(input.object.as_reference())?;
        let value=active.context.content_resolver()?;
        output.write(value);Ok(())
    })())
}
/// Same incoming Context's cached SearchManager, including legal fetcher null.
/// # Safety
/// Live paired constructor Context and writable nullable object output.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_view_context_sdk_search_manager(input:*const crate::native_view::object_abi::ConstructorContext,
    present:*mut bool,output:*mut native_search_manager_client::SearchManager)->*mut c_void{
    finish_context((||{
        let input=input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let active=arguments(input)?;
        let value=active.context.search_manager()?;
        present.write(value.is_some());if let Some(value)=value{output.write(value);}Ok(())
    })())
}
/// Same incoming Context's cached AppWidgetManager, not Application.getInstance.
/// # Safety
/// Live paired constructor Context and writable nullable object output.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_view_context_sdk_app_widget_manager(input:*const crate::native_view::object_abi::ConstructorContext,
    present:*mut bool,output:*mut native_context_sdk_abi::AppWidgetManagerHandle)->*mut c_void{
    finish_context((||{
        let input=input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let active=arguments(input)?;
        let value=active.context.app_widget_manager()?;
        present.write(value.is_some());if let Some(value)=value{output.write(value);}Ok(())
    })())
}
