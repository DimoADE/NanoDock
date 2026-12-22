//! Dedicated single-threaded STA COM worker for Windows Shell operations.
//!
//! Strictly isolated from `shell-app`'s MTA pool: initializes `COINIT_APARTMENTTHREADED` once
//! on its private thread, communicates over a bounded channel, and shuts down cleanly on `Drop`.

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, SyncSender};
use std::thread::{self, JoinHandle};

use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

use crate::model::{OpenWithApp, ShellMenuItem, TerminalKind};

use super::actions::{
    delete_to_trash_sta, open_file_sta, open_in_terminal, open_with_app_sta, open_with_dialog_sta,
    query_open_with_apps_sta, show_properties_sta,
};
use super::context_menu::{
    CachedContextMenu, invoke_system_context_menu_sta, query_system_context_menu_sta,
    show_native_context_menu_sta,
};

const STA_CHANNEL_BOUND: usize = 64;

enum StaRequest {
    DeleteToTrash {
        paths: Vec<PathBuf>,
        reply: SyncSender<io::Result<()>>,
    },
    OpenFile {
        path: PathBuf,
        reply: SyncSender<io::Result<()>>,
    },
    OpenWithDialog {
        path: PathBuf,
        reply: SyncSender<io::Result<()>>,
    },
    QueryOpenWithApps {
        path: PathBuf,
        reply: SyncSender<io::Result<Vec<OpenWithApp>>>,
    },
    OpenWithApp {
        path: PathBuf,
        handler_id: String,
        reply: SyncSender<io::Result<()>>,
    },
    EjectDisk {
        path: PathBuf,
        reply: SyncSender<io::Result<()>>,
    },
    ShowProperties {
        path: PathBuf,
        reply: SyncSender<io::Result<()>>,
    },
    OpenInTerminal {
        dir: PathBuf,
        terminal: TerminalKind,
        reply: SyncSender<io::Result<()>>,
    },
    QueryContextMenu {
        path: PathBuf,
        reply: SyncSender<io::Result<Vec<ShellMenuItem>>>,
    },
    InvokeContextMenu {
        path: PathBuf,
        command_id: u32,
        reply: SyncSender<io::Result<()>>,
    },
    ShowNativeContextMenu {
        path: PathBuf,
        screen_x_px: i32,
        screen_y_px: i32,
        reply: SyncSender<io::Result<bool>>,
    },
    Shutdown,
}

struct StaComGuard(bool);

impl StaComGuard {
    fn init() -> Self {
        // SAFETY: Called once at the entry of the private STA worker thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self(hr.is_ok())
    }
}

impl Drop for StaComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Matches the successful `CoInitializeEx` call on the same thread.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

/// Handle to the private single-threaded STA Windows Shell worker.
pub struct StaShellWorker {
    tx: Option<SyncSender<StaRequest>>,
    handle: Option<JoinHandle<()>>,
}

impl StaShellWorker {
    /// Spawns the dedicated STA Shell worker thread.
    pub fn spawn() -> io::Result<Self> {
        let (tx, rx) = mpsc::sync_channel::<StaRequest>(STA_CHANNEL_BOUND);
        let handle = thread::Builder::new()
            .name("nanofiles-sta-shell".into())
            .spawn(move || {
                let _com = StaComGuard::init();
                let mut menu_cache: Option<CachedContextMenu> = None;
                while let Ok(req) = rx.recv() {
                    match req {
                        StaRequest::DeleteToTrash { paths, reply } => {
                            let _ = reply.send(delete_to_trash_sta(&paths));
                        }
                        StaRequest::OpenFile { path, reply } => {
                            let _ = reply.send(open_file_sta(&path));
                        }
                        StaRequest::OpenWithDialog { path, reply } => {
                            let _ = reply.send(open_with_dialog_sta(&path));
                        }
                        StaRequest::QueryOpenWithApps { path, reply } => {
                            let _ = reply.send(query_open_with_apps_sta(&path));
                        }
                        StaRequest::OpenWithApp {
                            path,
                            handler_id,
                            reply,
                        } => {
                            let _ = reply.send(open_with_app_sta(&path, &handler_id));
                        }
                        StaRequest::EjectDisk { path, reply } => {
                            let _ = reply.send(super::actions::eject_disk_sta(&path));
                        }
                        StaRequest::ShowProperties { path, reply } => {
                            let _ = reply.send(show_properties_sta(&path));
                        }
                        StaRequest::OpenInTerminal {
                            dir,
                            terminal,
                            reply,
                        } => {
                            let _ = reply.send(open_in_terminal(&dir, terminal));
                        }
                        StaRequest::QueryContextMenu { path, reply } => {
                            let _ = reply.send(query_system_context_menu_sta(&path, &mut menu_cache));
                        }
                        StaRequest::InvokeContextMenu {
                            path,
                            command_id,
                            reply,
                        } => {
                            let _ = reply.send(invoke_system_context_menu_sta(
                                &path,
                                command_id,
                                &mut menu_cache,
                            ));
                        }
                        StaRequest::ShowNativeContextMenu {
                            path,
                            screen_x_px,
                            screen_y_px,
                            reply,
                        } => {
                            let _ = reply.send(show_native_context_menu_sta(
                                &path,
                                screen_x_px,
                                screen_y_px,
                                &mut menu_cache,
                            ));
                        }
                        StaRequest::Shutdown => break,
                    }
                }
            })?;

        Ok(Self {
            tx: Some(tx),
            handle: Some(handle),
        })
    }

