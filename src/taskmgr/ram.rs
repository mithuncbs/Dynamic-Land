//! Frees memory the way Windows trims it itself: every program's working set
//! is emptied, so what it isn't using goes back to Windows and is read in
//! again when needed. Documented calls only; no program is ended and nothing
//! of the system is touched. The program in front and Dynamic Land are left
//! alone, so that nothing the person is using stutters.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::ProcessStatus::{EmptyWorkingSet, EnumProcesses};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

/// What a cleaning did.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Report {
    /// Programs whose memory was trimmed.
    pub trimmed: usize,
    /// Bytes more that Windows can hand out than before (0 when none).
    pub freed: u64,
}

/// A cleaning that runs on its own thread; its report appears when done.
pub type Job = Arc<Mutex<Option<Report>>>;

/// How long to wait before measuring what was freed: Windows moves the
/// trimmed pages over, which takes a moment.
const SETTLE: Duration = Duration::from_millis(300);

/// Which of `ids` to trim: not the idle process, the System process, or any
/// of `keep`.
pub fn to_trim(ids: &[u32], keep: &[u32]) -> Vec<u32> {
    ids.iter().copied().filter(|id| *id > 4 && !keep.contains(id)).collect()
}

/// (used, total) physical memory, in bytes: used is what Windows can't hand out.
pub fn usage() -> Option<(u64, u64)> {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut m).ok()? };
    Some((m.ullTotalPhys.saturating_sub(m.ullAvailPhys), m.ullTotalPhys))
}

/// The memory Windows can hand out now (free and standby), in bytes.
pub fn available() -> Option<u64> {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut m).ok()? };
    Some(m.ullAvailPhys)
}

fn foreground_pid() -> u32 {
    let mut pid = 0u32;
    unsafe {
        let w = GetForegroundWindow();
        if !w.is_invalid() {
            GetWindowThreadProcessId(w, Some(&mut pid));
        }
    }
    pid
}

/// Trims every program but those to keep; the number it could trim.
fn trim_all(keep: &[u32]) -> usize {
    let (mut ids, mut used) = ([0u32; 4096], 0u32);
    let mut n = 0;
    unsafe {
        if EnumProcesses(ids.as_mut_ptr(), size_of_val(&ids) as u32, &mut used).is_err() {
            return 0;
        }
        let found = (used as usize / size_of::<u32>()).min(ids.len());
        for id in to_trim(&ids[..found], keep) {
            if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA, false, id) {
                n += usize::from(EmptyWorkingSet(h).is_ok());
                let _ = CloseHandle(h);
            }
        }
    }
    n
}

/// Cleans now, on this thread.
pub fn clean() -> Report {
    let before = available();
    let keep = [foreground_pid(), unsafe { GetCurrentProcessId() }];
    let trimmed = trim_all(&keep);
    std::thread::sleep(SETTLE);
    let freed = match (before, available()) {
        (Some(b), Some(a)) => a.saturating_sub(b),
        _ => 0,
    };
    Report { trimmed, freed }
}

/// Cleans on a thread of its own, so the island stays smooth.
pub fn start() -> Job {
    let job: Job = Arc::default();
    let done = job.clone();
    let spawned = std::thread::Builder::new().name("ram-clean".into()).spawn(move || {
        let r = clean();
        if let Ok(mut slot) = done.lock() {
            *slot = Some(r);
        }
    });
    if let Err(e) = spawned {
        crate::log::debug(&format!("ram clean thread failed to start: {e}"));
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_and_the_programs_to_keep_are_left_alone() {
        assert_eq!(to_trim(&[0, 4, 8, 100, 200, 300], &[200]), [8, 100, 300]);
        assert!(to_trim(&[], &[1]).is_empty());
    }

    #[test]
    fn memory_can_be_read() {
        assert!(available().is_some_and(|b| b > 0));
    }
}
