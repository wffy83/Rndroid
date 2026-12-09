// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WMCore visibility and focus after a transient launch ends.

use super::{ActivityTaskTransitionController, ActivityTaskTransitionParticipant, Collected,
    Presentation, Result, Transition, TransitionSurfaceState};
use crate::native_activity_task_manager::ActivityTaskManagerError;
use std::{collections::{BTreeMap, BTreeSet}, sync::Arc};

pub(super) fn refresh_prior_visibility(state: &Arc<TransitionSurfaceState>,
    participant: &dyn ActivityTaskTransitionParticipant) -> Result<Arc<TransitionSurfaceState>> {
    if state.visible && participant.committed_visibility_after_earlier_transition()? == Some(false) {
        let mut state = state.as_ref().clone();
        state.visible = false;
        return Ok(Arc::new(state));
    }
    Ok(state.clone())
}

impl Transition {
    pub(super) fn finish_transient_visibility(&self, controller: &ActivityTaskTransitionController,
        presentation: &Presentation, members: &[Collected], sent_at_ns: i64,
        additional_activities: &mut Vec<Arc<dyn ActivityTaskTransitionParticipant>>) -> Result {
        let roots = self.fields().transient_hide_tasks.clone();
        let mut hidden = BTreeMap::new();
        let reconciled = self.reconcile_transient_hide_tasks(controller, &roots, members, &mut hidden);
        let collecting = controller.fields_for_transition().collecting.clone();
        let mut committed_invisible = false;
        let mut committed_launch = false;
        let mut result = reconciled;
        for member in members.iter().rev() {
            let participant = member.participant.as_ref();
            let id = participant.transition_identity();
            let hidden_by_launch = hidden.remove(&id).is_some();
            let transient_launch = self.is_transient_launch(id);
            let expected_visible = presentation.visible_at_end.contains(&id) ||
                (transient_launch && collecting.as_ref().is_some_and(|later| later.has_participant(id)));
            let commit = (|| {
                let requested = participant.transition_requested_visibility()?;
                if !requested && (hidden_by_launch || !expected_visible ||
                    participant.commit_hidden_after_screen_off()?) {
                    committed_invisible |= Self::commit_transient_invisible(participant, sent_at_ns)?;
                } else if transient_launch && requested {
                    committed_launch |= participant.finish_transient_launch()?;
                }
                Ok(())
            })();
            result = result.and(commit);
        }
        for activity in hidden.into_values() {
            let commit = Self::commit_transient_invisible(activity.as_ref(), sent_at_ns);
            if let Ok(committed) = &commit { committed_invisible |= *committed; }
            result = result.and(commit.map(|_| ()));
            additional_activities.push(activity);
        }
        if committed_invisible {
            controller.note_committed_invisibility();
        }
        if committed_launch {
            let effects = (|| {
                let service = controller.service_for_transition()?;
                let root = service.current_root_window_container()
                    .map_err(ActivityTaskManagerError::into_callback_failure)?;
                service.stop_app_switches().and(root.rank_task_layers())
            })();
            result = result.and(effects);
        }
        result
    }

    fn reconcile_transient_hide_tasks(&self, controller: &ActivityTaskTransitionController,
        roots: &[Arc<dyn ActivityTaskTransitionParticipant>], members: &[Collected],
        hidden: &mut BTreeMap<usize, Arc<dyn ActivityTaskTransitionParticipant>>) -> Result {
        if roots.is_empty() { return Ok(()); }
        let service = controller.service_for_transition()?;
        service.current_root_window_container().map_err(ActivityTaskManagerError::into_callback_failure)?
            .ensure_activities_visible_for_organizer()?;
        let collected: BTreeSet<_> = members.iter().map(|member|
            member.participant.transition_identity()).collect();
        for root in roots {
            let root_visible = root.transition_requested_visibility()?;
            root.visit_transient_hide_activities(&mut |task, activity| {
                if !collected.contains(&task) { return Ok(()); }
                if !root_visible {
                    hidden.insert(activity.transition_identity(), activity);
                } else if !activity.transition_requested_visibility()? {
                    controller.validate_after_transitions(Arc::new(move ||
                        activity.validate_transition_visibility()));
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    fn commit_transient_invisible(participant: &dyn ActivityTaskTransitionParticipant, sent_at_ns: i64)
        -> Result<bool> {
        if participant.transition_requested_visibility()? { return Ok(false); }
        let activity = participant.is_activity_for_transition_show();
        let was_visible = activity && participant.committed_visibility_after_earlier_transition()? == Some(true);
        let snapshot = if activity {
            participant.record_closing_task_snapshot((sent_at_ns > 0).then_some(sent_at_ns))
        } else { Ok(()) };
        snapshot.and(participant.commit_transition_visibility(false)).map(|()| was_visible)
    }
}
