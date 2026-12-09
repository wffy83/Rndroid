// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

/** @hide Ordered broadcast result plus action-owner opaque result payload. */
parcelable NativeBroadcastResult {
    int resultCode;
    @nullable String resultData;
    byte[] resultPayload;
    boolean abort;
}
