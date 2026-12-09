// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.content.nativecontent.NativeContentProviderInfo;

/**
 * @hide Generation-bound, ordered ContentProvider portion of one bindApplication transaction.
 *
 * providers is deliberately non-null. A zero-length array is the valid representation of an
 * authoritative empty Package snapshot; absence is represented only by the enclosing
 * NativeBindApplicationData presence/version discriminator.
 */
parcelable NativeContentProviderBindBatch {
    long processGeneration;
    long packageGeneration;
    NativeContentProviderInfo[] providers;
}