    /// Moves files or directories into the Windows Recycle Bin via `IFileOperation`.
    pub fn delete_to_trash(&self, paths: Vec<PathBuf>) -> io::Result<()> {
        let (reply, rx) = mpsc::sync_channel(1);
        self.send(StaRequest::DeleteToTrash { paths, reply })?;
        recv_reply(rx)
    }

    /// Opens a file or folder with its default Windows Shell association.
    pub fn open_file(&self, path: PathBuf) -> io::Result<()> {
        let (reply, rx) = mpsc::sync_channel(1);
        self.send(StaRequest::OpenFile { path, reply })?;
        recv_reply(rx)
    }

    /// Displays the Windows "Open With" dialog for `path`.
    pub fn open_with_dialog(&self, path: PathBuf) -> io::Result<()> {
        let (reply, rx) = mpsc::sync_channel(1);
        self.send(StaRequest::OpenWithDialog { path, reply })?;
        recv_reply(rx)
    }

    /// Queries Windows Shell associated applications ("Open With" list) for `path`.
    pub fn query_open_with_apps(&self, path: PathBuf) -> io::Result<Vec<OpenWithApp>> {
        let (reply, rx) = mpsc::sync_channel(1);
        self.send(StaRequest::QueryOpenWithApps { path, reply })?;
        recv_reply(rx)
    }

    /// Opens `path` using a specific Windows Shell handler returned by [`Self::query_open_with_apps`].
    pub fn open_with_app(&self, path: PathBuf, handler_id: String) -> io::Result<()> {
        let (reply, rx) = mpsc::sync_channel(1);
        self.send(StaRequest::OpenWithApp {
            path,
            handler_id,
            reply,
        })?;
        recv_reply(rx)
    }

    /// Asks the Windows shell to safely eject a removable or optical drive.
    pub fn eject_disk(&self, path: PathBuf) -> io::Result<()> {
        let (reply, rx) = mpsc::sync_channel(1);
        self.send(StaRequest::EjectDisk { path, reply })?;
        recv_reply(rx)
    }

    /// Displays the native Windows Properties dialog for `path`.
    pub fn show_properties(&self, path: PathBuf) -> io::Result<()> {
        let (reply, rx) = mpsc::sync_channel(1);
        self.send(StaRequest::ShowProperties { path, reply })?;
        recv_reply(rx)
    }

    /// Opens `dir` in the requested terminal (`WindowsTerminal`, `PowerShell`, or `Cmd`).
    pub fn open_in_terminal(&self, dir: PathBuf, terminal: TerminalKind) -> io::Result<()> {
        let (reply, rx) = mpsc::sync_channel(1);
        self.send(StaRequest::OpenInTerminal {
            dir,
            terminal,
            reply,
        })?;
        recv_reply(rx)
    }

    /// On-demand query of Windows Shell context menu extensions for `path`.
    pub fn query_system_context_menu(&self, path: PathBuf) -> io::Result<Vec<ShellMenuItem>> {
        let (reply, rx) = mpsc::sync_channel(1);
        self.send(StaRequest::QueryContextMenu { path, reply })?;
        recv_reply(rx)
    }

    /// Invokes a previously queried system context menu command ID for `path`.
    pub fn invoke_system_context_menu(&self, path: PathBuf, command_id: u32) -> io::Result<()> {
        let (reply, rx) = mpsc::sync_channel(1);
        self.send(StaRequest::InvokeContextMenu {
            path,
            command_id,
            reply,
        })?;
        recv_reply(rx)
    }

    /// Displays the native Windows Shell context menu (`TrackPopupMenuEx`) at physical screen
    /// coordinates `(screen_x_px, screen_y_px)` and invokes any command selected by the user.
    pub fn show_native_context_menu(
        &self,
        path: PathBuf,
        screen_x_px: i32,
        screen_y_px: i32,
    ) -> io::Result<bool> {
        let (reply, rx) = mpsc::sync_channel(1);
        self.send(StaRequest::ShowNativeContextMenu {
            path,
            screen_x_px,
            screen_y_px,
            reply,
        })?;
        recv_reply(rx)
    }

    fn send(&self, req: StaRequest) -> io::Result<()> {
        let Some(tx) = self.tx.as_ref() else {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "STA Shell worker is shut down",
            ));
        };
        tx.send(req)
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "STA Shell worker disconnected"))
    }
}

impl Drop for StaShellWorker {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(StaRequest::Shutdown);
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn recv_reply<T>(rx: mpsc::Receiver<io::Result<T>>) -> io::Result<T> {
    rx.recv()
        .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "STA Shell worker dropped reply"))?
}
