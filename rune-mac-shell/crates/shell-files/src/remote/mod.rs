//! Built-in remote filesystem protocols: WebDAV, FTP/FTPS, and SFTP (`FS-P2-01`).

use std::io;

use crate::model::{FileEntry, RemoteConnectionProfile, RemoteProtocol, RemoteUri};

pub mod ftp;
pub mod sftp;
pub mod store;
pub mod webdav;

/// Unified protocol backend contract for WebDAV, FTP/FTPS, and SFTP operations.
pub trait RemoteFilesystem: Send + Sync {
    /// Protocol variant served by this implementation.
    fn protocol(&self) -> RemoteProtocol;

    /// Lists direct child entries inside the remote directory `uri`.
    fn list_dir(
        &self,
        uri: &RemoteUri,
        profile: &RemoteConnectionProfile,
        credentials: &dyn RemoteCredentialStore,
    ) -> io::Result<Vec<FileEntry>>;

    /// Reads up to `max_bytes` from the remote file at `uri`.
    fn read_bytes(
        &self,
        uri: &RemoteUri,
        profile: &RemoteConnectionProfile,
        credentials: &dyn RemoteCredentialStore,
        max_bytes: usize,
    ) -> io::Result<Vec<u8>>;

    /// Uploads `data` to the remote file path at `uri` (creating or overwriting it).
    fn write_bytes(
        &self,
        uri: &RemoteUri,
        profile: &RemoteConnectionProfile,
        credentials: &dyn RemoteCredentialStore,
        data: &[u8],
    ) -> io::Result<()>;

    /// Creates a remote directory at `uri`.
    fn create_dir(
        &self,
        uri: &RemoteUri,
        profile: &RemoteConnectionProfile,
        credentials: &dyn RemoteCredentialStore,
    ) -> io::Result<()>;

    /// Removes a remote file or directory at `uri`.
    fn remove(
        &self,
        uri: &RemoteUri,
        is_dir: bool,
        profile: &RemoteConnectionProfile,
        credentials: &dyn RemoteCredentialStore,
    ) -> io::Result<()>;

    /// Moves or renames a remote entry from `from` to `to` on the same server.
    fn rename(
        &self,
        from: &RemoteUri,
        to: &RemoteUri,
        profile: &RemoteConnectionProfile,
        credentials: &dyn RemoteCredentialStore,
    ) -> io::Result<()>;
}

pub use ftp::{
    FtpClient, decode_ftp_bytes, parse_epsv_port, parse_list_listing, parse_mlsd_listing,
    parse_pasv_port_ignoring_ip, resolve_passive_data_addr,
};
pub use sftp::{
    HostKeyDecision, KnownHostEntry, KnownHostsStore, SftpClient, format_host_pattern,
    parse_sftp_ls_output, probe_host_fingerprints, validate_sftp_host, validate_sftp_path,
    validate_sftp_username, verify_expected_fingerprint,
};
pub use store::{
    CallbackCredentialStore, MemoryCredentialStore, RemoteCredentialStore, RemoteProfileStore,
    RemoteSecret, ensure_transport_security, is_loopback_host, list_remote_snapshot,
    remote_file_entry,
};
pub use webdav::{
    WebDavClient, WebDavOrigin, build_basic_auth_header, encode_webdav_path, parse_propfind_xml,
    parse_url_origin, resolve_redirect_url, should_forward_auth_header,
};
