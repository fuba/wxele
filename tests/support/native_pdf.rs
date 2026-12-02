use std::path::Path;

pub fn verify(input: &Path) {
    let binary = std::env::var_os("WXELE_TEST_DISTRIBUTION_BINARY")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_wxele").into());
    let pdf = input.with_extension("native-smoke.pdf");
    let output = std::process::Command::new(binary)
        .arg("--export")
        .arg(input)
        .arg(&pdf)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "PDF export failed for {}: {}",
        input.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    let bytes = std::fs::read(&pdf).unwrap();
    std::fs::remove_file(&pdf).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    assert!(bytes.windows(5).any(|window| window == b"%%EOF"));
}

pub fn verify_replacement(
    source: &Path,
    edited: &Path,
    replacement: &str,
    check: impl FnOnce(wxele::model::Document),
) {
    let Some(binary) = std::env::var_os("WXELE_TEST_DISTRIBUTION_BINARY") else {
        return;
    };
    std::fs::copy(source, edited).unwrap();
    let capture = edited.with_extension("native-edit.png");
    let mut command = if cfg!(target_os = "linux") && std::env::var_os("DISPLAY").is_none() {
        let mut command = std::process::Command::new("xvfb-run");
        command.arg("-a").arg(&binary);
        command
    } else {
        std::process::Command::new(binary)
    };
    let output = command
        .env("ICED_BACKEND", "tiny-skia")
        .arg("--open")
        .arg(edited)
        .arg("--capture")
        .arg(&capture)
        .arg("--capture-save-replace")
        .arg(replacement)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "Native editing failed for {}: {}",
        source.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        std::fs::read(&capture)
            .unwrap()
            .starts_with(b"\x89PNG\r\n\x1a\n")
    );
    std::fs::remove_file(capture).unwrap();
    check(wxele::formats::open(edited).unwrap());
}
