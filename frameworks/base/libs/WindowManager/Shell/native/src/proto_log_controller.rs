// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/ProtoLogController.java
// Copyright (C) 2022 The Android Open Source Project

//! Original ProtoLogController ctor/onInit, not execution of tracing commands.
use crate::{handler_executor::Runnable,shell_command_handler::{CommandAction,ShellCommandHandler},
    shell_init::ShellInit,shell_protolog::ShellProtoLog};
use native_handler_runtime::CallbackFailure;
use native_print_writer_output_sdk::PrintWriter;
use native_protolog_base_sdk::Base;
use once_cell::sync::OnceCell;
use std::sync::{Arc,Weak};
/// Actual same controller registered first, before original final field assignments.
pub struct ProtoLogController{
    command:OnceCell<Weak<ShellCommandHandler>>,_base:OnceCell<Arc<Base>>,
}
impl ProtoLogController{
    /// Original registration -> command assignment -> same ShellProtoLog singleton.
    pub fn new(init:&Arc<ShellInit>,command:&Arc<ShellCommandHandler>,logging:&ShellProtoLog)
        ->Result<Arc<Self>,CallbackFailure>{
        let owner=Arc::new(Self{command:OnceCell::new(),_base:OnceCell::new()});
        let same=owner.clone();
        init.add_init_callback(Runnable::new(move||same.on_init()),"ProtoLogController")?;
        // If addInitCallback logging fails, escaped this retains unassigned
        // original fields; an eventual callback must not invent final values.
        assert!(owner.command.set(Arc::downgrade(command)).is_ok(),"original command assigned once");
        let base=logging.singleton()?;
        assert!(owner._base.set(base).is_ok(),"original ShellProtoLog final assigned once");
        Ok(owner)
    }
    fn on_init(self:&Arc<Self>)->Result<(),CallbackFailure>{
        let command=self.command.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .upgrade().ok_or_else(retired)?;
        command.add_command_callback("protolog".to_owned(),self.clone(),"ProtoLogController")
    }
}
impl CommandAction for ProtoLogController{
    fn on_shell_command(&self,_args:&[Vec<u16>],_writer:&PrintWriter)->Result<bool,CallbackFailure>{
        Err(boundary("ProtoLogController actual trace/status command consumer is not paired"))
    }
    fn print_help(&self,_writer:&PrintWriter,_prefix:&str)->Result<(),CallbackFailure>{
        Err(boundary("ProtoLogController actual help Writer consumer is not paired"))
    }
}
fn retired()->CallbackFailure{boundary("ProtoLogController original component graph retired")}
fn boundary(message:&'static str)->CallbackFailure{CallbackFailure::new(std::io::Error::new(
    std::io::ErrorKind::Unsupported,message))}
