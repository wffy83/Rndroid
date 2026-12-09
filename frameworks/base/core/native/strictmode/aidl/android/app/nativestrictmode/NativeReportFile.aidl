// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativestrictmode;

import android.os.ParcelFileDescriptor;

/** @hide Original verified read-only file, retained independently of the source process. */
parcelable NativeReportFile {
    @nullable ParcelFileDescriptor descriptor;
    long elfStartOffset;
    long[] identity;
}
