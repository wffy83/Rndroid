// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

/** @hide BroadcastOptions facts consumed by API-34 BroadcastRecord/modern queue policy. */
parcelable NativeBroadcastOptions {
    int deliveryGroupPolicy = 0;
    /** Original BundleMerger's narrow owner-defined rules projection, not generic extras. */
    @nullable byte[] deliveryGroupExtrasMerger;
    @nullable String deliveryGroupMatchingNamespace;
    @nullable String deliveryGroupMatchingKey;
    boolean deferUntilActive;
    boolean urgent;
    boolean interactive;
    long temporaryAllowlistDurationMillis;
    int temporaryAllowlistType = -1;
    int temporaryAllowlistReasonCode = 0;
    @nullable String temporaryAllowlistReason;
    boolean alarmBroadcast = false;
    boolean hasBackgroundActivityLaunchAllowed = false;
    boolean backgroundActivityLaunchAllowed = false;
    boolean backgroundActivityLaunchAllowedByPermission = false;
    int minimumTargetSdk;
    int maximumTargetSdk;
    long requiredCompatChange = -1;
    boolean requiredCompatChangeEnabled = true;
}
