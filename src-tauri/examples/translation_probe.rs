//! Run with cargo run -p duet --example translation_probe on a Mac with both language packs.
//! Translation needs the main dispatch queue, which Rust's standard test harness blocks.
#[cfg(all(duet_translation, not(test)))]
#[allow(dead_code)] // The example exercises the worker without registering Tauri commands.
mod probe {
    use duet_lib as _;
    include!("../src/translation.rs");

    pub fn check() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("cache.db");
        let request = vec![
            "paper reviewer".into(),
            "Review a manuscript and check whether the data supports its conclusions.".into(),
        ];
        let result = translate_cached(&path, request.clone(), system_translate);
        println!("{result:?}");
        assert_eq!(result.status, "ready");
        for key in &request {
            assert!(
                result.translations[key]
                    .chars()
                    .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
            );
        }
        let hit = translate_cached(&path, request, |_| panic!("cache miss"));
        assert_eq!(hit.translations, result.translations);
    }
}

#[cfg(all(duet_translation, not(test)))]
fn main() {
    unsafe extern "C" {
        fn dispatch_main() -> !;
    }
    std::thread::spawn(|| {
        let passed = std::panic::catch_unwind(probe::check).is_ok();
        std::process::exit(if passed { 0 } else { 1 });
    });
    // SAFETY: this is the process main thread, with no other event loop.
    unsafe { dispatch_main() }
}

#[cfg(not(duet_translation))]
fn main() {
    eprintln!("Requires the macOS 26+ SDK");
}
