use super::*;

fn put16(buf: &mut [u8], at: usize, words: u16) {
    buf[at..at + 2].copy_from_slice(&words.to_le_bytes());
}

fn put32(buf: &mut [u8], at: usize, words: u32) {
    buf[at..at + 4].copy_from_slice(&words.to_le_bytes());
}

fn chunk(ty: u16, mut header: Vec<u8>, payload: &[u8]) -> Vec<u8> {
    let head = header.len();
    put16(&mut header, 0, ty);
    put16(&mut header, 2, head as u16);
    header.extend(payload);
    header.resize(header.len().next_multiple_of(4), 0);
    let len = header.len() as u32;
    put32(&mut header, 4, len);
    header
}

fn strings(names: &[&str]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut offsets = Vec::new();
    for text in names {
        offsets.extend((bytes.len() as u32).to_le_bytes());
        bytes.extend([text.encode_utf16().count() as u8, text.len() as u8]);
        bytes.extend(text.as_bytes());
        bytes.push(0);
    }
    let mut h = vec![0; 28];
    put32(&mut h, 8, names.len() as u32);
    put32(&mut h, 16, 256);
    put32(&mut h, 20, 28 + offsets.len() as u32);
    offsets.extend(bytes);
    chunk(1, h, &offsets)
}

fn resource_table(names: &[&str], language: &[u8; 2], region: &[u8; 2], index_mode: u8, text_index: u32, compact: bool) -> Vec<u8> {
    let mut ty = vec![0; 84];
    ty[8] = 1;
    ty[9] = index_mode;
    put32(&mut ty, 12, 1);
    put32(&mut ty, 16, 88);
    put32(&mut ty, 20, 64);
    ty[28..30].copy_from_slice(language);
    ty[30..32].copy_from_slice(region);
    let mut values = vec![0; if compact { 12 } else { 20 }];
    if compact {
        put16(&mut values, 6, 8 | (3 << 8));
        put32(&mut values, 8, text_index);
    } else {
        put16(&mut values, 4, 8);
        put16(&mut values, 12, 8);
        values[15] = 3;
        put32(&mut values, 16, text_index);
    }
    let mut pkg = vec![0; 288];
    put32(&mut pkg, 8, 0x7f);
    let mut parts = strings(names);
    parts.extend(chunk(0x0200, pkg, &chunk(0x0201, ty, &values)));
    let mut root = vec![0; 12];
    put32(&mut root, 8, 1);
    chunk(2, root, &parts)
}

#[test]
fn a_locale_split_overrides_the_base_through_sparse_and_compact_entries() {
    let base = Path::new("base.apk");
    let hans = Path::new("split_config.zh.apk");
    let hant = Path::new("split_config.zh-TW.apk");
    let tables = [
        (base, resource_table(&["Default"], &[0; 2], &[0; 2], 0, 0, false)),
        (hans, resource_table(&["中文"], b"zh", b"CN", 1, 0, true)),
        (hant, resource_table(&["繁體"], b"zh", b"TW", 2, 0, false)),
    ];
    for (lang, path, expected) in [("zh-CN", hans, "中文"), ("zh-TW", hant, "繁體"), ("en", base, "Default")] {
        assert_eq!(table::resolve(&tables, 0x7f010000, lang, false)[0], (path, expected.to_string()));
    }
    assert!(table::resolve(&tables, 0x7f010001, "zh-CN", false).is_empty());
    let mut broken = tables[0].1.clone();
    for size in 0..broken.len() {
        assert!(table::resolve(&[(base, broken[..size].to_vec())], 0x7f010000, "en", false).is_empty());
    }
    put32(&mut broken, 4, u32::MAX);
    assert!(table::resolve(&[(base, broken)], 0x7f010000, "en", false).is_empty());
}

#[test]
fn locale_splits_survive_the_read_budget() {
    let mut files = vec![PathBuf::from("base.apk")];
    files.extend((0..80).map(|n| PathBuf::from(format!("feature{n:02}.apk"))));
    files.extend(["split_config.en.apk", "split_config.zh.apk", "split_config.zh-rCN.apk", "split_config.b+zh+Hant.apk"].map(PathBuf::from));
    for (lang, preferred) in [("zh-CN", "split_config.zh-rCN.apk"), ("zh-TW", "split_config.b+zh+Hant.apk"), ("en", "split_config.en.apk")] {
        let ordered = read_order(&files, lang);
        assert_eq!(ordered.len(), 32);
        assert_eq!(ordered[0], Path::new("base.apk"));
        assert_eq!(ordered[1], Path::new(preferred));
    }
}

#[test]
fn package_labels_fit_one_line() {
    assert_eq!(clean_label(" Hail 🧊\nother text "), Some("Hail 🧊".into()));
    assert_eq!(clean_label("com.\u{202e}HE"), Some("com.HE".into()));
}

