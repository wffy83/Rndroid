// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TCNC MainHandler, using real pooled Message fields and the
//! existing Handler/Looper. Only frozen-list and rotation events are selected.
use super::*;
use native_framework::{native_message_client::Message,native_handler_runtime_owner as owner};
use native_framework::native_activity_task_manager_framework::task_stack_listener::Event as FrameEvent;
use native_framework::native_activity_task_manager_framework::task_snapshot::TaskSnapshot;
const NOTIFY_ACTIVITY_RESTART_ATTEMPT: i32 = 4;
const NOTIFY_FORCED_RESIZABLE: i32 = 6;

struct LaunchNotificationDispatch {
    listeners: Arc<native_framework::native_remote_callback_list::RemoteCallbackList>,
    monitor: Arc<Monitor>,
}

impl owner::TypedEventDispatcher<FrameEvent> for LaunchNotificationDispatch {
    fn dispatch(&self, event: FrameEvent) {
        self.try_dispatch(event).expect("Task launch notification failed");
    }

    fn try_dispatch(&self, event: FrameEvent) -> Result<(), owner::CallbackFailure> {
        task_stack_remote_broadcast(&self.listeners, &self.monitor, event)
            .map_err(|failure| unsafe { owner::CallbackFailure::from_owned_runtime_handle(
                failure.into_owned_handle()) })
    }
}
struct Dispatch{
    list:Arc<native_framework::native_remote_callback_list::RemoteCallbackList>,
    monitor:Arc<Monitor>,
}
impl owner::RustMessageDispatcher for Dispatch{
    fn class_name(&self)->&'static str{"com.android.server.wm.TaskChangeNotificationController$MainHandler"}
    unsafe fn handle_message(&self,message:*const std::ffi::c_void)->Result<(),owner::CallbackFailure>{
        let fields=native_framework::native_message::native_message_scalars(message);
        let event=match fields.what{23=>FrameEvent::RecentFrozen(fields.arg1!=0),26=>FrameEvent::ActivityRotation(fields.arg1),
            _=>return Err(owner::CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "TCNC other MainHandler events retain their existing separate selected bindings")))};
        task_stack_remote_broadcast(&self.list,&self.monitor,event)
            .map_err(|cause|owner::CallbackFailure::from_owned_runtime_handle(cause.into_owned_handle()))
    }
}
pub(super) fn handler(source:&Handler,list:&Arc<native_framework::native_remote_callback_list::RemoteCallbackList>,monitor:&Arc<Monitor>)->Handler{
    unsafe{Handler::from_owned_native_handle(owner::new_rust_message_handler_on_owned_queue(
        source.queue().into_owned_native_handle(),false,Arc::new(Dispatch{list:list.clone(),monitor:monitor.clone()})))}
}
fn obtain(handler:&Handler,what:i32,arg1:i32)->Message{
    let message=Message::obtain();message.set_target(Some(handler));
    message.set_what(what);message.set_arg1(arg1);message.set_arg2(0);message
}
impl TaskChangeNotificationController{
    pub(in crate::native_activity_task_manager) fn notify_activity_restart_attempt(self: &Arc<Self>, info: Arc<TaskDescriptionInfo>,
        home_visible: bool, cleared: bool, was_visible: bool) -> Result<(), CallbackFailure> {
        self.main_handler.remove_messages(NOTIFY_ACTIVITY_RESTART_ATTEMPT);
        let event = FrameEvent::ActivityRestartAttempt(Some(info.clone()), home_visible, cleared, was_visible);
        self.for_local_listeners(event.clone(), |listener| listener.on_activity_restart_attempt(
            &info, home_visible, cleared, was_visible).map_err(local_listener_failure))?;
        self.post_launch_notification(NOTIFY_ACTIVITY_RESTART_ATTEMPT, event)
    }

    /// Original forced-resize callbacks (local immediately, remote on MainHandler).
    pub fn notify_activity_forced_resizable(self: &Arc<Self>, package: Vec<u16>, task_id: i32,
        reason: i32) -> Result<(), CallbackFailure> {
        self.main_handler.remove_messages(NOTIFY_FORCED_RESIZABLE);
        let event = FrameEvent::ActivityForcedResizable(Some(package.clone()), task_id, reason);
        self.for_local_listeners(event.clone(), |listener| listener.on_activity_forced_resizable(
            &package, task_id, reason).map_err(local_listener_failure))?;
        self.post_launch_notification(NOTIFY_FORCED_RESIZABLE, event)
    }

    fn post_launch_notification(self: &Arc<Self>, what: i32, event: FrameEvent)
        -> Result<(), CallbackFailure> {
        let dispatch = Arc::new(LaunchNotificationDispatch {
            listeners: self.remote_listeners.clone(),
            monitor: self.remote_listeners_monitor.clone(),
        });
        post_owner_message(&self.main_handler, event, dispatch, 0, owner::MessageOptions {
            what, ..Default::default()
        }, self.clone())
    }

    /// Local original callbacks precede delivery of message 15 on the same MainHandler.
    pub fn notify_task_snapshot_changed(&self, task: i32, snapshot: Arc<TaskSnapshot>)
        -> Result<(), CallbackFailure> {
        let event = FrameEvent::SnapshotChanged(task, Some(snapshot.clone()));
        let remote = self.remote_listeners.clone();
        let monitor = self.remote_listeners_monitor.clone();
        self.for_local_listeners(event.clone(), |listener|
            listener.on_task_snapshot_changed(task, &snapshot).map_err(local_listener_failure))?;
        let queue = native_framework::native_handler_runtime::HandlerExecutor::new(&self.main_handler);
        match queue.execute_fallible(move || task_stack_remote_broadcast(&remote, &monitor, event)) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    /// Original obtainMessage(23, frozen ? 1 : 0, 0) happens BEFORE locals.
    /// If a local callback throws, the acquired Message is not sent or recycled.
    pub fn notify_task_list_frozen(&self,frozen:bool)->Result<(),CallbackFailure>{
        let message=obtain(&self.main_handler,23,i32::from(frozen));
        self.for_local_listeners(FrameEvent::RecentFrozen(frozen),|listener|listener.on_recent_task_list_frozen_changed(frozen).map_err(local_listener_failure))?;
        message.send_to_handler(&self.main_handler).map(|_|())
    }
    /// Original obtainMessage(26, displayId, 0), locals, then sendToTarget.
    pub fn notify_on_activity_rotation(&self,display_id:i32)->Result<(),CallbackFailure>{
        let message=obtain(&self.main_handler,26,display_id);
        self.for_local_listeners(FrameEvent::ActivityRotation(display_id),|listener|listener.on_activity_rotation(display_id).map_err(local_listener_failure))?;
        message.send_to_handler(&self.main_handler).map(|_|())
    }
}
