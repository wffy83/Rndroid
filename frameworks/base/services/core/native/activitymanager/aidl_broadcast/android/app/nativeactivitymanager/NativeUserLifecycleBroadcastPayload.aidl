// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitymanager;

/** @hide ActivityManager/UserController-owned extras routed opaquely by BroadcastQueue. */
parcelable NativeUserLifecycleBroadcastPayload {
    int userId;
    boolean hasLegacyUserHandleExtra;
    boolean hasUserExtra;
    boolean hasShutdownUserspaceOnlyExtra;
    boolean shutdownUserspaceOnly;
}
