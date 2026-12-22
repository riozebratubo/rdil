// The Android host from the inside: what needs a real activity and a phone's own files.

use rdil::host::{activity, config, intents, permissions, platform};
use rdil_sys::android::jni::{Env, Val};
use rdil_test::{compare, expect_compare, rdil_test, verify};

fn env() -> Env {
    Env::here().expect("an env")
}

// ---- JNI ----

rdil_test!(Jni, text_goes_over_and_back_whole, {
    let e = env();
    for s in ["", "plain", "olá ação", "🙂 and 漢字", "a\u{0}b"] {
        let j = e.jstring(s).expect("a String");
        expect_compare!(e.text(&j), s);
        expect_compare!(e.int(&j, c"length", c"()I", &[]), Some(s.encode_utf16().count() as i32));
    }
});

rdil_test!(Jni, a_call_that_throws_answers_none_and_leaves_nothing_pending, {
    let e = env();
    let s = e.jstring("abc").expect("a String");
    // StringIndexOutOfBoundsException, NoSuchMethodError, NoClassDefFoundError
    verify!(e.obj(&s, c"substring", c"(I)Ljava/lang/String;", &[Val::I(99)]).is_none());
    verify!(e.int(&s, c"noSuchMethod", c"()I", &[]).is_none());
    verify!(e.class(c"no/such/Class").is_none());
    compare!(e.text(&e.obj(&s, c"substring", c"(I)Ljava/lang/String;", &[Val::I(1)]).expect("bc")), "bc");
});

rdil_test!(Jni, arrays, {
    let e = env();
    let a = e.strings(&["one", "dois 🙂"]).expect("a String[]");
    compare!(e.array_len(&a), 2);
    compare!(e.text(&e.element(&a, 1).expect("an element")), "dois 🙂");
    verify!(e.element(&a, 2).is_none());
    let b = e.bytes(&[1, 2, 255]).expect("a byte[]");
    compare!(e.read_bytes(&b, 2), vec![1, 2]);
    compare!(e.read_bytes(&b, 99), vec![1, 2, 255]);
});

rdil_test!(Jni, a_loop_of_calls_keeps_no_local_references, {
    // ART's table holds 512: twenty times as many, were each kept
    let e = env();
    for i in 0..10_000 {
        let s = e.jstring("x").expect("a String");
        if e.obj(&s, c"concat", c"(Ljava/lang/String;)Ljava/lang/String;", &[Val::L(&s)]).is_none() {
            verify!(i < 0);
        }
    }
});

rdil_test!(Jni, worker_threads_attach_and_detach_themselves, {
    // a thread that ends attached takes the process down with it
    let names: Vec<String> = (0..20).map(|_| std::thread::spawn(|| activity::with_context(|e, ctx| e.string(ctx, c"getPackageName", &[])).flatten().unwrap_or_default()).join().unwrap_or_default()).collect();
    verify!(names.iter().all(|n| n == "com.example.rdil.test"));
});

rdil_test!(Jni, a_global_reference_crosses_threads, {
    let g = {
        let s = env().jstring("kept").expect("a String");
        env().global(&s).expect("a global")
    };
    let t = std::thread::spawn(move || {
        let e = env();
        let t = e.text(&g);
        drop(g);
        t
    });
    compare!(t.join().unwrap_or_default(), "kept");
});

// ---- the activity ----

rdil_test!(Activity, its_folders_and_its_name, {
    compare!(activity::package_id(), "com.example.rdil.test");
    verify!(activity::sdk_version() >= 24);
    for d in [activity::files_dir(), activity::cache_dir(), activity::external_dir()] {
        let f = format!("{d}/rdil-probe.txt");
        verify!(std::fs::write(&f, "x").is_ok());
        let _ = std::fs::remove_file(f);
    }
    verify!(activity::cache_dir().ends_with("/cache"));
});

rdil_test!(Activity, languages, {
    verify!(config::locale().len() >= 2);
    let l = config::locales();
    verify!(!l.is_empty());
    // the first of the list is the configuration's
    verify!(l[0].replace('-', "_").starts_with(&config::locale()[..2]));
});

