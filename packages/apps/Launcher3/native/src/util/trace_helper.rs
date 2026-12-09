// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original default TraceHelper.INSTANCE. The selected product has no writer
//! replacing it (the only replacement is TraceHelperForTest in test sources).
//! Flags affect that test override only; the original production methods call
//! the shared Trace API and return a null token.
use native_handler_runtime::CallbackFailure;
pub const FLAG_UI_EVENT:i32=(1<<0)|(1<<2);
pub fn begin_section(name:&str,_flags:i32){
    native_trace_client::trace_begin(1<<12,Some(name));
}
pub fn end_section(){native_trace_client::trace_end(1<<12);}
pub fn allow_ipcs<T>(name:&str,call:impl FnOnce()->Result<T,CallbackFailure>)
    ->Result<T,CallbackFailure>{
    begin_section(name,1<<1);
    let result=call();
    end_section();
    result
}
