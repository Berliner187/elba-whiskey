//! Time-based security rules. No clocks inside: callers pass `now`, tests pass fake times.
use std::time::{Duration, Instant, SystemTime};

/// Lock after a period without activity. `None` limit = never.
#[derive(Debug, Clone)]
pub struct IdleLock {
    limit: Option<Duration>,
    last: Instant,
}

impl IdleLock {
    pub fn new(secs: u32, now: Instant) -> IdleLock {
        IdleLock { limit: Self::limit_of(secs), last: now }
    }

    fn limit_of(secs: u32) -> Option<Duration> {
        (secs > 0).then(|| Duration::from_secs(secs as u64))
    }

    pub fn set_secs(&mut self, secs: u32) {
        self.limit = Self::limit_of(secs);
    }

    pub fn touch(&mut self, now: Instant) {
        self.last = now;
    }

    pub fn expired(&self, now: Instant) -> bool {
        self.limit.map_or(false, |l| now.saturating_duration_since(self.last) >= l)
    }

    /// When the lock will fire if nothing happens; `None` if it never will.
    pub fn deadline(&self) -> Option<Instant> {
        self.limit.map(|l| self.last + l)
    }
}

pub use elba_platform::clipboard::Clipboard;

/// Notices that the machine slept. The monotonic clock (what idle timers use) does not tick
/// while a laptop sleeps, so an idle lock alone would leave a closed laptop unlocked after it
/// wakes. The wall clock does jump. If it moved much further than the monotonic clock since
/// the last check, we slept (or somebody changed the clock; locking is the safe answer then).
#[derive(Debug)]
pub struct SleepDetector {
    wall: SystemTime,
    mono: Instant,
    slack: Duration,
}

impl SleepDetector {
    pub fn new(wall: SystemTime, mono: Instant) -> SleepDetector {
        SleepDetector { wall, mono, slack: Duration::from_secs(5) }
    }

    /// Call regularly (about once a second) with the current times.
    pub fn slept(&mut self, wall: SystemTime, mono: Instant) -> bool {
        let wall_d = wall.duration_since(self.wall).unwrap_or_else(|e| e.duration()); // backwards jump counts too
        let mono_d = mono.saturating_duration_since(self.mono);
        self.wall = wall;
        self.mono = mono;
        wall_d > mono_d + self.slack
    }
}

/// Copy a secret, then clear it after a delay, unless the clipboard has been taken over.
#[derive(Debug)]
pub struct ClipGuard {
    delay: Duration,
    pending: Option<(Instant, u64)>,
}

impl ClipGuard {
    pub fn new(delay_secs: u32) -> ClipGuard {
        ClipGuard { delay: Duration::from_secs(delay_secs as u64), pending: None }
    }

    /// The delay for the next copy; a countdown already running keeps its time.
    pub fn set_delay(&mut self, delay_secs: u32) {
        self.delay = Duration::from_secs(delay_secs as u64);
    }

    /// A second copy restarts the countdown for the new content.
    pub fn copy(&mut self, cb: &mut dyn Clipboard, text: &str, now: Instant) -> Result<(), String> {
        let token = cb.set_secret(text)?;
        self.pending = Some((now + self.delay, token));
        Ok(())
    }

    pub fn tick(&mut self, cb: &mut dyn Clipboard, now: Instant) {
        if let Some((due, token)) = self.pending {
            if now >= due {
                cb.clear_if_unchanged(token);
                self.pending = None;
            }
        }
    }

    /// On lock and on exit: clear now, with the same "only if still ours" rule.
    pub fn flush(&mut self, cb: &mut dyn Clipboard) {
        if let Some((_, token)) = self.pending.take() {
            cb.clear_if_unchanged(token);
        }
    }

