// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

import android.content.nativecontent.INativeContentProviderConnection;

/** One AMS-owned stable or unstable reference on a remote provider. */
parcelable NativeCountedProviderReference {
    @nullable INativeContentProviderConnection connection;
    /** Monotonic AMS connection generation; never a client-generated Binder identity. */
    long generation;
    /** 0 = stable, 1 = unstable. */
    int referenceKind;
}
