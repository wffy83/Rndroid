// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeBroadcastOptions;
import android.app.nativeactivitythread.NativeBroadcastResult;
import android.app.nativeactivitythread.NativeIntent;

/** @hide Context broadcast operation with action-owner opaque payload. */
parcelable NativeBroadcastRequest {
    String callingPackage;
    @nullable String callingFeatureId;
    NativeIntent intent;
    byte[] ownerPayload;
    @nullable String resolvedType;
    String[] requiredPermissions;
    String[] excludedPermissions;
    String[] excludedPackages;
    int appOp = -1;
    NativeBroadcastOptions options;
    @nullable IBinder resultTo;
    NativeBroadcastResult initialResult;
    boolean ordered;
    boolean sticky;
    int userId;
    /** Sorted AppsFilter appIds for this concrete user; null is unrestricted. */
    @nullable int[] broadcastAllowList;
    boolean timeoutExempt;
    boolean shareIdentity;
}
