// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

import android.content.nativecontent.NativeContentStringUtf16;

/** Folded native value; kind selects scalar/arrays or an original typed object carrier. */
parcelable NativeContentValue {
    int kind;
    @nullable String stringValue;
    long integerValue;
    double doubleValue;
    boolean booleanValue;
    @nullable byte[] blobValue;
    @nullable NativeContentStringUtf16[] stringArrayValue;
    // Only the MemoryIntArray carrier is accepted, not arbitrary extension objects.
    // Local dispatch retains the same object; Parcel transport duplicates its FD.
    ParcelableHolder memoryIntArrayValue;
    // Original list reference locally; remote transport uses the original Parcel list writer.
    ParcelableHolder parcelableListValue;
    // RemoteCallback.writeToParcel/readFromParcel is exactly one strong IRemoteCallback.
    @nullable IBinder remoteCallbackValue;
    // Original Bundle.putBinder/getBinder value, not a Parcelable/APP pointer.
    @nullable IBinder binderValue;
    // Original Bundle int[] value; distinct from shared MemoryIntArray.
    @nullable int[] intArrayValue;
    // Original Bundle Parcelable. The receiving Content operation resolves the
    // declaring class and constructs its original object only across Binder.
    ParcelableHolder parcelableValue;
}