#[test]
fn static_webp_keeps_its_alpha_and_large_or_animated_icons_are_omitted() {
    let png = icon_png(include_bytes!("fixtures/two-pixel.webp").to_vec()).unwrap();
    let mut image = png::Decoder::new(png.as_slice()).read_info().unwrap();
    let mut decoded = vec![0; image.output_buffer_size()];
    let frame = image.next_frame(&mut decoded).unwrap();
    assert_eq!((frame.width, frame.height, frame.color_type), (2, 1, png::ColorType::Rgba));
    assert_eq!(decoded, [0, 0, 255, 128, 0, 0, 255, 128]);
    assert!(icon_png(include_bytes!("fixtures/two-frame.webp").to_vec()).is_none());
    assert!(icon_png(include_bytes!("fixtures/wide.webp").to_vec()).is_none());
}

/// Assemble just the framework name-to-ID map and the start tags needed to
/// read an application. A missing/wrong package must never supply another
/// package's label, including when only its split matches.
#[test]
fn manifest_reads_the_application_and_checks_the_package_id() {
    let names = ["manifest", "application", "package", "org.example", "label", "icon", "Example", "http://schemas.android.com/apk/res/android", "split"];
    let tag = |name: u32, attrs: &[(u32, u32, u8, u32)]| {
        let mut ext = vec![0; 20];
        put32(&mut ext, 0, u32::MAX);
        put32(&mut ext, 4, name);
        put16(&mut ext, 8, 20);
        put16(&mut ext, 10, 20);
        put16(&mut ext, 12, attrs.len() as u16);
        for &(ns, key, ty, data) in attrs {
            let mut attr = [0; 20];
            put32(&mut attr, 0, ns);
            put32(&mut attr, 4, key);
            put32(&mut attr, 8, u32::MAX);
            put16(&mut attr, 12, 8);
            attr[15] = ty;
            put32(&mut attr, 16, data);
            ext.extend(attr);
        }
        chunk(0x0102, vec![0; 16], &ext)
    };
    let mut parts = strings(&names);
    parts.extend(tag(0, &[(u32::MAX, 2, 3, 3)]));
    parts.extend(tag(1, &[(7, 4, 3, 6), (7, 5, 1, 0x7f080011)]));
    let xml = chunk(3, vec![0; 8], &parts);
    let app = manifest(&xml, Some("org.example")).unwrap();
    assert_eq!(app.label, Some(Value::Text("Example".into())));
    assert_eq!(app.icon, Some(Value::Ref(0x7f080011)));
    assert!(manifest(&xml, Some("org.other")).is_none());
    let discovered = manifest(&xml, None).unwrap();
    assert_eq!(discovered.package, "org.example");
    assert!(!discovered.split);
    let mut split = strings(&names);
    split.extend(tag(0, &[(u32::MAX, 2, 3, 3), (u32::MAX, 8, 3, 6)]));
    assert!(manifest(&chunk(3, vec![0; 8], &split), None).unwrap().split);
    for size in 0..xml.len() {
        assert!(manifest(&xml[..size], Some("org.example")).is_none());
    }
}

/// Local integration sample: one base (and optional installed splits) copied
/// from a device. Commercial APKs are not fixtures in the repository.
#[test]
#[ignore = "set SKYWARD_SAMPLE_APKS to installed APK paths and optionally SKYWARD_SAMPLE_PACKAGE to the expected ID"]
fn installed_apk() {
    let files: Vec<_> = std::env::split_paths(&std::env::var_os("SKYWARD_SAMPLE_APKS").unwrap()).collect();
    let lang = std::env::var("SKYWARD_SAMPLE_LANG").unwrap_or_else(|_| "zh-CN".into());
    for path in &files {
        assert!(path.is_file(), "sample APK does not exist: {}", path.display());
    }
    let id = package_id(&files[0]).expect("base manifest package ID");
    if let Ok(expected) = std::env::var("SKYWARD_SAMPLE_PACKAGE") { assert_eq!(id, expected); }
    let (name, icon) = read_apks(&files, &id, &lang);
    eprintln!("{id}: {name:?}, PNG size: {:?}", icon.as_ref().map(Vec::len));
    if icon.is_none() {
        let mut zip = open_zip(&files[0]).unwrap();
        let app = manifest(&entry(&mut zip, "AndroidManifest.xml", MANIFEST_LIMIT).unwrap(), Some(&id)).unwrap();
        if let (Some(Value::Ref(drawable)), Some(table)) = (app.icon, entry(&mut zip, "resources.arsc", TABLE_LIMIT)) {
            let table = [(files[0].as_path(), table)];
            eprintln!("base drawable files: {:?}", table::resolve(&table, drawable, &lang, false));
        }
    }
    assert!(name.is_some());
    if let Ok(expected) = std::env::var("SKYWARD_SAMPLE_LABEL") { assert_eq!(name, Some(expected)); }
    if std::env::var_os("SKYWARD_SAMPLE_PNG").is_some() { assert!(icon.is_some()); }
}
