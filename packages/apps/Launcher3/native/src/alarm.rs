// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Alarm construction/cancel state used by Workspace's private
//! SpringLoadedDragController. No timeout is posted during this constructor.
use native_handler_runtime::{CallbackFailure,Handler};
use std::{cell::{Cell,RefCell},rc::Rc};

pub(crate) trait OnAlarmListener{
    /// Invocation requires the same complete enclosing Workspace source.
    unsafe fn on_alarm(&self,alarm:&Alarm)->Result<(),CallbackFailure>;
}
pub(crate) struct Alarm{
    _handler:Handler,
    _trigger_time:Cell<i64>,_waiting_for_callback:Cell<bool>,
    listener:RefCell<Option<Rc<dyn OnAlarmListener>>>,
    pending:Cell<bool>,last_set_timeout:Cell<i64>,
}
impl Alarm{
    pub(crate) fn new()->Result<Self,CallbackFailure>{
        // Original new Handler(), including its actual no-current-Looper error.
        let handler=Handler::new_current()?;
        Ok(Self{_handler:handler,_trigger_time:Cell::new(0),_waiting_for_callback:Cell::new(false),
            listener:RefCell::new(None),pending:Cell::new(false),last_set_timeout:Cell::new(0)})
    }
    pub(crate) fn set_on_alarm_listener(&self,listener:Rc<dyn OnAlarmListener>){
        let old=self.listener.replace(Some(listener));drop(old);
    }
    pub(crate) fn clear_on_alarm_listener(&self){let old=self.listener.replace(None);drop(old);}
    /// Original cancelAlarm does not remove a pending Handler callback.
    pub(crate) fn cancel_alarm(&self){self.pending.set(false);}
    pub(crate) fn alarm_pending(&self)->bool{self.pending.get()}
    pub(crate) fn last_set_timeout(&self)->i64{self.last_set_timeout.get()}
    // setAlarm/run's active timeout path is not selected by initial layout and
    // is not replaced by a successful empty post or a synthetic timer here.
}
