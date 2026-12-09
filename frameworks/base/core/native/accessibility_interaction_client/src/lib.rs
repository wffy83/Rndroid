// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AccessibilityInteractionClient's process-local direct-connection count.
//!
//! The current system_server consumer is AccessibilityManager.isEnabled. The original count
//! starts at zero; this path has no ViewRootImpl instance or direct-connection producer.
//! This original owner, not an AccessibilityManager instance, owns the count. The only admitted
//! consumer belongs to the existing AccessibilityManager shared artifact; graph integration
//! must preserve that single definition rather than embedding copies in consumer artifacts.
//! Each APP process must continue to have its own state.
//!
//! Direct connection creation/removal and their connection-cache monitor are not migrated here.
//! When a real writer is admitted, it must update this same count after the original successful
//! cache insertion, or after the original direct-connection type check before removal. This
//! module does not expose a guessed-success writer or substitute the count for service state.

use std::sync::atomic::{AtomicI32, Ordering};

// Original sDirectConnectionCount initializer. The original getter does not acquire the
// connection-cache monitor; future writers must retain their own original monitor boundary.
static DIRECT_CONNECTION_COUNT: AtomicI32 = AtomicI32::new(0);

/// Original AccessibilityInteractionClient.hasAnyDirectConnection process-local read.
pub fn has_any_direct_connection() -> bool {
    DIRECT_CONNECTION_COUNT.load(Ordering::Relaxed) > 0
}
