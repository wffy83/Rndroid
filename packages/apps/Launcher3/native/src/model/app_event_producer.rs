// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AppEventProducer's ctor, consumer and MODEL message callback.
//! AppTarget/Event values belong to Framework. A queued message keeps the
//! producer/delegate's SAME mutable mApp field plus full Application source.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::model_delegate::ModelDelegate;
use crate::{logger::launcher_atom::{Item, ItemInfo},
    logging::stats_log_compat_manager::{ConsumerSource, StatsLogConsumer}};
use native_app_prediction_client::{AppTarget, AppTargetBuilder, AppTargetEvent,
    AppTargetEventBuilder, AppTargetId};
use native_application_client::InwardApplicationContext;
use native_component_name_sdk::ComponentName;
use native_context_sdk::Context;
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use std::sync::{Arc, Mutex, Weak};

const ACTION_LAUNCH: i32 = 1;
const ACTION_DISMISS: i32 = 2;
const ACTION_PIN: i32 = 3;
const ACTION_UNPIN: i32 = 4;
const ACTION_UNDISMISS: i32 = 5;

const CONTAINER_PREDICTION: i32 = -102;
const CONTAINER_HOTSEAT_PREDICTION: i32 = -103;
const CONTAINER_WIDGETS_PREDICTION: i32 = -111;

