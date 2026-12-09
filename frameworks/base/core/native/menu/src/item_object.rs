// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/menu/MenuItemImpl.java
//   Copyright (C) 2006 The Android Open Source Project

//! Adapter.getItem transports the same MenuItemImpl and its owning menu.
use super::{MenuBuilder, MenuItem, Result};
use native_application_abi::Reference;
use native_object_sdk::{
    BorrowedObject, ClassName, MapMembership, Object, ObjectMethods, TextReceive,
};
use std::{ffi::c_void, ptr, sync::Arc};

struct ItemLease {
    item: Arc<MenuItem>,
    _menu: Arc<MenuBuilder>,
    _root: Arc<MenuBuilder>,
}

static METHODS: ObjectMethods = ObjectMethods {
    class_name: ClassName::new("com.android.internal.view.menu.MenuItemImpl"),
    map: MapMembership::NonMap,
    hash_code: hash,
    identity_hash_code: hash,
    identity,
    equals,
    compare_to: None,
    to_string: text,
};

impl MenuItem {
    pub(crate) fn from_object(object: &Object) -> Result<Arc<Self>> {
        let borrowed = object.borrow();
        if !borrowed.is_class(&METHODS) {
            return Err(native_throwable_sdk::class_cast_message(None));
        }
        // METHODS identifies the issued ItemLease before the original payload is read.
        let lease = unsafe { &*borrowed.reference().as_ptr().cast::<ItemLease>() };
        Ok(lease.item.clone())
    }

    pub(super) fn object(self: &Arc<Self>) -> Result<Object> {
        let menu = self.menu()?;
        let root = menu.root()?;
        let lease = Arc::new(ItemLease {
            item: self.clone(),
            _menu: menu,
            _root: root,
        });
        Ok(unsafe {
            Object::from_owner(
                Reference::from_raw_parts(Arc::into_raw(lease).cast(), retain, release),
                &METHODS,
            )
        })
    }
}

// API: M:android.widget.Adapter#getItem(int)
unsafe extern "C" fn retain(value: *const c_void) {
    unsafe { Arc::increment_strong_count(value.cast::<ItemLease>()) };
}

// API: M:android.widget.Adapter#getItem(int)
unsafe extern "C" fn release(value: *const c_void) {
    drop(unsafe { Arc::from_raw(value.cast::<ItemLease>()) });
}

unsafe fn item<'a>(reference: &'a BorrowedObject<'_>) -> &'a MenuItem {
    let owner = unsafe { &*reference.reference().as_ptr().cast::<ItemLease>() };
    owner.item.as_ref()
}

// API: M:java.lang.Object#hashCode(), M:java.lang.System#identityHashCode(Object)
unsafe extern "C" fn hash(object: *const BorrowedObject<'_>, output: *mut i32) -> *mut c_void {
    let object = unsafe { item(&*object) };
    unsafe {
        output.write(crate::native_java_lang_object::identity_hash_code(
            &object.identity_hash,
        ))
    };
    ptr::null_mut()
}

// API: M:java.lang.Object#equals(Object)
unsafe extern "C" fn identity(object: *const BorrowedObject<'_>) -> usize {
    ptr::from_ref(unsafe { item(&*object) }) as usize
}

// API: M:java.lang.Object#equals(Object)
unsafe extern "C" fn equals(
    first: *const BorrowedObject<'_>,
    second: *const BorrowedObject<'_>,
    output: *mut bool,
) -> *mut c_void {
    let equal = unsafe { second.as_ref() }
        .filter(|other| other.is_class(&METHODS))
        .is_some_and(|other| unsafe { ptr::eq(item(&*first), item(other)) });
    unsafe { output.write(equal) };
    ptr::null_mut()
}

// API: M:java.lang.Object#toString()
unsafe extern "C" fn text(
    object: *const BorrowedObject<'_>,
    output: *mut c_void,
    receive: TextReceive,
) -> *mut c_void {
    let Some(title) = unsafe { item(&*object) }.title() else {
        return unsafe { receive(output, ptr::null(), 0, false) };
    };
    match title.text().to_utf16() {
        Ok(units) => unsafe { receive(output, units.as_ptr(), units.len(), true) },
        Err(error) => error.into_owned_handle(),
    }
}
