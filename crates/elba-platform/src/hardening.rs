//! Process hardening. Call once, early, before any secret is loaded.
#![allow(unsafe_code)]

/// Unix: no core dumps. Linux: also not dumpable, so other processes of the same user
/// cannot `ptrace` us or read `/proc/<pid>/mem`.
/// Windows: nothing yet (crash-dump suppression needs Windows API bindings; tracked in
/// SPEC.md, stage 9).
pub fn apply() {
    #[cfg(unix)]
    {
        // SAFETY: plain libc calls with valid, initialised arguments; no pointers escape.
        unsafe {
            let lim = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
            libc::setrlimit(libc::RLIMIT_CORE, &lim);
            #[cfg(target_os = "linux")]
            {
                libc::prctl(libc::PR_SET_DUMPABLE, 0 as libc::c_ulong, 0 as libc::c_ulong, 0 as libc::c_ulong, 0 as libc::c_ulong);
            }
        }
    }
}
