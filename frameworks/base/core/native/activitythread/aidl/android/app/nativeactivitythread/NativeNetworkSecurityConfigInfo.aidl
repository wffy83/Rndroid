// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;
/** @hide Original ApplicationInfo source facts, not a resolved policy or Storage receipt. */
parcelable NativeNetworkSecurityConfigInfo {
    int flags;
    int privateFlags;
    int targetSdk;
    int configResource;
    boolean instantApp;
    @nullable String processName;
}
