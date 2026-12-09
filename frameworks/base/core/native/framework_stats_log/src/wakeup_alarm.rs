// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Generated WAKEUP_ALARM_OCCURRED overloads, using the same framework-statsd owner/encoder.
use native_stats_event::Builder;
use crate::native_power_manager_interface::{WorkChain, WorkSourceEntry};

fn write(uids: &[i32], tags: &[Option<&str>], tag: Option<&str>, package: Option<&str>, bucket: i32) {
    let mut event = Builder::new(35);
    event.write_attribution_chain(uids, tags).write_string(tag).write_string(package).write_int(bucket);
    // Original generated usePooledBuffer/build/StatsLog.write. This void statistics sink
    // never converts a socket failure into an Alarm/AMS exception; Drop releases the encoder.
    event.write();
}

/// Original generated write_non_chained: one UID and its nullable attribution tag.
pub fn wakeup_alarm_occurred_non_chained(uid: i32, attribution_tag: Option<&str>,
    tag: Option<&str>, package: Option<&str>, bucket: i32) {
    write(&[uid], &[attribution_tag], tag, package, bucket);
}

/// Original WorkSource overload emits every flat entry, then every active WorkChain. The
/// power owner publishes validated arrays; backing-array tails are not getUids/getTags data.
pub fn wakeup_alarm_occurred(entries: &[WorkSourceEntry], chains: &[WorkChain],
    tag: Option<&str>, package: Option<&str>, bucket: i32) {
    for entry in entries {
        wakeup_alarm_occurred_non_chained(entry.uid as i32, entry.package_name.as_deref(),
            tag, package, bucket);
    }
    for chain in chains {
        let size = usize::try_from(chain.size).expect("published WorkChain size");
        let tags: Vec<_> = chain.tags[..size].iter().map(|tag| tag.as_deref()).collect();
        write(&chain.uids[..size], &tags, tag, package, bucket);
    }
}
