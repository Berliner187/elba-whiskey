#![allow(unsafe_code)]
//! Process hardening: no core dumps, no ptrace attach on Linux.

pub fn apply() {
    // SAFETY: plain libc calls with valid, initialised arguments.
    unsafe {
        let lim = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        libc::setrlimit(libc::RLIMIT_CORE, &lim);
        #[cfg(target_os = "linux")]
        {
            libc::prctl(libc::PR_SET_DUMPABLE, 0 as libc::c_ulong, 0 as libc::c_ulong, 0 as libc::c_ulong, 0 as libc::c_ulong);
        }
    }
}
