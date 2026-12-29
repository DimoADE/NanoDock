//! Isolated STA Windows Shell worker, volume/known-folder enumeration, Restart Manager,
//! taskbar progress, isolated shell extension host, UAC/ACL helpers, and custom commands.

pub mod acl_takeover;
mod actions;
pub mod cloud;
mod context_menu;
pub mod custom_commands;
pub mod inuse;
pub mod net_probe;
mod network;
pub mod shell_host;
mod sta_worker;
pub mod taskbar_progress;
pub mod thumb_host;
pub mod video_host;
mod volumes;

pub use acl_takeover::{
    ElevatedOpRequest, ElevatedOpResponse, FILES_ELEVATED_FLAG, dispatch_files_elevated_cli,
    execute_elevated_op_request, grant_current_user_dir_access, launch_elevated_op_via_uac,
    read_elevated_request_file, read_elevated_response_file, validate_acl_takeover_target,
    write_elevated_request_file, write_elevated_response_file,
};
pub use actions::open_in_terminal;
pub use cloud::{
    IO_REPARSE_TAG_MOUNT_POINT, IO_REPARSE_TAG_SYMLINK, cloud_state_from_attributes,
    cloud_state_from_attributes_and_tag, create_symlink, is_in_cloud_sync_root,
    is_online_only_path, is_symlink_or_junction_tag, parse_reparse_data_buffer,
    probe_cloud_file_state, probe_path_cloud_state_no_open, read_reparse_target,
};
pub use context_menu::default_quick_actions;
pub use custom_commands::{
    CustomCommandsStore, apply_shell_menu_pins_and_order, execute_custom_command,
    expand_command_args, matching_commands_for_entry,
};
pub use inuse::{is_access_denied, is_sharing_or_lock_violation, query_locking_processes};
pub use net_probe::{
    DEFAULT_NEGATIVE_TTL, DEFAULT_PROBE_TIMEOUT, NetProbeCache, SMB_PORT, extract_unc_host,
    global_net_probe, invalidate_host, probe_smb_host,
};
pub use network::{
    enumerate_network_root, enumerate_unc_server_shares, is_unc_server_root,
    parent_browse_location, unc_server_name, unc_share_parent_server,
};
pub use shell_host::{
    FILES_SHELL_HOST_FLAG, IsolatedShellHostClient, ShellHostCircuitState, ShellHostConfig,
    ShellHostRequest, ShellHostResponse, decode_shell_host_request, decode_shell_host_response,
    dispatch_files_shell_host_cli, encode_shell_host_request, encode_shell_host_response,
    run_shell_host_loop,
};
pub use sta_worker::{StaShellWorker, StaWorkerStats};
pub use taskbar_progress::{TaskbarProgressState, apply_taskbar_progress};
pub use thumb_host::{
    ExtractedShellThumbnail, FILES_THUMB_HOST_FLAG, IsolatedThumbHostClient, MAX_SHELL_THUMB_EDGE,
    ThumbHostCircuitState, ThumbHostConfig, ThumbHostRequest, ThumbHostResponse,
    bgra_dib_to_straight_rgba, decode_thumb_host_request, decode_thumb_host_response,
    dispatch_files_thumb_host_cli, encode_thumb_host_request, encode_thumb_host_response,
    is_shell_thumbnail_fallback_extension, run_thumb_host_loop,
};
pub use video_host::{
    DecodedVideoFrame, FILES_VIDEO_HOST_FLAG, IsolatedVideoHostClient, MAX_VIDEO_FRAME_EDGE,
    VideoHostCircuitState, VideoHostConfig, VideoHostRequest, VideoHostResponse,
    bgra_stride_to_rgba, decode_video_host_request, decode_video_host_response,
    dispatch_files_video_host_cli, downscale_rgba_bilinear, encode_video_host_request,
    encode_video_host_response, run_video_host_loop,
};
pub use volumes::{detect_onedrive_paths, enumerate_known_folders, enumerate_volumes};
