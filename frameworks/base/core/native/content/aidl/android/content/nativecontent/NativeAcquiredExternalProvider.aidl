// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

import android.content.nativecontent.INativeContentProvider;
import android.content.nativecontent.INativeExternalProviderToken;

/** External ContentProviderHolder plus the server-captured, ABA-safe handle identity. */
parcelable NativeAcquiredExternalProvider {
    INativeContentProvider provider;
    INativeExternalProviderToken token;
    String[] authorities;
    String requestedAuthority;
    int userId;
    String callingTag;
    int ownerPid;
    int ownerUid;
    long generation;
}
