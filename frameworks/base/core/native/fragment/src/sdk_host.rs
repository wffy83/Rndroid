// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original context-only FragmentHostCallback and transaction SDK.
use crate::native_fragment::{ActivityHost, BackStackRecord, FragmentController, FragmentManager, object::Fragment};
use crate::native_activity::ActivityBaseReference;
use native_application_abi::Reference;
use native_handler_runtime::{CallbackFailure, Handler};
use crate::native_layout_inflater::{LayoutInflater, LayoutInflaterReference};
use native_throwable_sdk::null_pointer_failure;
use crate::native_view::{ViewBinding, ViewReference, constructor_context, object_abi::ConstructorContext};
use std::{ffi::c_void, sync::Arc};

type Result<T> = std::result::Result<T, CallbackFailure>;
type Controller = FragmentController<ContextHost>;

struct ContextHost {
    root: ViewBinding,
}

impl ActivityHost for ContextHost {
    fn invalidate_options_menu(&self) -> Result<()> { Ok(()) }
    fn context(&self) -> Result<ConstructorContext> {
        let root = self.root.rooted()?;
        let context = root.view().context().ok_or_else(null_pointer_failure)?;
        let object = context.retained_context()?;
        Ok(constructor_context::for_inflation(context.clone(), object))
    }

    fn target_sdk(&self) -> Result<i32> {
        self.root.inherited_view().context().ok_or_else(null_pointer_failure)?
            .application_target_sdk()
    }

    unsafe fn layout_inflater(&self) -> Result<Arc<LayoutInflater>> {
        let root = self.root.rooted()?;
        let context = root.view().context().ok_or_else(null_pointer_failure)?;
        let reference = context.layout_inflater_reference()?;
        let inflater = LayoutInflaterReference::from_borrowed_reference(&reference)
            .ok_or_else(null_pointer_failure)?;
        Ok(inflater.inflater().clone())
    }

    unsafe fn instantiate_fragment(&self, _name: &[u16], _context: &ConstructorContext)
        -> Result<Arc<Fragment>> {
        Err(crate::native_fragment::loader_boundary("FragmentHostManager plugin-based Fragment instantiation"))
    }

    fn attach_fragment(&self, _fragment: &Arc<Fragment>) -> Result<()> {
        // The original SystemUI HostCallbacks.onAttachFragment has an empty body.
        Ok(())
    }

    fn find_container(&self, id: i32) -> Result<Option<ViewReference>> {
        self.root.rooted()?.find_view_by_id(id)
    }
}

struct Transaction {
    record: BackStackRecord,
    _host_source: Reference,
}

// API: M:android.app.FragmentController#createController(android.app.FragmentHostCallback<?>)
unsafe extern "C" fn retain_controller(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Controller>());
}

// API: M:android.app.FragmentController#createController(android.app.FragmentHostCallback<?>)
unsafe extern "C" fn release_controller(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Controller>()));
}

// API: M:android.app.FragmentManager#beginTransaction()
unsafe extern "C" fn retain_transaction(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Transaction>());
}

// API: M:android.app.FragmentManager#beginTransaction()
unsafe extern "C" fn release_transaction(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Transaction>()));
}

unsafe fn controller(reference: *const Reference) -> Result<Arc<Controller>> {
    let reference = reference.as_ref().ok_or_else(null_pointer_failure)?;
    if !reference.has_class(CONTROLLER_REFERENCE_CLASS.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    let pointer = reference.as_ptr().cast::<Controller>();
    Arc::increment_strong_count(pointer);
    Ok(Arc::from_raw(pointer))
}

unsafe fn manager(reference: *const Reference) -> Result<Arc<FragmentManager>> {
    let reference = reference.as_ref().ok_or_else(null_pointer_failure)?;
    if reference.has_class(ACTIVITY_MANAGER_REFERENCE_CLASS.identity()) {
        let activity = &*reference.as_ptr().cast::<ActivityBaseReference>();
        return Ok(activity.fragments().manager().clone());
    }
    Ok(controller(reference)?.manager().clone())
}

pub(crate) fn export_activity_manager(activity: ActivityBaseReference) -> Reference {
    unsafe {
        Reference::from_class_parts(
            Arc::into_raw(Arc::new(activity)).cast(),
            retain_activity_manager,
            release_activity_manager,
            ACTIVITY_MANAGER_REFERENCE_CLASS.identity(),
        )
    }
}

// API: M:android.app.Activity#getFragmentManager()
unsafe extern "C" fn retain_activity_manager(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<ActivityBaseReference>());
}

// API: M:android.app.Activity#getFragmentManager()
unsafe extern "C" fn release_activity_manager(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<ActivityBaseReference>()));
}

