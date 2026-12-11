//! Kill a child and everything it started.
//!
//! `ffmpeg` on PATH is often a launcher (a Chocolatey or Scoop shim, a wrapper script) that starts
//! the real encoder as its own child. Killing only the direct child would leave the encoder
//! running and holding its output file. So each run gets its own process tree:
//! a Job Object that kills every process in it when closed (Windows), or a process group (Unix).

use tokio::process::{Child, Command};

/// Call on the command before spawning it.
pub fn prepare(cmd: &mut Command) {
    #[cfg(unix)]
    cmd.process_group(0);
    #[cfg(not(unix))]
    let _ = cmd;
}

/// Owns the child's process tree. Dropping it while armed kills the tree.
pub struct Tree {
    armed: bool,
    #[cfg(windows)]
    job: Option<windows_sys::Win32::Foundation::HANDLE>,
    #[cfg(unix)]
    pgid: Option<i32>,
}

// The job handle is only used to terminate and close; it is safe to move between threads.
unsafe impl Send for Tree {}
unsafe impl Sync for Tree {}

impl Tree {
    pub fn attach(child: &Child) -> Self {
        Self {
            armed: true,
            #[cfg(windows)]
            job: windows::job_for(child),
            #[cfg(unix)]
            pgid: child.id().and_then(|p| i32::try_from(p).ok()),
        }
    }

    /// Kill every process in the tree now.
    pub fn kill(&self) {
        #[cfg(windows)]
        if let Some(job) = self.job {
            windows::terminate(job);
        }
        #[cfg(unix)]
        if let Some(pgid) = self.pgid {
            // Negative pid = the whole process group.
            unsafe {
                libc::kill(-pgid, libc::SIGKILL);
            }
        }
    }

    /// The child finished normally: do not kill anything on drop.
    pub fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        if self.armed {
            self.kill();
        }
        #[cfg(windows)]
        if let Some(job) = self.job.take() {
            windows::close(job);
        }
    }
}

#[cfg(windows)]
mod windows {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject,
    };

    /// A job that kills its processes when its last handle closes, with the child in it.
    pub fn job_for(child: &tokio::process::Child) -> Option<HANDLE> {
        let process = child.raw_handle()?;
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if ok == 0 || AssignProcessToJobObject(job, process as HANDLE) == 0 {
                CloseHandle(job);
                return None;
            }
            Some(job)
        }
    }

    pub fn terminate(job: HANDLE) {
        unsafe {
            TerminateJobObject(job, 1);
        }
    }

    pub fn close(job: HANDLE) {
        unsafe {
            CloseHandle(job);
        }
    }
}
