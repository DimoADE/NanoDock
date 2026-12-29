//! Zero-external-CLI Git and SVN status reader (`FS-P2-03`).

pub mod git;
pub mod gitignore;
pub mod svn;

pub use git::{
    GitIndexEntry, VcsDirectoryStatus, VcsThrottle, decode_git_varint, find_git_repo,
    is_unsafe_vcs_path, parse_git_head, parse_git_index, query_directory_vcs_status,
    query_git_directory_status,
};
pub use gitignore::{GitIgnoreMatcher, GitIgnoreRule};
pub use svn::{find_svn_root, is_winsqlite_available, query_svn_directory_status};
