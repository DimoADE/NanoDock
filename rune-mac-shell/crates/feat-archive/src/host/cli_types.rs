//! Pure-data CLI command and standalone launch request types for NanoArchive.

use std::path::PathBuf;

use nano_i18n::UiLocale;

/// Pure-data GUI/Standalone command targeting NanoArchive (decoupled from `shell-app::cli`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArchiveCliCommand {
    Open(PathBuf),
    Hub,
    ExtractSmart {
        archive: PathBuf,
        to: Option<PathBuf>,
    },
    ExtractHere(PathBuf),
    ExtractFolder(PathBuf),
    QuickZip(Vec<PathBuf>),
    Quick7z(Vec<PathBuf>),
    CompressUi(Vec<PathBuf>),
    Test(PathBuf),
}

/// Pure-data launch request for NanoArchive Standalone Tool Mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveCliRequest {
    pub command: ArchiveCliCommand,
    pub locale_override: Option<UiLocale>,
}

impl ArchiveCliRequest {
    /// Creates a new standalone launch request with an optional CLI locale override.
    #[must_use]
    pub fn new(command: ArchiveCliCommand, locale_override: Option<UiLocale>) -> Self {
        Self {
            command,
            locale_override,
        }
    }
}
