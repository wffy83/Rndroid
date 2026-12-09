// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

/** @hide One entry in ActivityManager's application-bind ServiceManager cache. */
parcelable NativeApplicationService {
    @utf8InCpp String name;
    IBinder service;
}
