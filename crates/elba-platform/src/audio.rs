//! Playing sound that exists only in memory.
//!
//! The samples never touch the disk. macOS: the system's AudioToolbox (an AudioQueue, plain
//! C API, no extra crates). Linux: a pipe into `aplay` or `paplay`, if present. Elsewhere,
//! nothing (yet). Playback is best effort and silent on failure: a missing sound must never
//! become an error in the program. The system volume and mute switch apply as usual.
#![allow(unsafe_code)]

/// Play 16-bit mono samples at `rate` Hz, in the background. Returns at once.
pub fn play(samples: Vec<i16>, rate: u32) {
    if samples.is_empty() {
        return;
    }
    let _ = std::thread::Builder::new().name("elba-sound".into()).spawn(move || play_blocking(&samples, rate));
}

#[cfg(target_os = "macos")]
fn play_blocking(samples: &[i16], rate: u32) {
    use std::ffi::c_void;
    use std::ptr;

    #[repr(C)]
    struct StreamDescription {
        sample_rate: f64,
        format_id: u32,
        format_flags: u32,
        bytes_per_packet: u32,
        frames_per_packet: u32,
        bytes_per_frame: u32,
        channels_per_frame: u32,
        bits_per_channel: u32,
        reserved: u32,
    }

    #[repr(C)]
    struct QueueBuffer {
        capacity: u32,
        data: *mut c_void,
        byte_size: u32,
        user_data: *mut c_void,
        packet_capacity: u32,
        packet_descriptions: *mut c_void,
        packet_count: u32,
    }

    type Queue = *mut c_void;
    type Callback = extern "C" fn(*mut c_void, Queue, *mut QueueBuffer);

    #[link(name = "AudioToolbox", kind = "framework")]
    extern "C" {
        fn AudioQueueNewOutput(
            format: *const StreamDescription,
            callback: Callback,
            user_data: *mut c_void,
            run_loop: *mut c_void,
            run_loop_mode: *const c_void,
            flags: u32,
            queue: *mut Queue,
        ) -> i32;
        fn AudioQueueAllocateBuffer(queue: Queue, bytes: u32, buffer: *mut *mut QueueBuffer) -> i32;
        fn AudioQueueEnqueueBuffer(queue: Queue, buffer: *mut QueueBuffer, packets: u32, descriptions: *const c_void) -> i32;
        fn AudioQueueStart(queue: Queue, start_time: *const c_void) -> i32;
        fn AudioQueueStop(queue: Queue, immediate: u8) -> i32;
        fn AudioQueueDispose(queue: Queue, immediate: u8) -> i32;
    }

    extern "C" fn done(_: *mut c_void, _: Queue, _: *mut QueueBuffer) {}

    const LINEAR_PCM: u32 = 0x6C70_636D; // 'lpcm'
    const SIGNED_INTEGER_PACKED: u32 = 4 | 8; // kLinearPCMFormatFlagIsSignedInteger | IsPacked
    let format = StreamDescription {
        sample_rate: rate as f64,
        format_id: LINEAR_PCM,
        format_flags: SIGNED_INTEGER_PACKED,
        bytes_per_packet: 2,
        frames_per_packet: 1,
        bytes_per_frame: 2,
        channels_per_frame: 1,
        bits_per_channel: 16,
        reserved: 0,
    };
    let bytes = (samples.len() * 2) as u32;
    // SAFETY: plain calls into the system C API with valid pointers. `format` lives past
    // `AudioQueueNewOutput`; the buffer returned by `AudioQueueAllocateBuffer` is owned by
    // the queue, has room for `bytes` bytes (we asked for exactly that), and stays valid
    // until `AudioQueueDispose`; we copy `bytes` bytes into it from `samples`, which is
    // alive for the whole function. Every call's status is checked; on any failure the queue
    // (if it exists) is disposed and we return.
    unsafe {
        let mut queue: Queue = ptr::null_mut();
        if AudioQueueNewOutput(&format, done, ptr::null_mut(), ptr::null_mut(), ptr::null(), 0, &mut queue) != 0 || queue.is_null() {
            return;
        }
        let mut buffer: *mut QueueBuffer = ptr::null_mut();
        if AudioQueueAllocateBuffer(queue, bytes, &mut buffer) != 0 || buffer.is_null() || (*buffer).capacity < bytes {
            AudioQueueDispose(queue, 1);
            return;
        }
        ptr::copy_nonoverlapping(samples.as_ptr() as *const u8, (*buffer).data as *mut u8, bytes as usize);
        (*buffer).byte_size = bytes;
        if AudioQueueEnqueueBuffer(queue, buffer, 0, ptr::null()) != 0 || AudioQueueStart(queue, ptr::null()) != 0 {
            AudioQueueDispose(queue, 1);
            return;
        }
        let secs = samples.len() as f64 / rate as f64;
        std::thread::sleep(std::time::Duration::from_secs_f64(secs + 0.25));
        AudioQueueStop(queue, 1);
        AudioQueueDispose(queue, 1);
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn play_blocking(samples: &[i16], rate: u32) {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let rate_s = rate.to_string();
    let rate_arg = format!("--rate={rate}");
    let attempts: [(&str, Vec<&str>); 2] = [
        ("aplay", vec!["-q", "-t", "raw", "-f", "S16_LE", "-r", &rate_s, "-c", "1", "-"]),
        ("paplay", vec!["--raw", "--format=s16le", "--channels=1", &rate_arg]),
    ];
    for (prog, args) in attempts {
        let Ok(mut child) = Command::new(prog).args(&args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else {
            continue;
        };
        if let Some(mut stdin) = child.stdin.take() {
            let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
            let _ = stdin.write_all(&bytes);
        }
        let _ = child.wait();
        return;
    }
}

#[cfg(not(unix))]
fn play_blocking(_samples: &[i16], _rate: u32) {}
