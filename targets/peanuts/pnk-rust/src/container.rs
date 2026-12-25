//! Re-exported `.pnk` container reader/writer and canonical digest helpers from `pnk-format`.

pub use pnk_format::{
    build_pnk_zip, build_pnk_zip_with_cert, canonical_module_digest, canonical_tree_digest, is_compat_file,
    is_shader_table, is_valid_entry_path, max_entry_bytes, module_for_path, open_container, sha256_bytes, sha256_hex,
    write_container, write_container_with_cert, PnkContainer, KNOWN_MODULES, MAX_ARCHIVE_BYTES, MAX_ENTRIES,
    MAX_MANIFEST_BYTES, MAX_PATH_BYTES, MAX_TABLE_BYTES, MAX_TOML_BYTES, MAX_UNPACKED_BYTES,
};
