//! Named Pipe IPC protocol, client, and Windows Service control.

pub mod client;
pub mod protocol;
pub mod service_ctl;

#[cfg(test)]
mod tests;

pub use client::{DEFAULT_CONNECT_TIMEOUT_MS, IpcClient};
pub use protocol::{
    ClientFrame, IpcVolumeInfo, MAX_FRAME_BYTES, PIPE_NAME, PIPE_SDDL, PROTOCOL_VERSION,
    PackedMftRecord, PackedUsnRecord, SERVICE_NAME, ServerFrame, decode_client_body,
    decode_server_body, encode_client_frame, encode_server_frame, read_client_frame,
    read_frame_body, read_server_frame, write_client_frame, write_server_frame,
};
pub use service_ctl::{
    ServiceStatus, install_service_elevated, query_named_service_status, query_service_status,
    uninstall_service_elevated,
};
