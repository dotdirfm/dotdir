use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
/// A lightweight exit check, including background jobs and shells without hooks.
pub fn process_parents() -> std::collections::HashSet<u32> {
    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, ProcessRefreshKind::new());
    sys.processes()
        .values()
        .filter_map(|p| p.parent().map(|id| id.as_u32()))
        .collect()
}
