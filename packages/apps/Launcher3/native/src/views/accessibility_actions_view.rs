// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AccessibilityActionsView XML constructor and StateListener on the
//! same View. General accessibility node/action entry points are outside this
//! selected constructor/state path; this class does not claim their migration.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{launcher::Launcher, launcher_state::LauncherState,
    statemanager::state_manager::{StateListener, StateListenerBody}};

use native_handler_runtime::CallbackFailure;
use native_view_client::{ConstructorContext, View, ViewClass, ViewResult, ViewWeak};
use std::rc::{Rc, Weak};

pub struct AccessibilityActionsView;
impl AccessibilityActionsView {
    pub(crate) const NAME: &'static str = "com.android.launcher3.views.AccessibilityActionsView";

    pub fn construct(context: &ConstructorContext,
        attributes: Option<&native_system_resources_client::XmlParserSdkView>,
        activity: Weak<Launcher>) -> Result<ViewResult, CallbackFailure> {
        static CLASS: ViewClass<AccessibilityActionsView> = ViewClass::new();
        let declaration = CLASS.declare_inherited(Self, Self::NAME);
        let result = View::new_subclass(context, attributes, &Self::NAME.to_utf16_vec(), declaration)?;
        // Launcher.getLauncher(context) is evaluated only after super returns.
        let activity = Launcher::from_constructor_context(Some(context), &activity)?;
        let listener = StateListener::new(AccessibilityStateListener {
            view: result.weak_binding()?,
        }, activity.activity_source()?);
        // The existing strong listener field admits this same original View.
        // A later setWillNotDraw failure leaves that accepted prefix intact.
        activity.state_manager()?.add_state_listener(&listener)?;
        result.view().set_will_not_draw(true)?;
        Ok(result)
    }
}

struct AccessibilityStateListener { view: ViewWeak }
impl StateListenerBody for AccessibilityStateListener {
    fn complete(&self, _same: &Rc<StateListener>, state: LauncherState)
        -> Result<(), CallbackFailure> {
        // StateListeners' original field graph roots the captured View for the
        // whole callback, including a reentrant list removal or returned CF.
        {
            let view = self.view.rooted()?;
            view.view().set_important_for_accessibility(
                if state == LauncherState::Normal { 1 } else { 2 })
        }
    }
}
