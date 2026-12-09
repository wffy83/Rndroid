// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

/** Native ProviderInfo path-specific read/write permission. */
parcelable NativeContentProviderPathPermission {
    String pattern;
    int type;
    @nullable String readPermission;
    @nullable String writePermission;
}
