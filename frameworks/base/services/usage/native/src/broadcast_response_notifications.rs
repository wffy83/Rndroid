// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BroadcastResponseStatsTracker's original initialized event maps and notification read.
//!
//! The admitted PRE_BOOT BroadcastOptions makeBasic path retains response event ID zero;
//! the original broadcast queues filter that ID before reportBroadcastDispatched. No current
//! Native producer inserts a response event. This does not turn future positive-ID dispatch
//! into success: that writer and the non-null response/configuration branch remain unpaired.
//! Notification logging still precedes the actual nullable map lookup on every call.

use super::BroadcastResponseStatsTracker;
use native_handler_runtime::CallbackFailure;
use std::collections::BTreeMap;

// No BroadcastEvent is constructed by these initializers. Its eventual actual dispatch
// writer must supply all identity fields and the original ordered timestamp queue.
pub(super) struct BroadcastEvent {
    _retained_source_uid: i32,
    _retained_target_package: String,
    _retained_target_user: i32,
    _retained_id_for_response_event: i64,
    _retained_timestamps_ms: std::collections::VecDeque<i64>,
}

#[derive(Default)]
struct UserBroadcastEvents {
    // Original ArrayMap package equality. This admitted nullable lookup has no iteration;
    // a future put/remove writer must also preserve Java signed-hash/collision ordering.
    broadcast_events: Vec<(String, Vec<BroadcastEvent>)>,
}

struct UserBroadcastResponseStats {
    // Original event-keyed response values are created only by dispatch/session accounting.
    _retained_response_stats: Vec<(BroadcastEvent, BroadcastResponseStats)>,
}

struct BroadcastResponseStats {
    _retained_package: String,
    _retained_id: i64,
    _retained_broadcasts_dispatched: i32,
    _retained_notifications_posted: i32,
    _retained_notifications_updated: i32,
    _retained_notifications_cancelled: i32,
}

#[derive(Default)]
pub(super) struct ResponseMaps {
    // Both are original class-field initializers, not per-call empty results. They belong to
    // this tracker and survive notification reports and RoleManager invalidation callbacks.
    user_broadcast_events: BTreeMap<i32, UserBroadcastEvents>,
    // Separate sourceUID -> targetUser -> responseStats ownership must not be merged into
    // the dispatch map just because the current admitted constructor initializes both empty.
    _retained_user_response_stats: BTreeMap<i32, BTreeMap<i32, UserBroadcastResponseStats>>,
}

impl ResponseMaps {
    pub(super) fn new() -> Self { Self::default() }

    fn broadcast_events(&self, package: &str, user: i32) -> Option<&[BroadcastEvent]> {
        let events = self.user_broadcast_events.get(&user)?;
        events.broadcast_events.iter().find(|(name, _)| name == package)
            .map(|(_, events)| events.as_slice())
    }
}

impl BroadcastResponseStatsTracker {
    pub(super) fn report_notification_event(&self, event_type: i32, package: &str, user: i32,
        timestamp_ms: i64) -> Result<(), CallbackFailure> {
        // Release the logger monitor before acquiring the original tracker mLock. Failure
        // later in the response branch must not undo this already-written notification ring.
        self.logger.log_notification_event(event_type, package, user, timestamp_ms)?;
        let _monitor = self.state_monitor.enter();
        let no_events = {
            let state = self.state_lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.broadcast_maps.broadcast_events(package, user).is_none()
        };
        if no_events { return Ok(()); }

        // Original does not skip configuration reads for a present-but-empty ArraySet. Only
        // a null owner lookup takes the return above. This is the actual next reached query,
        // not a constructor/publication gate or a fake success for a future dispatch writer.
        Err(CallbackFailure::from_boxed(crate::native_usage_stats_service::unfinished(
            "BroadcastResponseStatsTracker AppStandby.getBroadcastResponseWindowDurationMs and session response accounting are unpaired")))
    }
}
