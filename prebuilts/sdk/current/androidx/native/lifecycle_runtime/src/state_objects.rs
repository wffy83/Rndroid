// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same immutable original Lifecycle.State class instances. The Native enum
//! replaces the VM enum implementation, not the Core mParentStates ArrayList.
use crate::State;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
static STATES:[State;5]=[State::Destroyed,State::Initialized,State::Created,State::Started,State::Resumed];
// API: M:java.util.Collection#add(E)
unsafe extern "C" fn retain(_data:*const c_void){}
// API: M:java.util.Collection#add(E)
unsafe extern "C" fn release(_data:*const c_void){}
pub fn reference(state:State)->Reference{unsafe { Reference::from_class_parts((&STATES[state as usize] as *const State).cast(), retain, release, REFERENCE_CLASS.identity()) }}
pub unsafe fn read(value:&Reference)->Result<State,CallbackFailure>{
    if !value.has_class(REFERENCE_CLASS.identity()){
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    STATES.iter().find(|state|(*state as *const State).cast::<c_void>()==value.as_ptr()).copied()
        .ok_or_else(||native_throwable_sdk::class_cast_message(None))
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
