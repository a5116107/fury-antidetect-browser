// SPDX-License-Identifier: AGPL-3.0-or-later
//! Ownership of trusted interpreter descendants, not an OS security sandbox.
use std::io;
pub fn configure(command:&mut tokio::process::Command) {
    #[cfg(unix)] { command.process_group(0); }
    #[cfg(windows)] { command.creation_flags(0x08000000); }
}
pub fn worker_init()->io::Result<()> {
    #[cfg(target_os="linux")]
    if unsafe{libc::prctl(libc::PR_SET_CHILD_SUBREAPER,1,0,0,0)}!=0 {return Err(io::Error::last_os_error());}
    Ok(())
}
#[cfg(windows)]
mod native {
    use super::*;
    use windows_sys::Win32::{Foundation::{HANDLE,CloseHandle},System::{Threading::{OpenProcess,PROCESS_SET_QUOTA,PROCESS_TERMINATE},JobObjects::*}};
    pub struct Tree { job:HANDLE }
    // A non-inheritable job handle is owned only by this value.
    unsafe impl Send for Tree {}
    impl Tree {
        pub fn attach(pid:u32,_worker:bool)->io::Result<Self> { unsafe {
            let job=CreateJobObjectW(std::ptr::null(),std::ptr::null());
            if job.is_null(){return Err(io::Error::last_os_error());}
            let tree=Self{job};let mut limits:JOBOBJECT_EXTENDED_LIMIT_INFORMATION=std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags=JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(job,JobObjectExtendedLimitInformation,&limits as *const _ as *const _,std::mem::size_of_val(&limits) as u32)==0 {return Err(io::Error::last_os_error());}
            let process=OpenProcess(PROCESS_SET_QUOTA|PROCESS_TERMINATE,0,pid);
            if process.is_null(){return Err(io::Error::last_os_error());}
            let ok=AssignProcessToJobObject(job,process);let error=io::Error::last_os_error();CloseHandle(process);
            if ok==0{return Err(error);}Ok(tree)
        } }
        pub fn terminate(&self)->io::Result<()> { unsafe {
            if TerminateJobObject(self.job,1)==0 {return Err(io::Error::last_os_error());}
            for _ in 0..200 {
                let mut info:JOBOBJECT_BASIC_ACCOUNTING_INFORMATION=std::mem::zeroed();
                if QueryInformationJobObject(self.job,JobObjectBasicAccountingInformation,&mut info as *mut _ as *mut _,std::mem::size_of_val(&info) as u32,std::ptr::null_mut())==0 {return Err(io::Error::last_os_error());}
                if info.ActiveProcesses==0{return Ok(());}std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(io::Error::new(io::ErrorKind::TimedOut,"owned interpreter job remains active"))
        } }
    }
    impl Drop for Tree {fn drop(&mut self){unsafe{CloseHandle(self.job);}}}
}
#[cfg(unix)]
mod native {
    use super::*;
    pub struct Tree { pid:libc::pid_t, worker:bool }
    impl Tree {
        pub fn attach(pid:u32,worker:bool)->io::Result<Self>{Ok(Self{pid:pid as libc::pid_t,worker})}
        pub fn terminate(&self)->io::Result<()> {
            unsafe{libc::kill(-self.pid,libc::SIGKILL);}
            #[cfg(target_os="linux")]
            if self.worker {
                // The worker is a subreaper: a double-fork/setsid descendant is
                // reparented here rather than leaked to init when its parent exits.
                for _ in 0..200 {
                    let mut pids=std::collections::HashSet::from([std::process::id()]);
                    let entries:Vec<_>=std::fs::read_dir("/proc")?.flatten().filter_map(|e|{
                        let pid=e.file_name().to_str()?.parse::<u32>().ok()?;
                        let stat=std::fs::read_to_string(e.path().join("stat")).ok()?;
                        let parent=stat.rsplit_once(") ")?.1.split_whitespace().nth(1)?.parse::<u32>().ok()?;
                        Some((pid,parent))
                    }).collect();
                    loop {let old=pids.len();for (pid,parent) in &entries{if pids.contains(parent){pids.insert(*pid);}}if pids.len()==old{break;}}
                    pids.remove(&std::process::id());
                    for pid in &pids {unsafe{libc::kill(*pid as i32,libc::SIGKILL);}}
                    unsafe{while libc::waitpid(-1,std::ptr::null_mut(),libc::WNOHANG)>0{}}
                    if pids.is_empty(){return Ok(());}std::thread::sleep(std::time::Duration::from_millis(10));
                }
                return Err(io::Error::new(io::ErrorKind::TimedOut,"owned interpreter descendants remain active"));
            }
            Ok(())
        }
    }
    impl Drop for Tree {fn drop(&mut self){let _=self.terminate();}}
}
pub use native::Tree;
