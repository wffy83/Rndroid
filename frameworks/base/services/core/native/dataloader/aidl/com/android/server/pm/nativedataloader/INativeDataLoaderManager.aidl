// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.pm;

// API-34 compatibility surface for the one `dataloader_manager` authority.  The physical source
// remains owner-local until Soong consumes the canonical Rust AIDL backend; the declared package,
// descriptor, transaction order, and parcel types are the framework contract.
import android.content.pm.IDataLoader;
import android.content.pm.IDataLoaderStatusListener;
import android.content.pm.DataLoaderParamsParcel;

interface IDataLoaderManager {
    boolean bindToDataLoader(int id, in DataLoaderParamsParcel params, long bindDelayMs,
            IDataLoaderStatusListener listener);
    IDataLoader getDataLoader(int dataLoaderId);
    void unbindFromDataLoader(int dataLoaderId);
}
