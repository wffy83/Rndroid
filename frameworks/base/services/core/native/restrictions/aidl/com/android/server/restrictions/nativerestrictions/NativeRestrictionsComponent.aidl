// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.restrictions.nativerestrictions;

/** @hide Explicit Android component selected for the active Restrictions Provider. */
parcelable NativeRestrictionsComponent {
    String packageName;
    String className;
}
