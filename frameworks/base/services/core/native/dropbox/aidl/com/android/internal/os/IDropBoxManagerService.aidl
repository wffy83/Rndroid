/*
 * Copyright (C) 2009 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

package com.android.internal.os;

import android.os.ParcelFileDescriptor;
import com.android.server.dropbox.NativeDropBoxEntry;

/** Native server generation of the API-34 DropBox Binder surface. */
interface IDropBoxManagerService {
    void addData(String tag, in byte[] data, int flags);
    void addFile(String tag, in ParcelFileDescriptor fd, int flags);
    boolean isTagEnabled(String tag);

    // API-34's Java implementation returns null at end-of-stream.  The source AIDL predates
    // explicit nullability; spelling it here prevents the C++ backend from manufacturing an empty
    // Entry while preserving the exact Java wire format.
    @nullable NativeDropBoxEntry getNextEntry(@nullable String tag, long millis,
            String packageName);
    @nullable NativeDropBoxEntry getNextEntryWithAttribution(@nullable String tag, long millis,
            String packageName, @nullable String attributionTag);
}
