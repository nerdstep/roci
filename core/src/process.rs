//! One process at a time: what it's running and where, and stopping it.

use std::{
    ffi::c_void,
    mem::size_of,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr::null_mut,
};

use anyhow::{Result, bail};
use windows_sys::{
    Wdk::System::Threading::NtQueryInformationProcess,
    Win32::{
        Foundation::{CloseHandle, FILETIME, HANDLE, UNICODE_STRING, WAIT_OBJECT_0},
        Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW},
        System::{
            Diagnostics::Debug::ReadProcessMemory,
            Threading::{
                GetCurrentProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
                PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, PROCESS_VM_READ,
                QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
            },
            WindowsProgramming::QueryProcessCycleTime,
        },
        UI::Shell::SHLoadIndirectString,
    },
};

use crate::samplers::processes::Id;

/// How long a stopped process gets to disappear.
const STOP_WAIT_MS: u32 = 2000;

struct Process(HANDLE);

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: the handle is open.
        unsafe { CloseHandle(self.0) };
    }
}

impl Process {
    /// Opens exactly this process. `None` if it has exited, even if its ID was reused.
    fn open(id: Id, access: u32) -> Result<Option<Self>> {
        // SAFETY: plain values in, a handle or null out.
        let handle = unsafe { OpenProcess(access | PROCESS_QUERY_LIMITED_INFORMATION, 0, id.pid) };
        if handle.is_null() {
            let error = std::io::Error::last_os_error();
            // ERROR_INVALID_PARAMETER: there's no such process.
            if error.raw_os_error() == Some(87) {
                return Ok(None);
            }
            bail!("opening process {} failed: {error}", id.pid);
        }
        let process = Self(handle);
        Ok((process.created()? == id.created).then_some(process))
    }

    fn created(&self) -> Result<i64> {
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
        // SAFETY: an open handle and four valid out-pointers.
        let ok =
            unsafe { GetProcessTimes(self.0, &mut created, &mut exited, &mut kernel, &mut user) };
        if ok == 0 {
            bail!("reading a process's start time failed: {}", std::io::Error::last_os_error());
        }
        Ok((i64::from(created.dwHighDateTime) << 32) | i64::from(created.dwLowDateTime))
    }

    /// Reads a value from the process's memory.
    ///
    /// # Safety
    /// Any bytes must make a valid `T`.
    unsafe fn read<T: Copy + Default>(&self, address: usize) -> Option<T> {
        let mut value = T::default();
        // SAFETY: `value` is writable for its size, and the caller vouches for its bytes.
        unsafe { self.read_into(address, (&raw mut value).cast(), size_of::<T>()) }.then_some(value)
    }

    /// # Safety
    /// `to` must be writable for `len` bytes.
    unsafe fn read_into(&self, address: usize, to: *mut c_void, len: usize) -> bool {
        // SAFETY: as the caller promises. A bad address in the other process is an error.
        unsafe { ReadProcessMemory(self.0, address as _, to, len, null_mut()) != 0 }
    }
}

/// The command line. It can hold secrets: use it at once (`services::label`), and never
/// store, log or show it.
pub fn command_line(id: Id) -> Option<String> {
    const PROCESS_COMMAND_LINE_INFORMATION: i32 = 60;
    let process = Process::open(id, 0).ok()??;
    // A UNICODE_STRING, then its text. u64s, so it's aligned.
    let mut buffer = vec![0u64; 8 * 1024 + 2];
    // SAFETY: the buffer is writable for the size given.
    let status = unsafe {
        NtQueryInformationProcess(
            process.0,
            PROCESS_COMMAND_LINE_INFORMATION,
            buffer.as_mut_ptr().cast(),
            (buffer.len() * 8) as u32,
            null_mut(),
        )
    };
    if status < 0 {
        return None;
    }
    // SAFETY: Windows wrote a UNICODE_STRING that points into the same buffer.
    let text = unsafe {
        let string = &*buffer.as_ptr().cast::<UNICODE_STRING>();
        if string.Buffer.is_null() {
            return None;
        }
        std::slice::from_raw_parts(string.Buffer, usize::from(string.Length) / 2)
    };
    Some(String::from_utf16_lossy(text))
}

/// Bytes it has sent and received so far, not counting traffic within the PC. Windows keeps
/// them to estimate energy use, and doesn't document them. `None` without permission, such
/// as for a system service.
pub fn network_bytes(id: Id) -> Option<u64> {
    const PROCESS_ENERGY_VALUES: i32 = 76;
    // In PROCESS_ENERGY_VALUES, after the CPU cycles and the energy of disk and network:
    // any network, then mobile broadband, which the first includes.
    const NETWORK_BYTES: usize = 11;
    let process = Process::open(id, 0).ok()??;
    let mut values = [0u64; 34];
    // SAFETY: `values` is writable for its size.
    let status = unsafe {
        NtQueryInformationProcess(
            process.0,
            PROCESS_ENERGY_VALUES,
            values.as_mut_ptr().cast(),
            size_of_val(&values) as u32,
            null_mut(),
        )
    };
    (status >= 0).then_some(values[NETWORK_BYTES])
}

