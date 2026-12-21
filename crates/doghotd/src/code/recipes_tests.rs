use super::*;

fn path(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "doghot_recipes_{label}_{}.json",
        std::process::id()
    ))
}

#[test]
fn crud_and_name_validation() {
    let p = path("crud");
    let _ = fs::remove_file(&p);
    assert!(save_at(&p, "", "1", "").is_err());
    assert!(save_at(&p, "../bad", "1", "").is_err());
    assert!(save_at(&p, "ok", "return 42;", "test").is_ok());
    assert_eq!(get_at(&p, "ok").unwrap(), "return 42;");
    assert_eq!(list_at(&p).unwrap().len(), 1);
    assert_eq!(delete_at(&p, "ok").unwrap()["deleted"], true);
    let _ = fs::remove_file(p);
}

#[test]
fn recipe_file_size_is_limited() {
    let p = path("size");
    assert!(save_at(&p, "large", &"x".repeat(65 * 1024), "").is_err());
    assert!(!p.exists());
}

#[test]
fn concurrent_writes_preserve_all_recipes() {
    let p = path("race");
    let _ = fs::remove_file(&p);
    let threads: Vec<_> = (0..8)
        .map(|i| {
            let p = p.clone();
            std::thread::spawn(move || save_at(&p, &format!("r{i}"), "1", "").unwrap())
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    assert_eq!(load_at(&p).unwrap().len(), 8);
    let _ = fs::remove_file(&p);
    let _ = fs::remove_file(p.with_extension("json.lock"));
}