    pub fn delay_secs(&self) -> u32 {
        self.delay.as_secs() as u32
    }

    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn due(&self) -> Option<Instant> {
        self.pending.map(|(d, _)| d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        counter: u64,
        content: String,
        cleared: u32,
    }
    impl Clipboard for Fake {
        fn set_secret(&mut self, text: &str) -> Result<u64, String> {
            self.counter += 1;
            self.content = text.into();
            Ok(self.counter)
        }
        fn clear_if_unchanged(&mut self, token: u64) {
            if token == self.counter {
                self.content.clear();
                self.cleared += 1;
            }
        }
    }
    impl Fake {
        /// The user copies something else: the OS counter moves on.
        fn user_copies(&mut self, text: &str) {
            self.counter += 1;
            self.content = text.into();
        }
    }

    #[test]
    fn clears_after_the_delay_and_not_before() {
        let t0 = Instant::now();
        let (mut cb, mut g) = (Fake::default(), ClipGuard::new(20));
        g.copy(&mut cb, "s3cret", t0).unwrap();
        g.tick(&mut cb, t0 + Duration::from_secs(19));
        assert_eq!(cb.content, "s3cret");
        g.tick(&mut cb, t0 + Duration::from_secs(20));
        assert_eq!(cb.content, "");
        assert!(!g.is_pending());
    }

    #[test]
    fn never_wipes_what_the_user_copied_afterwards() {
        let t0 = Instant::now();
        let (mut cb, mut g) = (Fake::default(), ClipGuard::new(20));
        g.copy(&mut cb, "s3cret", t0).unwrap();
        cb.user_copies("my shopping list");
        g.tick(&mut cb, t0 + Duration::from_secs(25));
        assert_eq!(cb.content, "my shopping list");
        assert_eq!(cb.cleared, 0);
    }

    #[test]
    fn second_copy_restarts_the_countdown() {
        let t0 = Instant::now();
        let (mut cb, mut g) = (Fake::default(), ClipGuard::new(20));
        g.copy(&mut cb, "one", t0).unwrap();
        g.copy(&mut cb, "two", t0 + Duration::from_secs(15)).unwrap();
        g.tick(&mut cb, t0 + Duration::from_secs(25));
        assert_eq!(cb.content, "two", "the first deadline must not clear the second secret");
        g.tick(&mut cb, t0 + Duration::from_secs(35));
        assert_eq!(cb.content, "");
    }

    #[test]
    fn flush_on_lock_clears_at_once_but_only_if_ours() {
        let t0 = Instant::now();
        let (mut cb, mut g) = (Fake::default(), ClipGuard::new(20));
        g.copy(&mut cb, "s3cret", t0).unwrap();
        g.flush(&mut cb);
        assert_eq!(cb.content, "");
        g.copy(&mut cb, "again", t0).unwrap();
        cb.user_copies("other");
        g.flush(&mut cb);
        assert_eq!(cb.content, "other");
    }

    #[test]
    fn sleep_is_seen_as_wall_clock_running_ahead_of_the_monotonic_one() {
        let (w0, m0) = (SystemTime::now(), Instant::now());
        let mut d = SleepDetector::new(w0, m0);
        // a normal second: both clocks agree
        assert!(!d.slept(w0 + Duration::from_secs(1), m0 + Duration::from_secs(1)));
        // lid closed for 8 hours: wall +8h, monotonic +1 s
        assert!(d.slept(w0 + Duration::from_secs(8 * 3600), m0 + Duration::from_secs(2)));
        // and it re-arms: the next normal tick is fine
        assert!(!d.slept(w0 + Duration::from_secs(8 * 3600 + 1), m0 + Duration::from_secs(3)));
        // a slow tick (busy machine) within the slack is not a sleep
        assert!(!d.slept(w0 + Duration::from_secs(8 * 3600 + 5), m0 + Duration::from_secs(6)));
    }

    #[test]
    fn clock_set_backwards_also_counts() {
        let (w0, m0) = (SystemTime::now(), Instant::now());
        let mut d = SleepDetector::new(w0 + Duration::from_secs(10_000), m0);
        assert!(d.slept(w0, m0 + Duration::from_secs(1)));
    }

    #[test]
    fn idle_lock_fires_only_after_inactivity_and_touch_resets_it() {
        let t0 = Instant::now();
        let mut l = IdleLock::new(300, t0);
        assert!(!l.expired(t0 + Duration::from_secs(299)));
        l.touch(t0 + Duration::from_secs(200));
        assert!(!l.expired(t0 + Duration::from_secs(499)));
        assert!(l.expired(t0 + Duration::from_secs(500)));
        assert_eq!(l.deadline(), Some(t0 + Duration::from_secs(500)));
        l.set_secs(0);
        assert!(!l.expired(t0 + Duration::from_secs(99_999)) && l.deadline().is_none());
    }
}
