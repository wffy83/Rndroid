// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativecrossprofileapps;

import com.android.server.pm.nativecrossprofileapps.NativeCrossProfileComponent;
import com.android.server.pm.nativecrossprofileapps.NativeCrossProfileIntentExtra;

/** @hide Typed structural Intent plus the CrossProfileApps operation's typed extras. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeCrossProfileIntent {
    @nullable String action;
    @nullable String dataUri;
    @nullable String mimeType;
    @nullable String identifier;
    @nullable String packageName;
    @nullable NativeCrossProfileComponent component;
    String[] categories;
    int flags;
    NativeCrossProfileIntentExtra[] extras;
}
