//! One process at a time: what it's running and where, and stopping it.

use std::{ffi::c_void, mem::size_of, path::PathBuf, ptr::null_mut};

use anyhow::{Result, bail};
use windows_sys::{
    Wdk::System::Threading::NtQueryInformationProcess,
    Win32::{
        Foundation::{CloseHandle, FILETIME, HANDLE, UNICODE_STRING, WAIT_OBJECT_0},
        System::{
            Diagnostics::Debug::ReadProcessMemory,
            Threading::{
                GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
                PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, PROCESS_VM_READ, TerminateProcess,
                WaitForSingleObject,
            },
        },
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
        assert!(command_line(id).unwrap().contains("-n 30 127.0.0.1"));
        let folder = working_folder(id).unwrap().canonicalize().unwrap();
        assert_eq!(folder, std::env::temp_dir().canonicalize().unwrap());
        assert!(stop(id).unwrap());
        assert!(!child.wait().unwrap().success());
        assert!(!stop(id).unwrap());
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
