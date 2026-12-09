// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original tx55 payload, using the existing single Binder header/session.
use super::*;
pub(super) fn transact(owner:&ActivityTaskManagerAuthority,data:&BorrowedParcel<'_>,reply:&mut BorrowedParcel<'_>)
    ->Result<(),StatusCode>{
    let mut dispatch=Transaction::enter(endpoint(GET_ROOT_TASK_INFO).expect("getRootTaskInfo endpoint"))?;
    let result=(||{
        let mode=native_framework::native_binder_death::proxy::read_int(data);
        let kind=native_framework::native_binder_death::proxy::read_int(data);
        native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
        let info=owner.get_root_task_info(mode,kind)?;
        native_framework::native_binder_death::proxy::write_no_exception(reply)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        native_framework::native_binder_death::proxy::write_int(reply,i32::from(info.is_some()))
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        if let Some(info)=info{info.write_to_parcel(reply,1)?;}
        Ok::<_,native_framework::native_handler_runtime::CallbackFailure>(())
    })();
    if let Err(error)=result{return recover_configuration_original(&mut dispatch,error,data,reply);}
    dispatch.finish(data,reply);Ok(())
}
