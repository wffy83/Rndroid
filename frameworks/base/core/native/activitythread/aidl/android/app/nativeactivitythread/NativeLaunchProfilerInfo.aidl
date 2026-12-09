// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

/** ProfilerInfo carrier retaining its real Parcel FD until the original creator consumes it. */
parcelable NativeLaunchProfilerInfo {
    ParcelableHolder payload;
}