pub struct AppEventProducer {
    context: InwardApplicationContext,
    messages: TypedHandler<Arc<LaunchMessage>>,
    callback: Weak<ModelDelegate>,
    last_drag_item: Mutex<Option<Arc<ItemInfo>>>,
}
struct LaunchMessage {
    event: AppTargetEvent,
    client: i32,
    // LAST: captures and all APP releases finish while the outer source lives.
    original_fields: ConsumerSource,
}
struct MessageHandler(Weak<AppEventProducer>);
impl AppEventProducer {
    pub(crate) fn new(context: InwardApplicationContext, callback: Weak<ModelDelegate>)
        -> Result<Arc<Self>, CallbackFailure> {
        let model = crate::image::class_fields()?.executors(&context)?.model.clone();
        let handler = Handler::new_on_queue(Some(&model.queue()))?;
        Ok(Arc::new_cyclic(|this| Self { context, messages: handler.typed(Arc::new(MessageHandler(this.clone()))),
            callback, last_drag_item: Mutex::new(None) }))
    }
    fn send_event_for_atom(&self, atom: &ItemInfo, event_id: i32, target_predictor: i32,
        source: &ConsumerSource) -> Result<(), CallbackFailure> {
        let target = self.to_app_target(atom)?;
        self.send_event(target, atom, event_id, target_predictor, source)
    }
    fn send_event(&self, target: Option<AppTarget>, location_info: &ItemInfo, event_id: i32,
        target_predictor: i32, source: &ConsumerSource) -> Result<(), CallbackFailure> {
        // Original evaluates target != null before checking isRunningInTestHarness.
        let Some(target) = target else { return Ok(()); };
        if !crate::utilities::Utilities::is_running_in_test_harness()? {
            let builder = AppTargetEventBuilder::new(Some(&target), event_id)?;
            builder.set_launch_location(Some(&location_info.prediction_location()))?;
            let event = builder.build()?;
            let message = Arc::new(LaunchMessage { event, client: target_predictor, original_fields: source.clone() });
            // Same MODEL Looper, obtainMessage(MSG_LAUNCH,...).sendToTarget:
            // always enqueue, including if consume already runs on MODEL.
            match self.messages.send_message_with_source(message,
                MessageOptions { what: 0, ..MessageOptions::default() }, source.application()) {
                Ok(()) | Err(HandlerError::QueueClosed) => {},
                Err(HandlerError::CallbackFailed(original)) => return Err(original),
                Err(original) => return Err(CallbackFailure::new(original)),
            }
        }
        Ok(())
    }
    fn send_resume_event(&self, atom: &ItemInfo, source: &ConsumerSource) -> Result<(), CallbackFailure> {
        // Original constructs AppTarget before evaluating the test-harness
        // predicate in sendEvent; a true predicate is not an allocation skip.
        let id = AppTargetId::new(Some(&"launcher:launcher".to_utf16_vec()))?;
        let application = self.context.rooted()?;
        let package = Context::from(&application).package_name().to_utf16_vec();
        let target = AppTargetBuilder::new(Some(&id), Some(&package),
            Some(native_process_priority_client::my_user_handle()))?.build()?;
        self.send_event(Some(target), atom, ACTION_LAUNCH, CONTAINER_PREDICTION, source)
    }
    fn create_temp_folder_target(&self) -> Result<AppTarget, CallbackFailure> {
        let mut id = "folder:".to_utf16_vec();
        id.extend(native_system_clock_client::uptime_millis().to_string().encode_utf16());
        let id = AppTargetId::new(Some(&id))?;
        let application = self.context.rooted()?;
        let package = Context::from(&application).package_name().to_utf16_vec();
        AppTargetBuilder::new(Some(&id), Some(&package),
            Some(native_process_priority_client::my_user_handle()))?.build()
    }
    fn to_app_target(&self, info: &ItemInfo) -> Result<Option<AppTarget>, CallbackFailure> {
        let mut user = native_process_priority_client::my_user_handle();
        if info.is_work.unwrap_or(false) {
            let profiles = crate::image::class_fields()?.user_cache(&self.context)?.user_profiles()?;
            match profiles.into_iter().find(|&candidate| candidate != user) {
                Some(work_user) => user = work_user,
                None => return Ok(None),
            }
        }
        let (prefix, component) = match &info.item {
            Some(Item::Application { component, .. }) => ("app:", parse_nullable(component)?),
            Some(Item::Widget { component, .. }) => ("widget:", parse_nullable(component)?),
            Some(Item::Task { component, .. }) => ("app:", parse_nullable(component)?),
            Some(Item::FolderIcon { .. }) => return Ok(Some(self.create_temp_folder_target()?)),
            Some(Item::Shortcut { name, id }) => {
                if id.as_deref().map_or(false, |s| !s.is_empty()) && parse_nullable(name)?.is_some() {
                    return Err(CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::Unsupported,
                        "Unpaired: AppEventProducer ShortcutInfo target conversion")));
                }
                return Ok(None);
            }
            None => return Ok(None),
        };
        let Some(cn) = component else { return Ok(None); };
        let package = cn.package_name()?;
        let class = cn.class_name()?;
        let mut target_id = prefix.to_utf16_vec();
        target_id.extend_from_slice(&package);
        let id = AppTargetId::new(Some(&target_id))?;
        let target = AppTargetBuilder::new(Some(&id), Some(&package), Some(user))?
            .set_class_name(Some(&class))?
            .build()?;
        Ok(Some(target))
    }
}
fn parse_nullable(value: &Option<Vec<u16>>) -> Result<Option<ComponentName>, CallbackFailure> {
    match value.as_deref() {
        Some(text) if !text.is_empty() => ComponentName::unflatten(Some(text)),
        _ => Ok(None),
    }
}
impl StatsLogConsumer for AppEventProducer {
    fn consume(&self, event: i32, atom: &Arc<ItemInfo>, source: &ConsumerSource)
        -> Result<(), CallbackFailure> {
        match event {
            // LAUNCHER_APP_LAUNCH_TAP / LAUNCHER_TASK_LAUNCH_TAP / LAUNCHER_TASK_LAUNCH_SWIPE_DOWN
            // / LAUNCHER_QUICKSWITCH_LEFT / LAUNCHER_QUICKSWITCH_RIGHT
            338 | 339 | 340 | 571 | 572 =>
                self.send_event_for_atom(atom, ACTION_LAUNCH, CONTAINER_PREDICTION, source),
            // LAUNCHER_ITEM_DROPPED_ON_DONT_SUGGEST
            467 => self.send_event_for_atom(atom, ACTION_DISMISS, CONTAINER_PREDICTION, source),
            // LAUNCHER_ITEM_DRAG_STARTED
            383 => {
                let retired = self.last_drag_item.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .replace(atom.clone());
                drop(retired);
                Ok(())
            },
            // LAUNCHER_ITEM_DROP_COMPLETED
            385 => {
                let last_drag = self.last_drag_item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                let Some(last_drag) = last_drag else { return Ok(()); };
                if last_drag.is_tracked_for_hotseat_prediction() {
                    self.send_event_for_atom(&last_drag, ACTION_UNPIN, CONTAINER_HOTSEAT_PREDICTION, source)?;
                }
                if atom.is_tracked_for_hotseat_prediction() {
                    self.send_event_for_atom(atom, ACTION_PIN, CONTAINER_HOTSEAT_PREDICTION, source)?;
                }
                if atom.is_tracked_for_widget_prediction() {
                    self.send_event_for_atom(atom, ACTION_PIN, CONTAINER_WIDGETS_PREDICTION, source)?;
                }
                let retired = self.last_drag_item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                drop(retired);
                Ok(())
            },
            // LAUNCHER_ITEM_DROP_FOLDER_CREATED
            386 => {
                if atom.is_tracked_for_hotseat_prediction() {
                    let folder = self.create_temp_folder_target()?;
                    self.send_event(Some(folder), atom, ACTION_PIN, CONTAINER_HOTSEAT_PREDICTION, source)?;
                    self.send_event_for_atom(atom, ACTION_UNPIN, CONTAINER_HOTSEAT_PREDICTION, source)?;
                }
                Ok(())
            },
            // LAUNCHER_FOLDER_CONVERTED_TO_ICON
            646 => {
                if atom.is_tracked_for_hotseat_prediction() {
                    let folder = self.create_temp_folder_target()?;
                    self.send_event(Some(folder), atom, ACTION_UNPIN, CONTAINER_HOTSEAT_PREDICTION, source)?;
                    self.send_event_for_atom(atom, ACTION_PIN, CONTAINER_HOTSEAT_PREDICTION, source)?;
                }
                Ok(())
            },
            // LAUNCHER_ITEM_DROPPED_ON_REMOVE
            465 => {
                let last_drag = self.last_drag_item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                if let Some(last_drag) = last_drag {
                    if last_drag.is_tracked_for_hotseat_prediction() {
                        self.send_event_for_atom(&last_drag, ACTION_UNPIN, CONTAINER_HOTSEAT_PREDICTION, source)?;
                    }
                    if last_drag.is_tracked_for_widget_prediction() {
                        self.send_event_for_atom(&last_drag, ACTION_UNPIN, CONTAINER_WIDGETS_PREDICTION, source)?;
                    }
                }
                Ok(())
            },
            // LAUNCHER_HOTSEAT_PREDICTION_PINNED
            647 => {
                if atom.is_tracked_for_hotseat_prediction() {
                    self.send_event_for_atom(atom, ACTION_PIN, CONTAINER_HOTSEAT_PREDICTION, source)?;
                }
                Ok(())
            },
            // LAUNCHER_ONRESUME
            563 => self.send_resume_event(atom, source),
            // LAUNCHER_DISMISS_PREDICTION_UNDO
            1035 => self.send_event_for_atom(atom, ACTION_UNDISMISS, CONTAINER_HOTSEAT_PREDICTION, source),
            _ => Ok(()),
        }
    }
}
impl TypedEventDispatcher<Arc<LaunchMessage>> for MessageHandler {
    fn dispatch(&self, _message: Arc<LaunchMessage>) { unreachable!("paired original failure dispatch") }
    fn try_dispatch(&self, message: Arc<LaunchMessage>) -> Result<(), CallbackFailure> {
        let producer = self.0.upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe, "NativeBoundary: original AppEventProducer field source retired")))?;
        let callback = producer.callback.upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe, "NativeBoundary: original AppEventProducer callback field retired")))?;
        callback.on_app_target_event(&message.event, message.client)
    }
}
