// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original RateEstimator updates from NotificationUsageStats' actual post/update writers.
//!
//! AggregatedStats owns one instance for the global entry and one for each package. The
//! NotificationUsageStats monitor still surrounds the updates; this is not a shared estimator
//! or an independently locked rate service. The unconsumed quota-query prefix is not restored.

pub(in crate::notification_manager_service) struct RateEstimator {
    last_event_time_ms: Option<i64>,
    interarrival_time_seconds: f64,
}

impl RateEstimator {
    pub(in crate::notification_manager_service) fn new() -> Self {
        Self { last_event_time_ms: None, interarrival_time_seconds: 1000.0 }
    }

    pub(in crate::notification_manager_service) fn update(&mut self, now_ms: i64) -> f32 {
        let rate = if let Some(last_ms) = self.last_event_time_ms {
            // Java long subtraction wraps before conversion to double.
            let dt = (now_ms.wrapping_sub(last_ms) as f64 / 1000.0).max(0.0005);
            self.interarrival_time_seconds =
                0.8 * self.interarrival_time_seconds + (1.0 - 0.8) * dt;
            (1.0 / self.interarrival_time_seconds) as f32
        } else {
            0.0
        };
        self.last_event_time_ms = Some(now_ms);
        rate
    }
}
