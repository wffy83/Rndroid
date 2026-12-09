// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.pm;

import android.content.pm.IDataLoaderStatusListener;
import android.content.pm.DataLoaderParamsParcel;
import android.content.pm.FileSystemControlParcel;
import android.content.pm.InstallationFileParcel;

// API-34 endpoint returned by an actual application DataLoaderService component.
oneway interface IDataLoader {
    void create(int id, in DataLoaderParamsParcel params,
            in FileSystemControlParcel control, IDataLoaderStatusListener listener);
    void start(int id);
    void stop(int id);
    void destroy(int id);
    void prepareImage(int id, in InstallationFileParcel[] addedFiles,
            in @utf8InCpp String[] removedFiles);
}
