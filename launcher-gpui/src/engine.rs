use std::path::Path;

#[cfg(not(windows))]
pub fn is_running(_: &Path) -> Result<bool, String> {
    Ok(false)
}

#[cfg(not(windows))]
pub fn launch(_: &Path, _: &Path) -> Result<(), String> {
    Err("采集引擎在 Windows 上运行".to_owned())
}

#[cfg(windows)]
pub fn is_running(path: &Path) -> Result<bool, String> {
    use std::{io::Error, mem, path::PathBuf, ptr};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_NO_MORE_FILES, HANDLE, INVALID_HANDLE_VALUE},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            Threading::{
                OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
        },
    };

    struct ProcessHandle(HANDLE);
    impl Drop for ProcessHandle {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }

    fn last_error() -> Error {
        Error::last_os_error()
    }

    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(last_error().to_string());
    }
    let snapshot = ProcessHandle(snapshot);
    let mut entry = PROCESSENTRY32W {
        dwSize: mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let target_name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    let expected = path.to_string_lossy().to_lowercase();
    let mut more = unsafe { Process32FirstW(snapshot.0, &mut entry) };
    while more != 0 {
        let length = entry
            .szExeFile
            .iter()
            .position(|&ch| ch == 0)
            .unwrap_or(entry.szExeFile.len());
        if String::from_utf16_lossy(&entry.szExeFile[..length]).to_lowercase() == target_name {
            let handle =
                unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID) };
            if handle == ptr::null_mut() {
                return Err(format!(
                    "无法查询同名引擎进程 {}：{}",
                    entry.th32ProcessID,
                    last_error()
                ));
            }
            let handle = ProcessHandle(handle);
            let mut buffer = vec![0; 32768];
            let mut size = buffer.len() as u32;
            if unsafe { QueryFullProcessImageNameW(handle.0, 0, buffer.as_mut_ptr(), &mut size) }
                == 0
            {
                return Err(last_error().to_string());
            }
            let candidate = PathBuf::from(String::from_utf16_lossy(&buffer[..size as usize]));
            let candidate = candidate.canonicalize().map_err(|err| err.to_string())?;
            if candidate.to_string_lossy().to_lowercase() == expected {
                return Ok(true);
            }
        }
        more = unsafe { Process32NextW(snapshot.0, &mut entry) };
    }
    let err = last_error();
    if err.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) {
        Ok(false)
    } else {
        Err(err.to_string())
    }
}

#[cfg(windows)]
pub fn launch(path: &Path, directory: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::CREATE_NEW_CONSOLE;

    // The Windows process keeps running after its handles are released.
    std::process::Command::new(path)
        .current_dir(directory)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map(drop)
        .map_err(|err| err.to_string())
}
