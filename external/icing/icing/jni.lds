VERS_1.0 {
  # Original JNI call sites replaced by the real Rust/C++ language boundary.
  global:
    native_icing_engine_create;
    native_icing_engine_destroy;
    native_icing_result_release;
    native_icing_initialize;
    native_icing_get_schema;
    native_icing_get_all_namespaces;
    native_icing_get_storage_info;
    native_icing_set_schema;
    native_icing_put;
    native_icing_persist;
    native_icing_reset;
    native_icing_get_optimize_info;
    native_icing_optimize;
    native_icing_get;
    native_icing_delete;
    native_icing_delete_by_query;

  # Hide everything else
  local:
    *;
};
