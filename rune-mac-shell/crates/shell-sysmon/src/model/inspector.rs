//! Deep single-process inspector types with explicit privilege/timeout degradation states.

use serde::{Deserialize, Serialize};

use super::process::ProcessAccessLevel;

/// Result wrapper for each inspector tab so privilege denial or timeout degrades per-tab cleanly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum InspectorField<T> {
    Ok(T),
    AccessDenied,
    Timeout,
    Unsupported(String),
}

impl<T> Default for InspectorField<T> {
    fn default() -> Self {
        Self::Unsupported(String::new())
    }
}

impl<T> InspectorField<T> {
    #[inline]
    pub fn as_ok(&self) -> Option<&T> {
        match self {
            Self::Ok(v) => Some(v),
            _ => None,
        }
    }
}

/// Snapshot of a single thread belonging to an inspected process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadInfo {
    pub tid: u32,
    pub base_priority: i32,
    pub delta_priority: i32,
    pub state: String,
    pub wait_reason: String,
}

/// Loaded DLL / executable module inside an inspected process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleInfo {
    pub name: String,
    pub path: String,
    pub base_address: u64,
    pub size_bytes: u64,
}

/// Open kernel handle entry belonging to an inspected process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandleInfo {
    pub handle_value: u64,
    pub object_type_index: u16,
    pub type_name: String,
    pub object_name: String,
    pub granted_access: u32,
}

/// Virtual memory region summary from `VirtualQueryEx`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryRegionInfo {
    pub base_address: u64,
    pub region_size: u64,
    pub state: String,
    pub protect: String,
    pub region_type: String,
}

/// Active Windows service hosted inside the inspected process PID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceInfo {
    pub name: String,
    pub display_name: String,
    pub state: String,
    pub pid: u32,
}

/// Single node in a Windows Wait Chain Traversal (WCT) diagnostic chain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitChainNode {
    pub object_type: String,
    pub object_status: String,
    pub pid: u32,
    pub tid: u32,
    pub wait_time_ms: u32,
    pub context_switches: u32,
    pub object_name: String,
}

/// Aggregated on-demand deep inspection snapshot for a single process.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessInspectorData {
    pub pid: u32,
    pub creation_time_100ns: u64,
    pub name: String,
    pub exe_path: Option<String>,
    pub command_line: Option<String>,
    pub access_level: ProcessAccessLevel,
    pub elapsed_ms: u64,
    pub threads: InspectorField<Vec<ThreadInfo>>,
    pub modules: InspectorField<Vec<ModuleInfo>>,
    pub handles: InspectorField<Vec<HandleInfo>>,
    pub memory_regions: InspectorField<Vec<MemoryRegionInfo>>,
    pub services: InspectorField<Vec<ServiceInfo>>,
    pub wait_chain: InspectorField<Vec<WaitChainNode>>,
    pub is_deadlocked: bool,
}
