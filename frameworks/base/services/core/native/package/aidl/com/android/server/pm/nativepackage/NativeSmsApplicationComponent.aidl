// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/** One ordered ResolveInfo component used by SmsApplication's seven Context PM queries. */
parcelable NativeSmsApplicationComponent {
    String packageName;
    String className;
    int uid;
    @nullable String permission;
}
