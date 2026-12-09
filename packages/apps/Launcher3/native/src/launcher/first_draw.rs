// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher's original anonymous first-root-onDraw listener and its lambda.
//! It does not cause a draw, bind completion or a synthetic startup result.
use crate::logging::startup_latency_logger::{Event,StartupLatencyLogger};
use native_activity_client::ActivitySource;
use native_handler_runtime::{CallbackFailure,CallbackToken,Handler,RunnableAction};
use native_view_client::{DrawAction, ViewResult, ViewWeak};
use std::rc::{Rc, Weak};

struct FirstDraw {
    same: Weak<FirstDraw>,
    logger:Rc<StartupLatencyLogger>,
    root:ViewWeak,
    source:ActivitySource,
    main:Handler,
}
struct RemoveListener {
    listener:Rc<FirstDraw>,
}
impl DrawAction for FirstDraw {
    fn draw(&self)->Result<(),CallbackFailure>{
        self.logger.log_end(Event::TotalDuration).log().reset();
        let listener = self.same.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let task = Rc::new(RemoveListener { listener });
        let source=self.source.rooted_shared()?;
        // Original ignores the boolean. False is not an inline remove or retry;
        // rejection retires the same lambda while its outer source stays live.
        let _accepted=self.main.post_front_local(task,CallbackToken::new(),&source)?;
        Ok(())
    }
}

/// Adds the actual original listener only AFTER onInitialBindComplete's
/// cardinality/end-event prefix. Caller already holds the SAME Launcher root.
pub fn add(root:&ViewResult,logger:Rc<StartupLatencyLogger>,source:ActivitySource,
    main:&Handler)->Result<(),CallbackFailure>{
    let root_binding = root.weak_binding()?;
    let listener = Rc::new_cyclic(|same| FirstDraw {
        same: same.clone(), logger, root: root_binding, source, main: main.clone(),
    });
    root.view().view_tree_observer()?.add_draw_action(listener.clone(), Some(&listener.root), &[])
}
impl RunnableAction for RemoveListener {
    fn run(&self) -> Result<(), CallbackFailure> {
        let root = self.listener.root.rooted()?;
        root.view().view_tree_observer()?.remove_draw_action(self.listener.clone())
    }
}
