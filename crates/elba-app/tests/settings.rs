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
    let s = Settings { sound: false, splash: Splash::Off, volume: 0.25, sort: Sort::Created, theme: "Falcon".to_string() };
    s.save(&p).unwrap();
    assert_eq!(Settings::load(&p), s.clone());
    std::fs::write(&p, "volume = 7\nsound = on\nsplash = FULL\n").unwrap();
    let l = Settings::load(&p);
    assert_eq!((l.volume, l.sound, l.splash), (1.0, true, Splash::Full));
    assert!(!d.path().join("sub").join("settings.conf.tmp").exists());
}
