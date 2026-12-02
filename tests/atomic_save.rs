use wxele::formats;

#[cfg(windows)]
#[test]
fn windows_save_retries_a_temporary_sharing_lock_and_preserves_a_persistent_lock() {
    use std::os::windows::fs::OpenOptionsExt;
    let folder = std::env::temp_dir().join(format!(
        "wxele-sharing-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&folder).unwrap();
    let path = folder.join("document.bin");
    std::fs::write(&path, b"original").unwrap();
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(3)
        .open(&path)
        .unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(80));
        drop(lock);
    });
    formats::atomic_write(&path, b"new complete content").unwrap();
    release.join().unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"new complete content");
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(3)
        .open(&path)
        .unwrap();
    let error = formats::atomic_write(&path, b"must not replace").unwrap_err();
    assert!(error.contains("document.bin"));
    assert_eq!(std::fs::read(&path).unwrap(), b"new complete content");
    drop(lock);
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(folder).unwrap();
}

#[test]
fn simultaneous_saves_have_distinct_temporaries_and_replace_complete_files() {
    let folder = std::env::temp_dir().join(format!(
        "wxele-atomic-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&folder).unwrap();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
    let handles = (0..8)
        .map(|worker| {
            let folder = folder.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                for round in 0..8 {
                    let path = folder.join(format!("{worker}-{round}.bin"));
                    for version in 0..2 {
                        formats::atomic_write(
                            &path,
                            format!("{worker}:{round}:{version}").as_bytes(),
                        )
                        .unwrap();
                    }
                }
            })
        })
        .collect::<Vec<_>>();
    for handle in handles {
        handle.join().unwrap();
    }
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 64);
    for worker in 0..8 {
        for round in 0..8 {
            let path = folder.join(format!("{worker}-{round}.bin"));
            assert_eq!(
                std::fs::read(&path).unwrap(),
                format!("{worker}:{round}:1").as_bytes()
            );
            std::fs::remove_file(path).unwrap();
        }
    }
    let directory = folder.join("existing-directory");
    std::fs::create_dir(&directory).unwrap();
    assert!(formats::atomic_write(&directory, b"must not replace directory").is_err());
    assert!(directory.is_dir());
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    std::fs::remove_dir(directory).unwrap();
    std::fs::remove_dir(folder).unwrap();
}
