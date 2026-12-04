use elba_app::settings::*;

#[test]
fn defaults_when_missing_or_garbage() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(Settings::load(&d.path().join("none.conf")), Settings::default());
    let p = d.path().join("g.conf");
    std::fs::write(&p, "sound = maybe\nsplash = fancy\nvolume = loud\n\u{0}\u{1}junk").unwrap();
    assert_eq!(Settings::load(&p), Settings::default());
}

#[test]
fn saved_values_come_back_and_volume_is_clamped() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("sub").join("settings.conf");
    let s = Settings { sound: false, splash: Splash::Off, volume: 0.25, sort: Sort::Created, theme: "Falcon".to_string(), unlock_ms: 900, autolock: Some(600), group: false, segments: false, clip_secs: 30, reveal_secs: 5, dates: DateFormat::Long, old_days: 730 };
    s.save(&p).unwrap();
    assert_eq!(Settings::load(&p), s.clone());
    std::fs::write(&p, "volume = 7\nsound = on\nsplash = FULL\n").unwrap();
    let l = Settings::load(&p);
    assert_eq!((l.volume, l.sound, l.splash), (1.0, true, Splash::Full));
    assert!(!d.path().join("sub").join("settings.conf.tmp").exists());
}

#[test]
fn autolock_is_unset_by_default_and_accepts_seconds_or_never() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("s.conf");
    assert_eq!(Settings::default().autolock, None);
    std::fs::write(&p, "autolock = never\n").unwrap();
    assert_eq!(Settings::load(&p).autolock, Some(0));
    std::fs::write(&p, "autolock = 300\n").unwrap();
    assert_eq!(Settings::load(&p).autolock, Some(300));
    std::fs::write(&p, "autolock = soon\n").unwrap();
    assert_eq!(Settings::load(&p).autolock, None);
    let s = Settings { autolock: Some(0), ..Settings::default() };
    s.save(&p).unwrap();
    assert_eq!(Settings::load(&p).autolock, Some(0));
    Settings::default().save(&p).unwrap();
    assert_eq!(Settings::load(&p).autolock, None);
}

#[test]
fn grouping_and_segments_are_on_by_default_and_remembered() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("s.conf");
    let s = Settings::default();
    assert!(s.group && s.segments);
    Settings { group: false, ..Settings::default() }.save(&p).unwrap();
    let l = Settings::load(&p);
    assert!(!l.group && l.segments);
    std::fs::write(&p, "segments = off\n").unwrap();
    let l = Settings::load(&p);
    assert!(l.group && !l.segments);
}

#[test]
fn clipboard_reveal_dates_and_old_days_have_defaults_limits_and_persist() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("s.conf");
    let def = Settings::default();
    assert_eq!((def.clip_secs, def.reveal_secs, def.dates, def.old_days), (20, 10, DateFormat::Iso, 365));
    std::fs::write(&p, "clip = 1\nreveal = 99999\ndates = long\nold_days = 5\n").unwrap();
    let l = Settings::load(&p);
    assert_eq!((l.clip_secs, l.reveal_secs, l.dates, l.old_days), (5, 300, DateFormat::Long, 30));
    std::fs::write(&p, "clip = soon\ndates = weird\n").unwrap();
    assert_eq!(Settings::load(&p), Settings::default());
    Settings { clip_secs: 60, old_days: 180, ..Settings::default() }.save(&p).unwrap();
    let l = Settings::load(&p);
    assert_eq!((l.clip_secs, l.old_days), (60, 180));
}

#[test]
fn dates_are_written_in_the_chosen_format() {
    let t = elba_platform::time::utc(1_796_342_400 + 3_600 * 14 + 300); // 2026-12-04 14:05 UTC
    assert_eq!(DateFormat::Iso.day(&t), "2026-12-04");
    assert_eq!(DateFormat::Long.day(&t), "4 Dec 2026");
    assert_eq!(DateFormat::Long.day_time(&t), "4 Dec 2026 14:05");
}
