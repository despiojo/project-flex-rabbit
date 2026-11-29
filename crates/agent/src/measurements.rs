//! Finite live resource identifiers; never paths or headless estimates.

use serde_json::Value;

use crate::ToolError;

pub const PACING_URI: &str = "measurements://live/pacing";
pub const MEMORY_URI: &str = "measurements://live/memory";
pub const MAX_RESOURCE_BYTES: usize = 64 * 1024;

/// Read counters for the calling graphical process, not the MCP proxy.
#[cfg(windows)]
pub fn current_process_memory() -> Result<Value, ToolError> {
    use windows_sys::Win32::System::{
        ProcessStatus::{
            K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
        },
        Threading::GetCurrentProcess,
    };

    let mut counters = PROCESS_MEMORY_COUNTERS_EX {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    // SAFETY: the pseudo-handle is valid in this process; the EX buffer's cb and
    // size match its allocation, with the documented base structure prefix.
    let ok = unsafe {
        K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX).cast::<PROCESS_MEMORY_COUNTERS>(),
            counters.cb,
        )
    };
    if ok == 0 {
        return Err(ToolError::new(
            "memory_unavailable",
            format!(
                "K32GetProcessMemoryInfo failed: {}",
                std::io::Error::last_os_error()
            ),
        ));
    }
    Ok(serde_json::json!({
        "schema_version": 1,
        "source": "live",
        "status": "available",
        "scope": "graphical_process",
        "process_id": std::process::id(),
        "units": "bytes",
        "api": "K32GetProcessMemoryInfo/PROCESS_MEMORY_COUNTERS_EX",
        "working_set_bytes": counters.WorkingSetSize,
        "peak_working_set_bytes": counters.PeakWorkingSetSize,
        "private_commit_bytes": counters.PrivateUsage,
        "definition": "Working set is resident process memory; private commit is committed private memory, not resident bytes. Peak working set is since process startup.",
        "limitations": "On-demand OS snapshot, not a time series or GPU memory measurement; includes the whole graphical process, not just physics."
    }))
}

#[cfg(not(windows))]
pub fn current_process_memory() -> Result<Value, ToolError> {
    Err(ToolError::new(
        "memory_unavailable",
        "Windows process counters are unavailable on this platform",
    ))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn memory_counters_are_measured_for_the_calling_process() {
        let value = current_process_memory().unwrap();
        assert_eq!(value["process_id"], std::process::id());
        assert_eq!(value["units"], "bytes");
        assert!(value["working_set_bytes"].as_u64().unwrap() > 0);
        assert!(
            value["peak_working_set_bytes"].as_u64().unwrap()
                >= value["working_set_bytes"].as_u64().unwrap()
        );
        assert!(value["private_commit_bytes"].as_u64().unwrap() > 0);
        assert!(value.to_string().len() < MAX_RESOURCE_BYTES);
    }
}
