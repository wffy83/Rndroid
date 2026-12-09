// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The same AdapterView.AdapterContextMenuInfo is shared by its listener and menu items.
use crate::native_view::{
    object_abi::Object,
    object_owner::{check_ui_owner, result as view_result},
    View, ViewBinding, ViewReference, ViewWeakBinding,
};
use native_application_abi::{DeclaredReferenceClass, Reference};
use native_handler_runtime::{CallbackFailure, LooperError};
use std::{
    ffi::c_void,
    ptr,
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    thread::ThreadId,
};

type Result<T> = std::result::Result<T, CallbackFailure>;
static CLASS: DeclaredReferenceClass = DeclaredReferenceClass::new();

#[derive(Clone)]
enum Target {
    Row(ViewBinding),
    // The owner or its ancestors already retain the ListView. An outward info
    // lease keeps the requested View independently while an APP holds it.
    Ancestor(ViewWeakBinding),
}

impl Target {
    fn rooted(self) -> Result<Option<ViewReference>> {
        match self {
            Self::Row(view) => view.rooted().map(Some),
            Self::Ancestor(view) => view.binding().map(|view| view.rooted()).transpose(),
        }
    }
}

struct Fields {
    /// Exact item View / inward strong member / context menu target / replacement or info drop.
    target: Option<Target>,
    position: i32,
    id: i64,
    /// APP source support / weak / shared by exports of this info / last outward handle.
    exported: Weak<InfoLease>,
}

/// A row context whose public fields remain shared between every caller of getMenuInfo.
pub(crate) struct AdapterContextMenuInfo {
    owner: ThreadId,
    /// Owning ListView / weak / prevents a target backedge into the same tree / ListView retirement.
    list: Weak<View>,
    fields: Mutex<Fields>,
}

struct InfoLease {
    info: Arc<AdapterContextMenuInfo>,
    /// Exact target Context and code / outward source / permits independent APP use / replacement or release.
    target: Mutex<Option<ViewReference>>,
}

impl AdapterContextMenuInfo {
    fn new(list: Weak<View>, target: Option<&ViewReference>, position: i32, id: i64) -> Arc<Self> {
        Arc::new(Self {
            owner: std::thread::current().id(),
            list,
            fields: Mutex::new(Fields {
                target: target.map(|view| Target::Row(view.inward_binding())),
                position,
                id,
                exported: Weak::new(),
            }),
        })
    }

    pub(crate) fn for_list(list: &Arc<View>, target: Option<&ViewReference>, position: i32, id: i64) -> Arc<Self> {
        Self::new(Arc::downgrade(list), target, position, id)
    }

    fn fields(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn check_owner(&self) -> Result<()> {
        if self.owner != std::thread::current().id() {
            return Err(CallbackFailure::new(LooperError::WrongThread));
        }
        Ok(())
    }

    pub(crate) fn export(self: &Arc<Self>) -> Result<Reference> {
        self.check_owner()?;
        let target = {
            let fields = self.fields();
            if let Some(existing) = fields.exported.upgrade() {
                return Ok(reference(existing));
            }
            fields.target.clone()
        };
        let target = target.map(Target::rooted).transpose()?.flatten();
        let lease = Arc::new(InfoLease { info: self.clone(), target: Mutex::new(target) });
        self.fields().exported = Arc::downgrade(&lease);
        Ok(reference(lease))
    }

    fn target_binding(&self, target: &ViewReference) -> Result<Target> {
        let binding = target.inward_binding();
        let mut current = self.list.upgrade();
        while let Some(view) = current {
            if Arc::ptr_eq(&view, target.view()) {
                return Ok(Target::Ancestor(binding.weak_binding()));
            }
            current = view.parent()?.and_then(|parent| parent.field_view());
        }
        Ok(Target::Row(binding))
    }
}

fn reference(lease: Arc<InfoLease>) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(lease).cast(), retain, release, CLASS.identity()) }
}

// API: M:android.view.MenuItem#getMenuInfo()
unsafe extern "C" fn retain(value: *const c_void) {
    unsafe { Arc::increment_strong_count(value.cast::<InfoLease>()) };
}

// API: M:android.view.MenuItem#getMenuInfo()
unsafe extern "C" fn release(value: *const c_void) {
    drop(unsafe { Arc::from_raw(value.cast::<InfoLease>()) });
}

fn lease(reference: &Reference) -> Result<&InfoLease> {
    if !reference.has_class(CLASS.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    let lease = unsafe { &*reference.as_ptr().cast::<InfoLease>() };
    lease.info.check_owner()?;
    Ok(lease)
}

fn target(reference: Option<&Reference>) -> Result<Option<ViewReference>> {
    reference.map(|reference| {
        let view = unsafe { crate::native_view::acquire_view_reference(reference)? };
        check_ui_owner(view.view())?;
        Ok(view)
    }).transpose()
}

fn finish(result: Result<()>) -> *mut c_void {
    result.err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: C:android.widget.AdapterView.AdapterContextMenuInfo#<init>(android.view.View,int,long)
#[no_mangle]
pub unsafe extern "C" fn native_adapter_context_menu_info_sdk_new(
    view: Option<&Reference>, position: i32, id: i64, output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let view = target(view)?;
        let info = AdapterContextMenuInfo::new(Weak::new(), view.as_ref(), position, id);
        unsafe { output.write(info.export()?) };
        Ok(())
    })())
}

// API: F:android.widget.AdapterView.AdapterContextMenuInfo#targetView
#[no_mangle]
pub unsafe extern "C" fn native_adapter_context_menu_info_sdk_target(
    input: &Reference, replace: bool, view: Option<&Reference>, present: *mut bool, output: *mut Object,
) -> *mut c_void {
    finish((|| {
        let lease = lease(input)?;
        if replace {
            let target = target(view)?;
            let binding = target.as_ref().map(|view| lease.info.target_binding(view)).transpose()?;
            let old = std::mem::replace(&mut lease.info.fields().target, binding);
            let old_source = std::mem::replace(&mut *lease.target.lock().unwrap_or_else(PoisonError::into_inner), target);
            drop((old, old_source));
        } else {
            let target = lease.target.lock().unwrap_or_else(PoisonError::into_inner).clone();
            unsafe { present.write(target.is_some()) };
            if let Some(target) = target {
                unsafe { output.write(view_result(target)) };
            }
        }
        Ok(())
    })())
}

// API: F:android.widget.AdapterView.AdapterContextMenuInfo#position, F:android.widget.AdapterView.AdapterContextMenuInfo#id
#[no_mangle]
pub unsafe extern "C" fn native_adapter_context_menu_info_sdk_index(
    input: &Reference, row_id: bool, value: Option<&i64>, output: *mut i64,
) -> *mut c_void {
    finish((|| {
        let mut fields = lease(input)?.info.fields();
        match (row_id, value) {
            (true, Some(value)) => fields.id = *value,
            (false, Some(value)) => fields.position = *value as i32,
            (true, None) => unsafe { output.write(fields.id) },
            (false, None) => unsafe { output.write(i64::from(fields.position)) },
        }
        Ok(())
    })())
}