/// CPU cycles that this process has used. CPU time is only counted in steps, which is too
/// coarse for something that runs for a few milliseconds.
pub fn own_cycles() -> u64 {
    let mut cycles = 0;
    // SAFETY: this process's own pseudo-handle, and a valid out-pointer.
    unsafe { QueryProcessCycleTime(GetCurrentProcess(), &mut cycles) };
    cycles
}

/// What the program calls itself, such as `iCloud Photos`. Task Manager shows the same.
pub fn description(id: Id) -> Option<String> {
    let process = Process::open(id, 0).ok()??;
    let mut path = vec![0u16; 1024];
    let mut len = path.len() as u32;
    // SAFETY: `path` is writable for `len` characters.
    if unsafe { QueryFullProcessImageNameW(process.0, 0, path.as_mut_ptr(), &mut len) } == 0 {
        return None;
    }
    details(Path::new(&String::from_utf16_lossy(&path[..len as usize]))).description
}

/// What a program's file says about it.
#[derive(Debug, Default)]
pub struct Details {
    pub description: Option<String>,
    pub maker: Option<String>,
}

pub fn details(program: &Path) -> Details {
    read_details(program).unwrap_or_default()
}

fn read_details(program: &Path) -> Option<Details> {
    let path: Vec<u16> = program.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: the path ends with a 0.
    let size = unsafe { GetFileVersionInfoSizeW(path.as_ptr(), null_mut()) };
    // u32s, so the language codes are aligned.
    let mut info = vec![0u32; size as usize / 4 + 1];
    // SAFETY: as above, and `info` is writable for `size` bytes.
    if size == 0
        || unsafe { GetFileVersionInfoW(path.as_ptr(), 0, size, info.as_mut_ptr().cast()) } == 0
    {
        return None;
    }
    let query = |key: &str| {
        let key: Vec<u16> = key.encode_utf16().chain([0]).collect();
        let (mut value, mut len) = (null_mut(), 0);
        // SAFETY: `info` was filled in above, and `key` ends with a 0.
        let found = unsafe {
            VerQueryValueW(info.as_ptr().cast(), key.as_ptr(), &mut value, &mut len) != 0
        };
        (found && len > 0).then_some((value.cast_const(), len as usize))
    };
    // The first language it's in, then the text in that language.
    let (languages, bytes) = query(r"\VarFileInfo\Translation")?;
    if bytes < 4 {
        return None;
    }
    // SAFETY: at least two u16s, in `info`.
    let [language, codepage] = unsafe { languages.cast::<[u16; 2]>().read_unaligned() };
    let text = |name: &str| {
        let (text, len) = query(&format!(r"\StringFileInfo\{language:04x}{codepage:04x}\{name}"))?;
        // SAFETY: `len` characters, in `info`.
        let text = unsafe { std::slice::from_raw_parts(text.cast::<u16>(), len) };
        let text = String::from_utf16_lossy(text);
        let text = text.trim_matches(|c: char| c == '\0' || c.is_whitespace());
        (!text.is_empty()).then(|| text.to_string())
    };
    Some(Details { description: text("FileDescription"), maker: text("CompanyName") })
}

/// A Store app's text, such as its name, in the person's language.
pub fn resource_text(package: &str, name: &str, resource: &str) -> Option<String> {
    let resource = match resource.trim_start_matches('/') {
        full if resource.starts_with("//") => full.to_string(),
        key if key.contains('/') => format!("{name}/{key}"),
        key => format!("{name}/Resources/{key}"),
    };
    let source = format!("@{{{package}?ms-resource://{resource}}}");
    let source: Vec<u16> = source.encode_utf16().chain([0]).collect();
    let mut text = [0u16; 256];
    // SAFETY: the source ends with a 0, and `text` is writable for its length.
    let result = unsafe {
        SHLoadIndirectString(source.as_ptr(), text.as_mut_ptr(), text.len() as u32, null_mut())
    };
    let len = text.iter().position(|&c| c == 0)?;
    (result >= 0 && len > 0).then(|| String::from_utf16_lossy(&text[..len]))
}

