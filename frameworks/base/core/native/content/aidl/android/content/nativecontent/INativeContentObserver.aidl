// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

import android.content.nativecontent.NativeContentUri;

oneway interface INativeContentObserver {
    void onChange(boolean selfChange, in NativeContentUri[] uris, int flags, int userId);
}
