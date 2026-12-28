use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

use store::{Key, Store};

#[test]
fn get_or_make_valid_recovers_zero_filled_cache_entry() {
    static TEST_NEXT: AtomicU64 = AtomicU64::new(0);
    let root = std::env::temp_dir().join(format!(
        "kjk-store-valid-{}-{}",
        std::process::id(),
        TEST_NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let store = Store::at(&root);
    let key = Key::of("test-templates-v1", &[b"templates".as_slice()]);
    store
        .put("templates", &key, &[0u8; 64])
        .expect("seed corrupt");

    let mut saw_corrupt = false;
    let mut made_calls = 0;
    let (made, value) = store
        .get_or_make_valid(
            "templates",
            &key,
            |bytes| {
                if bytes.starts_with(b"OK:") {
                    Ok(bytes[3..].to_vec())
                } else {
                    Err("bad header")
                }
            },
            |path, err| {
                saw_corrupt = path.exists() && *err == "bad header";
            },
            || {
                made_calls += 1;
                Ok(b"OK:good".to_vec())
            },
        )
        .expect("rebuild corrupt entry");
    assert!(made);
    assert!(saw_corrupt);
    assert_eq!(made_calls, 1);
    assert_eq!(value, b"good");

    let (made_again, cached) = store
        .get_or_make_valid(
            "templates",
            &key,
            |bytes| {
                if bytes.starts_with(b"OK:") {
                    Ok(bytes[3..].to_vec())
                } else {
                    Err("bad header")
                }
            },
            |_, _| panic!("rebuilt entry must be valid"),
            || panic!("rebuilt entry must hit cache"),
        )
        .expect("read rebuilt cache");
    assert!(!made_again);
    assert_eq!(cached, b"good");

    let _ = fs::remove_dir_all(&root);
}
