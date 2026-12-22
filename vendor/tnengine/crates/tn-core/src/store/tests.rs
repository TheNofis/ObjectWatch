use super::*;
use crate::{Accent, Palette, Theme};

#[test]
fn first_run_roundtrip_and_isolation() {
    let tmp = tempfile::tempdir().unwrap();
    let a = SettingsStore::new(tmp.path().join("a"));
    let b = SettingsStore::new(tmp.path().join("b"));
    let mut prefs = Preferences::default();
    prefs.theme.accent = Accent::Amber;
    assert_eq!(a.load(&prefs).unwrap().preferences, prefs);
    assert!(!a.path().exists());
    a.save(&prefs).unwrap();
    prefs.language = Some("ru".into());
    prefs.switches.insert("demo".into(), true);
    a.save(&prefs).unwrap();
    assert_eq!(a.load(&Preferences::default()).unwrap().preferences, prefs);
    assert_eq!(
        b.load(&Preferences::default()).unwrap().preferences,
        Preferences::default()
    );
    assert!(a.path().with_extension("lock").is_file());
}

#[test]
fn keeps_broken_data_and_restores_defaults_once() {
    let tmp = tempfile::tempdir().unwrap();
    let store = SettingsStore::new(tmp.path());
    fs::write(store.path(), [0xffu8, 1]).unwrap();
    let prefs = Preferences {
        theme: Theme::new().accent(Accent::Green),
        ..Default::default()
    };
    let result = store.load(&prefs).unwrap();
    assert_eq!(fs::read(result.recovered.unwrap()).unwrap(), [0xff, 1]);
    assert_eq!(result.preferences, prefs);
    assert!(store.load(&prefs).unwrap().recovered.is_none());
}

#[test]
fn save_preserves_damage_before_and_after_loading() {
    let tmp = tempfile::tempdir().unwrap();
    let store = SettingsStore::new(tmp.path());
    let prefs = Preferences::default();
    for bytes in [b"broken".as_slice(), br#"{"version":1,"preferences":"#] {
        fs::write(store.path(), bytes).unwrap();
        assert_eq!(
            store.save(&prefs).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(fs::read(store.path()).unwrap(), bytes);
        let recovered = store.load(&prefs).unwrap().recovered.unwrap();
        assert_eq!(fs::read(recovered).unwrap(), bytes);
    }
}

#[test]
fn older_flat_settings_are_upgraded_on_save() {
    let tmp = tempfile::tempdir().unwrap();
    let store = SettingsStore::new(tmp.path());
    fs::write(
        store.path(),
        r#"{"version":0,"language":"ru","theme":{"font_size":99}}"#,
    )
    .unwrap();
    let prefs = store.load(&Preferences::default()).unwrap().preferences;
    assert_eq!(prefs.language.as_deref(), Some("ru"));
    assert_eq!(prefs.theme.font_size, 20);
    store.save(&prefs).unwrap();
    let current: Value = serde_json::from_slice(&fs::read(store.path()).unwrap()).unwrap();
    assert_eq!(current["version"], VERSION);
    assert_eq!(current["preferences"], json!(prefs));
}

#[test]
fn never_replaces_newer_schema() {
    let tmp = tempfile::tempdir().unwrap();
    let store = SettingsStore::new(tmp.path());
    let future = r#"{"version":2,"future":[7]}"#;
    fs::write(store.path(), future).unwrap();
    assert_eq!(
        store.load(&Preferences::default()).unwrap_err().kind(),
        io::ErrorKind::Unsupported
    );
    assert!(store.save(&Preferences::default()).is_err());
    assert_eq!(fs::read_to_string(store.path()).unwrap(), future);
}

#[test]
fn explicit_values_override_new_defaults_in_both_schemas() {
    let tmp = tempfile::tempdir().unwrap();
    let store = SettingsStore::new(tmp.path());
    let mut defaults = Preferences {
        language: Some("ru".into()),
        theme: Theme::new().palette(Palette::Midnight),
        ..Default::default()
    };
    defaults.switches.insert("old".into(), true);
    defaults.switches.insert("new".into(), true);
    let fields = json!({"switches":{"old":false},"theme":{"animations":false},"language":null});
    let mut legacy = fields.clone();
    legacy["version"] = json!(0);
    for doc in [legacy, envelope(fields)] {
        write_json(store.path(), &doc).unwrap();
        let prefs = store.load(&defaults).unwrap().preferences;
        assert!(prefs.switches["new"]);
        assert!(!prefs.switches["old"]);
        assert!(!prefs.theme.animations);
        assert_eq!(prefs.theme.palette, Palette::Midnight);
        assert_eq!(prefs.language, None);
        store.save(&defaults).unwrap();
        assert_eq!(store.load(&defaults).unwrap().preferences, defaults);
    }
}

#[test]
fn recovery_preserves_valid_fields_and_unknown_extensions() {
    let tmp = tempfile::tempdir().unwrap();
    let store = SettingsStore::new(tmp.path());
    let bytes = br#"{"version":1,"extra":42,"preferences":{"language":"ru","custom":"abc","theme":{"palette":"ocean","font_size":17,"new":true},"switches":{"valid":true,"bad":7}}}"#;
    fs::write(store.path(), bytes).unwrap();
    let loaded = store.load(&Preferences::default()).unwrap();
    assert_eq!(fs::read(loaded.recovered.unwrap()).unwrap(), bytes);
    let mut prefs = loaded.preferences;
    assert_eq!(prefs.language.as_deref(), Some("ru"));
    assert_eq!(prefs.theme.font_size, 17);
    assert!(prefs.switches["valid"]);
    prefs.theme.accent = Accent::Green;
    store.save(&prefs).unwrap();
    let doc: Value = serde_json::from_slice(&fs::read(store.path()).unwrap()).unwrap();
    assert_eq!(doc["extra"], 42);
    assert_eq!(doc["preferences"]["custom"], "abc");
    assert_eq!(doc["preferences"]["theme"]["new"], true);
    assert!(
        store
            .load(&Preferences::default())
            .unwrap()
            .recovered
            .is_none()
    );
}

#[test]
fn independent_sessions_merge_changes_even_after_later_writes() {
    let tmp = tempfile::tempdir().unwrap();
    let a = SettingsStore::new(tmp.path());
    let b = SettingsStore::new(tmp.path());
    let mut first = a.load(&Preferences::default()).unwrap().preferences;
    let mut second = b.load(&Preferences::default()).unwrap().preferences;
    first.theme.font_size = 18;
    first.language = Some("ru".into());
    first.switches.insert("a".into(), true);
    second.theme.accent = Accent::Green;
    second.switches.insert("b".into(), false);
    std::thread::scope(|s| {
        s.spawn(|| a.save(&first).unwrap());
        s.spawn(|| b.save(&second).unwrap());
    });
    first.theme.animations = false;
    a.save(&first).unwrap();
    second.switches.remove("b");
    b.save(&second).unwrap();
    first.theme.accent = Accent::Green;
    assert_eq!(a.load(&Preferences::default()).unwrap().preferences, first);
}

#[test]
fn failed_write_can_be_retried_without_advancing_the_baseline() {
    let tmp = tempfile::tempdir().unwrap();
    let store = SettingsStore::new(tmp.path());
    let mut prefs = store.load(&Preferences::default()).unwrap().preferences;
    prefs.theme.font_size = 18;
    let lock = store.lock().unwrap();
    assert_eq!(
        store.save(&prefs).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    assert!(!store.path().exists());
    drop(lock);
    store.save(&prefs).unwrap();
    assert_eq!(
        store.load(&Preferences::default()).unwrap().preferences,
        prefs
    );
}
