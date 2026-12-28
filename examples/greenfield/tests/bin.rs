#[test]
fn demo_binary_runs_and_prints_email() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_greenfield-demo"))
        .output()
        .expect("run greenfield-demo binary");
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("dev@example.com"));
}