/// The folder it's working in. `None` without permission, such as for an admin's process.
pub fn working_folder(id: Id) -> Option<PathBuf> {
    // Offsets on 64-bit Windows: the parameters in the PEB, the folder in the parameters.
    const PARAMETERS: usize = 0x20;
    const CURRENT_DIRECTORY: usize = 0x38;
    let process = Process::open(id, PROCESS_VM_READ).ok()??;
    // PROCESS_BASIC_INFORMATION: the second field is the PEB's address.
    let mut basic = [0usize; 6];
    // SAFETY: `basic` is writable for its size. 0 is ProcessBasicInformation.
    let status = unsafe {
        let size = size_of_val(&basic) as u32;
        NtQueryInformationProcess(process.0, 0, basic.as_mut_ptr().cast(), size, null_mut())
    };
    if status < 0 || basic[1] == 0 {
        return None;
    }
    // SAFETY: any bytes are valid integers.
    let (length, address) = unsafe {
        let parameters: usize = process.read(basic[1] + PARAMETERS)?;
        let folder = parameters + CURRENT_DIRECTORY; // a UNICODE_STRING
        (process.read::<u16>(folder)?, process.read::<usize>(folder + 8)?)
    };
    let mut text = vec![0u16; usize::from(length) / 2];
    // SAFETY: `text` is writable for that many bytes.
    if text.is_empty()
        || !unsafe { process.read_into(address, text.as_mut_ptr().cast(), text.len() * 2) }
    {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(&text)))
}

/// Ends a process at once, without giving it a chance to clean up, and waits for it to go.
/// False if it had already exited.
pub fn stop(id: Id) -> Result<bool> {
    if id.pid == std::process::id() {
        bail!("ROCI won't stop itself");
    }
    let Some(process) = Process::open(id, PROCESS_TERMINATE | PROCESS_SYNCHRONIZE)? else {
        return Ok(false);
    };
    // An exited process can still be opened while something holds a handle to it.
    // SAFETY: an open handle with the right to wait.
    if unsafe { WaitForSingleObject(process.0, 0) } == WAIT_OBJECT_0 {
        return Ok(false);
    }
    // SAFETY: an open handle with the right to do this, to exactly the process asked for.
    if unsafe { TerminateProcess(process.0, 1) } == 0 {
        let error = std::io::Error::last_os_error();
        // Windows refuses when it's already exiting, as Node's children do with their parent.
        // SAFETY: as above.
        if unsafe { WaitForSingleObject(process.0, STOP_WAIT_MS) } == WAIT_OBJECT_0 {
            return Ok(true);
        }
        bail!("stopping process {} failed: {error}", id.pid);
    }
    // SAFETY: as above.
    if unsafe { WaitForSingleObject(process.0, STOP_WAIT_MS) } != WAIT_OBJECT_0 {
        bail!("process {} is still stopping", id.pid);
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;
    use crate::samplers::processes;

    /// A real process that does nothing for a while.
    fn sleeper() -> (std::process::Child, Id) {
        let mut command = Command::new("ping");
        let child = command.args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null());
        let child = child.current_dir(std::env::temp_dir()).spawn().unwrap();
        let running = processes::sample().unwrap();
        let id = running.iter().map(|s| s.id).find(|id| id.pid == child.id()).unwrap();
        (child, id)
    }

    #[test]
    fn reads_and_stops_a_process() {
        let (mut child, id) = sleeper();
        assert!(description(id).is_some_and(|d| !d.contains('\0')));
        assert!(command_line(id).unwrap().contains("-n 30 127.0.0.1"));
        let folder = working_folder(id).unwrap().canonicalize().unwrap();
        assert_eq!(folder, std::env::temp_dir().canonicalize().unwrap());
        assert!(stop(id).unwrap());
        assert!(!child.wait().unwrap().success());
        assert!(!stop(id).unwrap());
    }

    #[test]
    fn traffic_within_the_pc_is_not_network_use() {
        use std::io::{Read, Write};
        let me = std::process::id();
        let running = processes::sample().unwrap();
        let me = running.iter().map(|s| s.id).find(|id| id.pid == me).unwrap();
        let before = network_bytes(me).unwrap();
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = std::net::TcpStream::connect(server.local_addr().unwrap()).unwrap();
        let reader = std::thread::spawn(move || {
            let mut received = Vec::new();
            server.accept().unwrap().0.read_to_end(&mut received).unwrap()
        });
        client.write_all(&vec![1; 5_000_000]).unwrap();
        drop(client);
        assert_eq!(reader.join().unwrap(), 5_000_000);
        assert!(network_bytes(me).unwrap() - before < 1_000_000);
    }

    #[test]
    fn leaves_a_reused_id_alone() {
        let (mut child, id) = sleeper();
        let earlier = Id { created: id.created - 1, ..id };
        assert!(!stop(earlier).unwrap());
        assert!(child.try_wait().unwrap().is_none(), "it should still be running");
        child.kill().unwrap();
        child.wait().unwrap();
    }
}
