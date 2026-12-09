// Copyright (C) 2006 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/os/RemoteException.java.
use super::{android_exception::AndroidException,ExceptionMessage as Message};
use native_handler_runtime::CallbackFailure;
/// Original same-Framework constructor result for the existing public SDK entry.
pub fn message_result(message:Option<&[u16]>)->native_throwable_sdk::ConstructorResult{
    unsafe{super::exception_fields(super::declaration("android.os.RemoteException",false,0,false),
        Message::Direct(message),None,true,true)}
}
#[derive(Clone,Copy)]
pub(in crate::native_os_exceptions) enum Kind{Remote,DeadObject,DeadSystem,TooLarge}
/// Holding table: base / member / same AndroidException superclass fields / drop.
/// kind is the native static subtype discriminator for the original instanceof;
/// it owns no service state and is never inferred from diagnostics/status codes.
pub struct RemoteException{base:AndroidException,kind:Kind}
impl RemoteException{
    /// Original no-argument constructor.
    pub fn new()->Result<Self,CallbackFailure>{Self::with_message(None)}
    /// Original String constructor.
    pub fn with_message(message:Option<&[u16]>)->Result<Self,CallbackFailure>{
        Self::declared(Kind::Remote,message,None,true,true)
    }
    /// Original four-argument constructor.
    pub fn with_options(message:Option<&[u16]>,cause:Option<&CallbackFailure>,suppression:bool,writable:bool)->Result<Self,CallbackFailure>{
        Self::declared(Kind::Remote,message,Some(super::cause(cause)?),suppression,writable)
    }
    /// Original Throwable constructor: getMessage before super; null throws NPE,
    /// suppression is enabled and no stack is captured for this RemoteException.
    pub fn with_cause(cause:Option<&CallbackFailure>)->Result<Self,CallbackFailure>{
        let cause=cause.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let message=super::message(cause)?;
        Self::declared(Kind::Remote,message,Some(super::cause(Some(cause))?),true,false)
    }
    pub(in crate::native_os_exceptions) fn declared(kind:Kind,message:Option<&[u16]>,cause:Option<native_throwable_print_abi::Cause>,suppression:bool,writable:bool)->Result<Self,CallbackFailure>{
        let (name,dead_system)=match kind{
            Kind::Remote=>("android.os.RemoteException",false),
            Kind::DeadObject=>("android.os.DeadObjectException",false),
            Kind::DeadSystem=>("android.os.DeadSystemException",true),
            Kind::TooLarge=>("android.os.TransactionTooLargeException",false),
        };
        Ok(Self{base:AndroidException::declared(super::declaration(name,false,0,dead_system),
            Message::Direct(message),cause,suppression,writable)?,kind})
    }
    /// Original method always throws; it returns the exact new RuntimeException
    /// failure to the caller's Result boundary, with this object as its cause.
    pub fn rethrow_as_runtime_exception(&self)->CallbackFailure{
        let cause=match super::cause(Some(self.as_failure())){Ok(cause)=>cause,Err(error)=>return error};
        super::construct(super::declaration("java.lang.RuntimeException",true,0,false),
            Message::CauseToString,Some(cause),true,true)
    }
    /// Original DeadObject branch creates a NEW DeadSystemException cause; the
    /// transport exception itself is not retained as the new runtime's cause.
    pub fn rethrow_from_system_server(&self)->CallbackFailure{
        match self.kind{
            Kind::DeadObject|Kind::DeadSystem=>match super::dead_system_runtime_exception::DeadSystemRuntimeException::new(){
                Ok(value)=>value.into_failure(),Err(error)=>error},
            Kind::Remote|Kind::TooLarge=>self.rethrow_as_runtime_exception(),
        }
    }
    /// Borrows this exact original Throwable.
    pub fn as_failure(&self)->&CallbackFailure{self.base.as_failure()}
    /// Transfers this exact original Throwable.
    pub fn into_failure(self)->CallbackFailure{self.base.into_failure()}
}
