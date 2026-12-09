// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.os.incremental;

import android.os.ParcelFileDescriptor;

parcelable IncrementalFileSystemControlParcel {
    ParcelFileDescriptor cmd;
    ParcelFileDescriptor pendingReads;
    ParcelFileDescriptor log;
    @nullable ParcelFileDescriptor blocksWritten;
}
