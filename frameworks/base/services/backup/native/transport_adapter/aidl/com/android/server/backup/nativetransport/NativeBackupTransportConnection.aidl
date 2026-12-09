// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativetransport;

import com.android.server.backup.nativetransport.INativeBackupTransportConnectionCapability;

/**
 * Adapter-issued identity for one D03 TransportConnection bind lease.
 *
 * `generation` is a positive signed-long projection of that lease's D03 connection ID;
 * `capability` is the non-forgeable Binder identity that authorizes the generation. Both fields
 * must match the already-active endpoint connection on every stateful request.
 */
parcelable NativeBackupTransportConnection {
    long generation;
    INativeBackupTransportConnectionCapability capability;
}
