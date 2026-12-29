//! Cross-directory file color tags persisted via JSONL and NTFS ADS (`FS-P2-04`).

pub mod ads;
pub mod store;

pub use ads::{
    TAGS_ADS_STREAM_NAME, ads_stream_path, is_likely_cloud_sync_path, read_tags_ads,
    should_write_ads, volume_supports_named_streams, write_tags_ads_preserving_mtime,
};
pub use store::{TagJournalOp, TagStore, default_tag_defs};