rdil_test!(Activity, what_system_this_is, {
    let s = platform::system_info();
    verify!(s.name.starts_with("Android "));
    compare!(s.api_level, activity::sdk_version());
    verify!(!s.model.is_empty() && !s.manufacturer.is_empty());
    let want = if cfg!(any(target_arch = "aarch64", target_arch = "arm")) { "arm64" } else { "x86_64" };
    compare!(s.arch, want);
    verify!(s.name.starts_with("Android "));
    let p = platform::power();
    verify!(p.known && (0..=100).contains(&p.level));
});

rdil_test!(Activity, permissions_not_asked_for_are_not_granted, {
    verify!(!permissions::has_permission("android.permission.CAMERA"));
    verify!(permissions::has_permission("android.permission.INTERNET")); // the manifest's, granted at install
    verify!(!permissions::has_permission("no.such.PERMISSION"));
});

rdil_test!(Activity, content_uris, {
    compare!(intents::content_uri_for("a b/é.txt"), Some("content://com.example.rdil.test.dilfileprovider/a%20b/%C3%A9.txt".to_string()));
    compare!(intents::handler_label("no.such.app", "x"), "no.such.app");
});

rdil_test!(Activity, assets, {
    verify!(rdil::host::read_asset("no/such/file.png").is_none());
});

rdil_test!(Activity, a_class_the_apk_has_not_is_a_miss_each_time, {
    verify!(activity::app_class(env(), "dil.NoSuchClass").is_none());
    verify!(activity::app_class(env(), "dil.NoSuchClass").is_none());
    verify!(activity::app_class(env(), "android.app.Activity").is_some());
});

// ---- fonts ----

rdil_test!(Fonts, the_phones_faces_cover_the_scripts, {
    use rdil_render::font;
    verify!(rdil::host::testing::use_system_fonts());
    let roboto = font::default_face();
    verify!(roboto.is_some());
    let (w, n) = (font::advance(roboto, 'W' as u32, 32.0), font::advance(roboto, 'i' as u32, 32.0));
    verify!(w > n && n > 0.0);
    // a bold face of its own, a serif, a monospace
    for (family, weight) in [("sans-serif", 700), ("serif", 400), ("monospace", 400)] {
        verify!(font::select(Some(family), weight, false).face.is_some());
    }
    // scripts Roboto lacks, each from the face that has it
    for c in ['漢', 'あ', '한', 'ع', 'ש', 'ก', 'अ', '🙂'] {
        // (a character no face has is drawn as Roboto's box)
        verify!(!font::has_glyph(roboto, c as u32));
        verify!(font::advance(roboto, c as u32, 32.0) > 0.0);
        verify!(rdil::host::testing::face_with_glyph(c));
    }
});

// ---- settings ----

rdil_test!(Settings, what_is_written_is_read_back, {
    let path = format!("{}/rdil-test.settings", activity::files_dir());
    let _ = std::fs::remove_file(&path);
    let mut cx = rdil_ui::Cx::new();
    rdil_ui::settings::open(&mut cx, &path);
    rdil_ui::settings::set_string(&mut cx, "k", "ação 🙂");
    verify!(rdil_ui::settings::flush(&mut cx));
    let mut again = rdil_ui::Cx::new();
    rdil_ui::settings::open(&mut again, &path);
    compare!(rdil_ui::settings::get_string(&again, "k", ""), "ação 🙂");
    let _ = std::fs::remove_file(&path);
});

// SystemToast.show() is the phone's own (system_toast): rdil draws none.
rdil_test!(Toast, the_systems_own, {
    let mut cx = rdil_ui::Cx::new();
    rdil::host::testing::install_platform(&mut cx);
    rdil_ui::screen::notify::system_toast(&mut cx, "rdil: a system toast \u{1F389}", rdil_ui::toast::LONG);
    verify!(!rdil_ui::toast::pending(&cx)); // its own would be waiting here
    std::thread::sleep(std::time::Duration::from_millis(2500));
});
