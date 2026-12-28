use clap::Parser;
use rustmetrics::{run, Args, RunStatus};

fn base_args(dir: &std::path::Path) -> Args {
    let config_path = dir.join("test-config.toml");
    std::fs::write(
        &config_path,
        "[thresholds]\nmax_function_lines = 1000\nmax_dead_code_items = 100\n",
    )
    .unwrap();
    Args::parse_from([
        "rustmetrics",
        "--no-coverage",
        "--no-dead-code",
        "--config",
        &config_path.to_string_lossy(),
        "tests/fixtures/minimal_crate",
    ])
}

#[test]
fn unknown_format_is_rejected_with_error() {
    let dir = tempfile::tempdir().unwrap();
    let mut args = base_args(dir.path());
    args.format = "xml".to_string();
    let err = run(args).expect_err("unknown format must fail");
    assert!(err.to_string().contains("unsupported format"), "{err}");
}

#[test]
fn output_flag_writes_markdown_to_file() {
    let dir = tempfile::tempdir().unwrap();
    let out_file = dir.path().join("summary.md");
    let mut args = base_args(dir.path());
    args.format = "markdown".to_string();
    args.output = Some(out_file.clone());

    let status = run(args).expect("run succeeds");
    assert_eq!(status, RunStatus::Ok);
    let content = std::fs::read_to_string(out_file).unwrap();
    assert!(content.contains("## rustmetrics report"));
}
