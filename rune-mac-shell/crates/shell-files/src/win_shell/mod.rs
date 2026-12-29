//! Isolated STA Windows Shell worker, volume/known-folder enumeration, and shell actions.

mod actions;
pub mod cloud;
mod context_menu;
pub mod net_probe;
mod network;
mod sta_worker;
mod volumes;

pub use actions::open_in_terminal;
pub use cloud::{
    IO_REPARSE_TAG_MOUNT_POINT, IO_REPARSE_TAG_SYMLINK, cloud_state_from_attributes,
    cloud_state_from_attributes_and_tag, create_symlink, is_in_cloud_sync_root,
    is_online_only_path, is_symlink_or_junction_tag, parse_reparse_data_buffer,
    probe_cloud_file_state, probe_path_cloud_state_no_open, read_reparse_target,
};
pub use context_menu::default_quick_actions;
pub use net_probe::{
    DEFAULT_NEGATIVE_TTL, DEFAULT_PROBE_TIMEOUT, NetProbeCache, SMB_PORT, extract_unc_host,
    global_net_probe, invalidate_host, probe_smb_host,
};
pub use network::{
    enumerate_network_root, enumerate_unc_server_shares, is_unc_server_root,
    parent_browse_location, unc_server_name, unc_share_parent_server,
};
pub use sta_worker::StaShellWorker;
pub use volumes::{detect_onedrive_paths, enumerate_known_folders, enumerate_volumes};
