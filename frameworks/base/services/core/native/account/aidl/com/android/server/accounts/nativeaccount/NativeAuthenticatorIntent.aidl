// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.accounts.nativeaccount;

import com.android.server.accounts.nativeaccount.NativeBundle;

/** @hide Typed intent snapshot returned by an authenticator. */
parcelable NativeAuthenticatorIntent {
    @nullable String action;
    @nullable String packageName;
    @nullable String className;
    @nullable String dataUri;
    @nullable String mimeType;
    String[] categories;
    int flags;
    boolean hasSelector;
    NativeBundle extras;
}
