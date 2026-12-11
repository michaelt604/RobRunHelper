//! Detects whether Rob Run is running by looking at the list of process
//! names. It never opens, reads or otherwise touches the game process.

use rob_run_core::process::is_game_exe;

/// Process id of the running game, if any.
pub fn find_game_pid() -> Option<u32> {
    find_process(|name, _| is_game_exe(name))
}

/// Process id of the first running program whose file name and process id pass `pick`.
#[cfg(windows)]
pub fn find_process(mut pick: impl FnMut(&str, u32) -> bool) -> Option<u32> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = None;
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                if pick(
                    &String::from_utf16_lossy(&entry.szExeFile[..len]),
                    entry.th32ProcessID,
                ) {
                    found = Some(entry.th32ProcessID);
                    break;
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        found
    }
}

#[cfg(not(windows))]
pub fn find_process(mut pick: impl FnMut(&str, u32) -> bool) -> Option<u32> {
    // Lets the app be developed on other systems: set ROB_RUN_FAKE_GAME=1 to pretend the game runs.
    std::env::var_os("ROB_RUN_FAKE_GAME")
        .filter(|_| pick("ROB RUN.exe", 1))
        .map(|_| 1)
}