unsafe fn transaction<'a>(reference: *const Reference) -> Result<&'a Transaction> {
    let reference = reference.as_ref().ok_or_else(null_pointer_failure)?;
    if !reference.has_class(TRANSACTION_REFERENCE_CLASS.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    Ok(&*reference.as_ptr().cast::<Transaction>())
}

fn complete(result: Result<()>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Context-only FragmentHostCallback and the original controller construction.
/// The host View is the actual original onFindViewById receiver.
/// # Safety
/// Same live root and MAIN. Takes ownership of the transferred Handler lease.
// API: M:android.app.FragmentController#createController(android.app.FragmentHostCallback<?>)
#[no_mangle]
pub unsafe extern "C" fn native_fragment_sdk_context_host(root: *const Reference,
    handler: *const c_void, output: *mut Reference) -> *mut c_void {
    complete((|| {
        let handler = Handler::from_owned_native_handle(handler);
        let root = crate::native_view::acquire_view_reference(root)?;
        root.view().context().ok_or_else(null_pointer_failure)?;
        let controller = FragmentController::new_for_activity(
            ContextHost { root: root.inward_binding() }, &handler);
        output.write(unsafe { Reference::from_class_parts( Arc::into_raw(Arc::new(controller)).cast(),
            retain_controller, release_controller, CONTROLLER_REFERENCE_CLASS.identity()) });
        Ok(())
    })())
}

// API: M:android.app.FragmentController#attachHost(android.app.Fragment)
#[no_mangle]
pub unsafe extern "C" fn native_fragment_sdk_attach_host(reference: *const Reference) -> *mut c_void {
    complete(controller(reference).and_then(|value|
        value.attach_activity_host(|| value.host.activity.target_sdk())))
}

// API: M:android.app.FragmentController#dispatchCreate()
#[no_mangle]
pub unsafe extern "C" fn native_fragment_sdk_dispatch_create(reference: *const Reference) -> *mut c_void {
    complete(controller(reference).and_then(|value| value.dispatch_create()))
}

// API: M:android.app.FragmentController#dispatchStart()
#[no_mangle]
pub unsafe extern "C" fn native_fragment_sdk_dispatch_start(reference: *const Reference) -> *mut c_void {
    complete(controller(reference).and_then(|value| value.dispatch_start()))
}

// API: M:android.app.FragmentController#dispatchResume()
#[no_mangle]
pub unsafe extern "C" fn native_fragment_sdk_dispatch_resume(reference: *const Reference) -> *mut c_void {
    complete(controller(reference).and_then(|value| value.dispatch_resume()))
}

// API: M:android.app.FragmentController#dispatchPause()
#[no_mangle]
pub unsafe extern "C" fn native_fragment_sdk_dispatch_pause(reference: *const Reference) -> *mut c_void {
    complete(controller(reference).and_then(|value| value.dispatch_pause()))
}

// API: M:android.app.FragmentController#dispatchStop()
#[no_mangle]
pub unsafe extern "C" fn native_fragment_sdk_dispatch_stop(reference: *const Reference) -> *mut c_void {
    complete(controller(reference).and_then(|value| value.dispatch_stop()))
}

// API: M:android.app.FragmentController#dispatchDestroy()
#[no_mangle]
pub unsafe extern "C" fn native_fragment_sdk_dispatch_destroy(reference: *const Reference) -> *mut c_void {
    complete(controller(reference).and_then(|value| value.dispatch_destroy()))
}

// API: M:android.app.FragmentManager#beginTransaction()
#[no_mangle]
pub unsafe extern "C" fn native_fragment_sdk_begin_transaction(reference: *const Reference,
    output: *mut Reference) -> *mut c_void {
    complete((|| {
        let reference = reference.as_ref().ok_or_else(null_pointer_failure)?;
        let record = manager(reference)?.begin_transaction();
        let value = Arc::new(Transaction { record, _host_source: reference.clone() });
        output.write(unsafe { Reference::from_class_parts( Arc::into_raw(value).cast(), retain_transaction,
            release_transaction, TRANSACTION_REFERENCE_CLASS.identity()) });
        Ok(())
    })())
}

// API: M:android.app.FragmentTransaction#hide(android.app.Fragment), M:android.app.FragmentTransaction#show(android.app.Fragment), M:android.app.FragmentTransaction#remove(android.app.Fragment)
#[no_mangle]
pub unsafe extern "C" fn native_fragment_sdk_transaction_operation(
    reference: *const Reference, operation: u32, fragment: *const Reference,
) -> *mut c_void {
    complete((|| {
        let record = &transaction(reference)?.record;
        let fragment = super::sdk_owner::acquire(fragment.as_ref().ok_or_else(null_pointer_failure)?)?;
        match operation {
            0 => record.set_hidden(fragment, true),
            1 => record.set_hidden(fragment, false),
            2 => record.remove(fragment),
            _ => Err(native_throwable_sdk::illegal_argument_message(None)),
        }
    })())
}

// API: M:android.app.FragmentTransaction#replace(int,android.app.Fragment,String)
#[no_mangle]
pub unsafe extern "C" fn native_fragment_sdk_replace(reference: *const Reference, container: i32,
    fragment: *const Reference, tag: *const u16, length: usize) -> *mut c_void {
    complete((|| {
        let fragment = crate::native_fragment::sdk_owner::acquire(fragment.as_ref().ok_or_else(null_pointer_failure)?)?;
        let tag = match (tag.is_null(), length) {
            (true, _) => None,
            (false, 0) => Some(&[][..]),
            (false, length) => Some(std::slice::from_raw_parts(tag, length)),
        };
        transaction(reference)?.record.replace(container, &fragment, tag)
    })())
}

// API: M:android.app.FragmentTransaction#commit()
#[no_mangle]
pub unsafe extern "C" fn native_fragment_sdk_commit(reference: *const Reference,
    output: *mut i32) -> *mut c_void {
    complete((|| {
        output.write(transaction(reference)?.record.commit()?);
        Ok(())
    })())
}

// API: M:android.app.FragmentManager#executePendingTransactions()
#[no_mangle]
pub unsafe extern "C" fn native_fragment_sdk_execute_pending(reference: *const Reference,
    output: *mut bool) -> *mut c_void {
    complete((|| {
        output.write(manager(reference)?.exec_pending_actions()?);
        Ok(())
    })())
}

static CONTROLLER_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static ACTIVITY_MANAGER_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static TRANSACTION_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
