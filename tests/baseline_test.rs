#[cfg(unix)]
mod unix_tests {
    use assert_cmd::Command;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    fn run_bin(cwd: &Path, args: &[&str]) -> std::process::Output {
        let mut cmd = Command::cargo_bin("rustmetrics").unwrap();
        cmd.current_dir(cwd)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GITHUB_BASE_REF")
            .env_remove("CARGO_LLVM_COV")
            .env_remove("RUSTC_WRAPPER");
        cmd.args(args).output().unwrap()
    }

    /// Returns `(script_path, ran_marker_path)` for a fake llvm-cov binary.
    fn fake_llvm_cov(
        dir: &Path,
        tag: &str,
        line_pct: &str,
        branch_pct: &str,
    ) -> (PathBuf, PathBuf) {
        let script = dir.join(format!("fake-cov-{tag}.sh"));
        let marker = dir.join(format!("cov-ran-{tag}.marker"));
        let json = format!(
            "{{\"data\":[{{\"totals\":{{\"lines\":{{\"count\":10000,\"covered\":9000,\"percent\":{line_pct}}},\"branches\":{{\"count\":100,\"covered\":80,\"percent\":{branch_pct}}},\"functions\":{{\"count\":50,\"covered\":45,\"percent\":90.0}}}}}}]}}"
        );
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\ntouch '{}'\nprintf '%s' '{}'\n",
                marker.display(),
                json
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        (script, marker)
    }

    fn cfg_with(script: &Path, min_cov: &str) -> String {
        format!(
            "# top comment\n[providers]\ncoverage = {{ enabled = true, command = \"{}\", branch = true }} # inline table\ndead_code = {{ enabled = true, rustflags = \"-W dead_code\" }}\n\n[thresholds]\n# floor above\nmin_line_coverage = {min_cov} # floor inline\nmax_function_lines = 100\n",
            script.display()
        )
    }

    #[test]
    fn byte_identical_except_numeric_value_with_crlf_and_comments() {
        let dir = tempfile::tempdir().unwrap();
        let (script, _marker) = fake_llvm_cov(dir.path(), "a", "93.52", "80.0");
        let raw_lf = cfg_with(&script, "0.80");
        let raw_crlf = raw_lf.replace('\n', "\r\n");
        let cfg = dir.path().join("rustmetrics.toml");
        std::fs::write(&cfg, raw_crlf.as_bytes()).unwrap();
        let before = std::fs::read(&cfg).unwrap();

        let out = run_bin(
            dir.path(),
            &[
                "--update-baseline",
                "--config",
                cfg.to_str().unwrap(),
                "--no-dead-code",
                "--no-function-size",
                dir.path().to_str().unwrap(),
            ],
        );
        assert!(
            out.status.success(),
            "stdout={} stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert!(
            stdout.contains("min_line_coverage: 0.80 -> 0.93"),
            "{stdout}"
        );
        assert!(!stdout.trim().is_empty());

        let after = std::fs::read(&cfg).unwrap();
        let expected = raw_crlf.replacen("min_line_coverage = 0.80", "min_line_coverage = 0.93", 1);
        assert_eq!(after, expected.as_bytes());
        assert_ne!(after, before);
        assert_eq!(
            after.iter().filter(|&&b| b == b'\r').count(),
            before.iter().filter(|&&b| b == b'\r').count()
        );
        let parsed = rustmetrics::Config::load(Some(&cfg)).unwrap();
        assert_eq!(parsed.thresholds.min_line_coverage, Some(0.93));
    }

    #[test]
    fn precision_variants_and_float_edge_cases() {
        let cases = [
            ("93.526", 2, "0.93"),
            ("93.526", 4, "0.9352"),
            ("93.526", 3, "0.935"),
            ("85.0", 2, "0.85"),
            ("29.0", 2, "0.29"),
        ];
        for (pct, prec, expected_lit) in cases {
            let dir = tempfile::tempdir().unwrap();
            let (script, _) = fake_llvm_cov(dir.path(), "p", pct, "80.0");
            let cfg = dir.path().join("rustmetrics.toml");
            std::fs::write(&cfg, cfg_with(&script, "0.10")).unwrap();
            let prec_str = prec.to_string();
            let out = run_bin(
                dir.path(),
                &[
                    "--update-baseline",
                    "--config",
                    cfg.to_str().unwrap(),
                    "--no-dead-code",
                    "--no-function-size",
                    "--precision",
                    &prec_str,
                    dir.path().to_str().unwrap(),
                ],
            );
            assert!(out.status.success(), "case {pct} p{prec}");
            let text = std::fs::read_to_string(&cfg).unwrap();
            assert!(
                text.contains(&format!("min_line_coverage = {expected_lit} ")),
                "case {pct} p{prec}: {text}"
            );
            let parsed = rustmetrics::Config::load(Some(&cfg)).unwrap();
            assert_eq!(
                parsed.thresholds.min_line_coverage,
                expected_lit.parse::<f64>().ok()
            );
        }
    }

    #[test]
    fn refuses_lower_without_allow_lower_and_preserves_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let (script, _) = fake_llvm_cov(dir.path(), "low", "78.0", "80.0");
        let cfg = dir.path().join("rustmetrics.toml");
        std::fs::write(&cfg, cfg_with(&script, "0.80")).unwrap();
        let before = std::fs::read(&cfg).unwrap();

        let out = run_bin(
            dir.path(),
            &[
                "--update-baseline",
                "--config",
                cfg.to_str().unwrap(),
                "--no-dead-code",
                "--no-function-size",
                dir.path().to_str().unwrap(),
            ],
        );
        assert_eq!(out.status.code(), Some(2));
        assert_eq!(
            std::fs::read(&cfg).unwrap(),
            before,
            "file must be byte-identical"
        );
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(stderr.contains("measured 0.78"), "{stderr}");
        assert!(stderr.contains("below current gate 0.8"), "{stderr}");
        assert!(
            stderr.contains("pass --allow-lower to explicitly lower"),
            "{stderr}"
        );

        // --allow-lower explicitly permits lowering with downward floor.
        let out2 = run_bin(
            dir.path(),
            &[
                "--update-baseline",
                "--allow-lower",
                "--config",
                cfg.to_str().unwrap(),
                "--no-dead-code",
                "--no-function-size",
                dir.path().to_str().unwrap(),
            ],
        );
        assert!(out2.status.success());
        let text = std::fs::read_to_string(&cfg).unwrap();
        assert!(
            text.contains("min_line_coverage = 0.78 # floor inline"),
            "{text}"
        );
    }

    #[test]
    fn update_then_normal_run_exits_zero_on_unchanged_code() {
        let dir = tempfile::tempdir().unwrap();
        let (script, _) = fake_llvm_cov(dir.path(), "e2e", "93.52", "80.0");
        let cfg = dir.path().join("rustmetrics.toml");
        std::fs::write(&cfg, cfg_with(&script, "0.80")).unwrap();

        let upd = run_bin(
            dir.path(),
            &[
                "--update-baseline",
                "--config",
                cfg.to_str().unwrap(),
                "--no-dead-code",
                "--no-function-size",
                dir.path().to_str().unwrap(),
            ],
        );
        assert!(upd.status.success(), "update failed");

        // Measured 0.9352 >= pinned 0.93 -> normal run must pass with exit 0.
        let normal = run_bin(
            dir.path(),
            &[
                "--config",
                cfg.to_str().unwrap(),
                "--no-dead-code",
                "--no-function-size",
                "--format",
                "json",
                dir.path().to_str().unwrap(),
            ],
        );
        assert!(
            normal.status.success(),
            "normal run failed: {}",
            String::from_utf8_lossy(&normal.stderr)
        );
        let json: serde_json::Value = serde_json::from_slice(&normal.stdout).unwrap();
        assert_eq!(json["threshold_violations"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn missing_key_insertion_and_multi_key_atomic_refusal() {
        let dir = tempfile::tempdir().unwrap();
        let (script, _) = fake_llvm_cov(dir.path(), "multi", "93.52", "80.0");
        let cfg = dir.path().join("rustmetrics.toml");
        let no_min_line = format!(
            "[providers]\ncoverage = {{ enabled = true, command = \"{}\", branch = true }}\n\n[thresholds]\nmax_function_lines = 100\n",
            script.display()
        );
        std::fs::write(&cfg, &no_min_line).unwrap();

        // Insert missing min_line_coverage AND update min_branch_coverage at once (both >= gates).
        let out = run_bin(
            dir.path(),
            &[
                "--update-baseline",
                "--baseline-keys",
                "min_line_coverage,min_branch_coverage",
                "--config",
                cfg.to_str().unwrap(),
                "--no-dead-code",
                "--no-function-size",
                dir.path().to_str().unwrap(),
            ],
        );
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = std::fs::read_to_string(&cfg).unwrap();
        let parsed = rustmetrics::Config::load(Some(&cfg)).unwrap();
        assert_eq!(parsed.thresholds.min_line_coverage, Some(0.93));
        assert_eq!(parsed.thresholds.min_branch_coverage, Some(0.80));
        assert!(text.contains("max_function_lines = 100\n"));

        // Atomic multi-key refusal: key 1 ok, key 2 lowers -> NEITHER key written.
        let with_high_branch =
            text.replace("min_branch_coverage = 0.80", "min_branch_coverage = 0.85");
        std::fs::write(&cfg, &with_high_branch).unwrap();
        let before2 = std::fs::read(&cfg).unwrap();
        let out2 = run_bin(
            dir.path(),
            &[
                "--update-baseline",
                "--baseline-keys",
                "min_line_coverage,min_branch_coverage",
                "--config",
                cfg.to_str().unwrap(),
                "--no-dead-code",
                "--no-function-size",
                dir.path().to_str().unwrap(),
            ],
        );
        assert_eq!(out2.status.code(), Some(2));
        assert_eq!(std::fs::read(&cfg).unwrap(), before2);

        // Brand-new [thresholds] section created at end when absent.
        let only_prov = format!(
            "[providers]\ncoverage = {{ enabled = true, command = \"{}\" }}\n",
            script.display()
        );
        std::fs::write(&cfg, &only_prov).unwrap();
        let out3 = run_bin(
            dir.path(),
            &[
                "--update-baseline",
                "--config",
                cfg.to_str().unwrap(),
                "--no-dead-code",
                "--no-function-size",
                dir.path().to_str().unwrap(),
            ],
        );
        assert!(out3.status.success());
        let text3 = std::fs::read_to_string(&cfg).unwrap();
        assert!(
            text3.starts_with(&only_prov),
            "existing prefix byte-identical: {text3}"
        );
        assert!(text3.contains("\n[thresholds]\nmin_line_coverage = 0.93\n"));
    }

    #[test]
    fn invalid_keys_precision_and_non_numeric_values_exit_2_without_spawning() {
        let dir = tempfile::tempdir().unwrap();
        let (script, marker) = fake_llvm_cov(dir.path(), "sent", "93.52", "80.0");
        let cfg = dir.path().join("rustmetrics.toml");
        std::fs::write(&cfg, cfg_with(&script, "0.80")).unwrap();
        let before = std::fs::read(&cfg).unwrap();

        let cases: Vec<Vec<&str>> = vec![
            vec!["--baseline-keys", "min_line_coverge"],
            vec!["--baseline-keys", "max_function_lines"],
            vec!["--baseline-keys", ""],
            vec!["--precision", "0"],
            vec!["--precision", "1"],
            vec!["--precision", "5"],
            vec!["--precision", "6"],
            vec!["--precision", "7"],
            vec!["--precision", "99"],
            vec!["--format", "json"],
            vec!["--format", "markdown"],
            vec!["--output", "baseline-out.json"],
        ];
        for extra in cases {
            let mut args = vec![
                "--update-baseline",
                "--config",
                cfg.to_str().unwrap(),
                "--no-dead-code",
                "--no-function-size",
            ];
            args.extend(extra);
            args.push(dir.path().to_str().unwrap());
            let out = run_bin(dir.path(), &args);
            assert_eq!(out.status.code(), Some(2), "args {args:?}");
            assert!(
                !marker.exists(),
                "coverage provider must not run on flag error"
            );
            assert!(!dir.path().join("baseline-out.json").exists());
            assert_eq!(std::fs::read(&cfg).unwrap(), before);
        }

        // Clap requires --update-baseline for modifier flags.
        for flag in ["--allow-lower", "--baseline-keys"] {
            let mut args = vec!["--config", cfg.to_str().unwrap(), flag];
            if flag == "--baseline-keys" {
                args.push("min_line_coverage");
            }
            args.push(dir.path().to_str().unwrap());
            assert_eq!(run_bin(dir.path(), &args).status.code(), Some(2));
        }

        // Non-numeric existing TOML value: file untouched, exit 2.
        let bad = cfg_with(&script, "\"eighty\"");
        std::fs::write(&cfg, &bad).unwrap();
        let out = run_bin(
            dir.path(),
            &[
                "--update-baseline",
                "--config",
                cfg.to_str().unwrap(),
                "--no-dead-code",
                "--no-function-size",
                dir.path().to_str().unwrap(),
            ],
        );
        assert_eq!(out.status.code(), Some(2));
        assert_eq!(std::fs::read_to_string(&cfg).unwrap(), bad);

        // Rewriter unit-level refusal on non-numeric token (bool/string).
        let src = "[thresholds]\nmin_line_coverage = \"0.85\"\n";
        assert!(
            rustmetrics::config_lines::set_threshold_number(src, "min_line_coverage", "0.90")
                .is_err()
        );
        assert_eq!(src, "[thresholds]\nmin_line_coverage = \"0.85\"\n");
    }

    #[test]
    fn legacy_mode_maps_precision_and_format_errors_to_exit_1() {
        let dir = tempfile::tempdir().unwrap();
        let (script, marker) = fake_llvm_cov(dir.path(), "leg", "93.52", "80.0");
        let cfg = dir.path().join("rustmetrics.toml");
        std::fs::write(&cfg, cfg_with(&script, "0.80")).unwrap();
        let before = std::fs::read(&cfg).unwrap();
        for extra in [
            vec!["--precision", "0"],
            vec!["--precision", "5"],
            vec!["--format", "json"],
            vec!["--output", "baseline-out.json"],
        ] {
            let mut args = vec![
                "--update-baseline",
                "--exit-code-mode",
                "legacy",
                "--config",
                cfg.to_str().unwrap(),
                "--no-dead-code",
                "--no-function-size",
            ];
            args.extend(extra);
            args.push(dir.path().to_str().unwrap());
            let out = run_bin(dir.path(), &args);
            assert_eq!(out.status.code(), Some(1), "args {args:?}");
            assert!(!marker.exists());
            assert_eq!(std::fs::read(&cfg).unwrap(), before);
        }
        assert!(!dir.path().join("baseline-out.json").exists());
    }

    fn assert_no_tmp_leftovers(dir: &Path) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            assert!(!name.ends_with(".tmp"), "leftover temp file: {name}");
        }
    }

    fn assert_check_config_ok(dir: &Path, cfg: &Path) {
        let out = run_bin(dir, &["--check-config", "--config", cfg.to_str().unwrap()]);
        assert!(
            out.status.success(),
            "post-update --check-config failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn provider_failure_and_unmeasured_metrics_fail_closed() {
        let dir = tempfile::tempdir().unwrap();
        // Failing coverage provider -> ExitError::tool (3 std / 1 legacy), bytes unchanged.
        let failing = dir.path().join("fail-cov.sh");
        std::fs::write(&failing, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(&failing, std::fs::Permissions::from_mode(0o755)).unwrap();
        let cfg = dir.path().join("rustmetrics.toml");
        std::fs::write(&cfg, cfg_with(&failing, "0.80")).unwrap();
        let before = std::fs::read(&cfg).unwrap();
        for (extra, expected_code) in [(vec![], 3), (vec!["--exit-code-mode", "legacy"], 1)] {
            let mut args = vec![
                "--update-baseline",
                "--config",
                cfg.to_str().unwrap(),
                "--no-dead-code",
                "--no-function-size",
            ];
            args.extend(extra);
            args.push(dir.path().to_str().unwrap());
            let out = run_bin(dir.path(), &args);
            assert_eq!(out.status.code(), Some(expected_code));
            assert!(out.stdout.is_empty(), "no stdout on failure");
            assert_eq!(std::fs::read(&cfg).unwrap(), before);
            assert_no_tmp_leftovers(dir.path());
        }

        // --no-coverage -> requested metric unmeasured -> exit 2 (std), bytes unchanged.
        let (script, _) = fake_llvm_cov(dir.path(), "unmeas", "93.52", "80.0");
        std::fs::write(&cfg, cfg_with(&script, "0.80")).unwrap();
        let before2 = std::fs::read(&cfg).unwrap();
        let out = run_bin(
            dir.path(),
            &[
                "--update-baseline",
                "--no-coverage",
                "--no-dead-code",
                "--no-function-size",
                "--config",
                cfg.to_str().unwrap(),
                dir.path().to_str().unwrap(),
            ],
        );
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        assert_eq!(std::fs::read(&cfg).unwrap(), before2);
        assert_no_tmp_leftovers(dir.path());

        // Unmeasured branch counters (count = 0 -> branch_rate None) -> exit 2.
        let script0 = dir.path().join("zero-branch-cov.sh");
        std::fs::write(
            &script0,
            "#!/bin/sh\nprintf '%s' '{\"data\":[{\"totals\":{\"lines\":{\"count\":100,\"covered\":93,\"percent\":93.0},\"branches\":{\"count\":0,\"covered\":0,\"percent\":0.0},\"functions\":{\"count\":10,\"covered\":9,\"percent\":90.0}}}]}'\n",
        )
        .unwrap();
        std::fs::set_permissions(&script0, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(&cfg, cfg_with(&script0, "0.80")).unwrap();
        let before3 = std::fs::read(&cfg).unwrap();
        let out3 = run_bin(
            dir.path(),
            &[
                "--update-baseline",
                "--baseline-keys",
                "min_branch_coverage",
                "--config",
                cfg.to_str().unwrap(),
                "--no-dead-code",
                "--no-function-size",
                dir.path().to_str().unwrap(),
            ],
        );
        assert_eq!(out3.status.code(), Some(2));
        assert!(out3.stdout.is_empty());
        assert_eq!(std::fs::read(&cfg).unwrap(), before3);
        assert_no_tmp_leftovers(dir.path());
    }

    #[test]
    fn i1_root_inline_thresholds_existing_key_replaced_byte_safely() {
        let dir = tempfile::tempdir().unwrap();
        let (script, _) = fake_llvm_cov(dir.path(), "inlex", "93.52", "80.0");
        let raw = format!(
            "thresholds = {{ min_line_coverage = 0.80, max_function_lines = 100 }} # keep inline\n[providers]\ncoverage = {{ enabled = true, command = \"{}\", branch = true }}\n",
            script.display()
        );
        let cfg = dir.path().join("rustmetrics.toml");
        std::fs::write(&cfg, raw.as_bytes()).unwrap();
        assert_check_config_ok(dir.path(), &cfg);

        let out = run_bin(
            dir.path(),
            &[
                "--update-baseline",
                "--config",
                cfg.to_str().unwrap(),
                "--no-dead-code",
                "--no-function-size",
                dir.path().to_str().unwrap(),
            ],
        );
        assert!(
            out.status.success(),
            "stderr={}",
            String::from_utf8_lossy(&out.stderr)
        );
        let after = std::fs::read_to_string(&cfg).unwrap();
        let expected = raw.replacen("min_line_coverage = 0.80", "min_line_coverage = 0.93", 1);
        assert_eq!(after, expected);
        assert!(!after.contains("[thresholds]"));
        assert!(toml::from_str::<toml::Value>(&after).is_ok());
        let parsed: rustmetrics::Config = toml::from_str(&after).unwrap();
        assert_eq!(parsed.thresholds.min_line_coverage, Some(0.93));
        assert_eq!(parsed.thresholds.max_function_lines, Some(100));
        assert_check_config_ok(dir.path(), &cfg);
    }

    #[test]
    fn i1_root_inline_thresholds_missing_key_inserted_inside_braces() {
        let dir = tempfile::tempdir().unwrap();
        let (script, _) = fake_llvm_cov(dir.path(), "inlins", "93.52", "80.0");
        let cfg = dir.path().join("rustmetrics.toml");
        for (table_lit, expected_lit) in [
            (
                "thresholds = { max_function_lines = 100 }",
                "thresholds = { max_function_lines = 100, min_line_coverage = 0.93 }",
            ),
            (
                "thresholds = {}",
                "thresholds = { min_line_coverage = 0.93 }",
            ),
            (
                "thresholds = {   }",
                "thresholds = { min_line_coverage = 0.93 }",
            ),
        ] {
            let raw = format!(
                "{table_lit} # keep inline\r\n[providers]\r\ncoverage = {{ enabled = true, command = \"{}\", branch = true }}\r\n",
                script.display()
            );
            std::fs::write(&cfg, raw.as_bytes()).unwrap();
            assert_check_config_ok(dir.path(), &cfg);

            let out = run_bin(
                dir.path(),
                &[
                    "--update-baseline",
                    "--config",
                    cfg.to_str().unwrap(),
                    "--no-dead-code",
                    "--no-function-size",
                    dir.path().to_str().unwrap(),
                ],
            );
            assert!(
                out.status.success(),
                "stderr={}",
                String::from_utf8_lossy(&out.stderr)
            );
            let after = std::fs::read_to_string(&cfg).unwrap();
            let expected = raw.replacen(table_lit, expected_lit, 1);
            assert_eq!(after, expected);
            assert!(!after.contains("[thresholds]"));
            assert!(toml::from_str::<toml::Value>(&after).is_ok());
            let parsed: rustmetrics::Config = toml::from_str(&after).unwrap();
            assert_eq!(parsed.thresholds.min_line_coverage, Some(0.93));
            assert_eq!(parsed.thresholds.max_function_lines, Some(100));
            assert_check_config_ok(dir.path(), &cfg);
        }
    }

    #[test]
    fn i1_root_dotted_thresholds_missing_and_existing_keys_are_safe() {
        let dir = tempfile::tempdir().unwrap();
        let (script, _) = fake_llvm_cov(dir.path(), "dotted", "93.52", "80.0");
        let cfg = dir.path().join("rustmetrics.toml");

        // Missing key -> insert sibling dotted line (no [thresholds] header).
        let raw_missing = format!(
            "thresholds.max_function_lines = 120\nthresholds.max_dead_code_items = 5\n\n[providers]\ncoverage = {{ enabled = true, command = \"{}\", branch = true }}\n",
            script.display()
        );
        std::fs::write(&cfg, raw_missing.as_bytes()).unwrap();
        assert_check_config_ok(dir.path(), &cfg);
        let out = run_bin(
            dir.path(),
            &[
                "--update-baseline",
                "--config",
                cfg.to_str().unwrap(),
                "--no-dead-code",
                "--no-function-size",
                dir.path().to_str().unwrap(),
            ],
        );
        assert!(
            out.status.success(),
            "stderr={}",
            String::from_utf8_lossy(&out.stderr)
        );
        let after = std::fs::read_to_string(&cfg).unwrap();
        let expected = raw_missing.replacen(
            "thresholds.max_dead_code_items = 5\n",
            "thresholds.max_dead_code_items = 5\nthresholds.min_line_coverage = 0.93\n",
            1,
        );
        assert_eq!(after, expected);
        assert!(!after.contains("[thresholds]"));
        let parsed: rustmetrics::Config = toml::from_str(&after).unwrap();
        assert_eq!(parsed.thresholds.min_line_coverage, Some(0.93));
        assert_eq!(parsed.thresholds.max_function_lines, Some(120));
        assert_check_config_ok(dir.path(), &cfg);

        // Existing target key at root dotted (no [thresholds] section).
        let raw_existing = format!(
            "thresholds.min_line_coverage = 0.80 # dotted floor\nthresholds.max_function_lines = 120\n\n[providers]\ncoverage = {{ enabled = true, command = \"{}\", branch = true }}\n",
            script.display()
        );
        std::fs::write(&cfg, raw_existing.as_bytes()).unwrap();
        let out2 = run_bin(
            dir.path(),
            &[
                "--update-baseline",
                "--config",
                cfg.to_str().unwrap(),
                "--no-dead-code",
                "--no-function-size",
                dir.path().to_str().unwrap(),
            ],
        );
        assert!(out2.status.success());
        assert_eq!(
            std::fs::read_to_string(&cfg).unwrap(),
            raw_existing.replacen("min_line_coverage = 0.80", "min_line_coverage = 0.93", 1)
        );
        assert_check_config_ok(dir.path(), &cfg);
    }

    #[test]
    fn i1_non_numeric_inline_or_dotted_value_refuses_and_never_writes() {
        let src = "thresholds = { min_line_coverage = \"high\" }\n";
        assert!(
            rustmetrics::config_lines::set_threshold_number(src, "min_line_coverage", "0.90")
                .is_err()
        );
        assert_eq!(src, "thresholds = { min_line_coverage = \"high\" }\n");

        // Coexistence trap (root dotted + [thresholds] section) is invalid TOML already;
        // any output produced by set_threshold_number must parse as valid TOML.
        for fixture in [
            "[thresholds]\nmax_function_lines = 100\n",
            "thresholds.max_function_lines = 100\n",
            "thresholds = { max_function_lines = 100 }\n",
            "thresholds = {}\n",
            "strict_config = true\n",
        ] {
            let (out, _) = rustmetrics::config_lines::set_threshold_number(
                fixture,
                "min_line_coverage",
                "0.93",
            )
            .unwrap();
            assert!(
                toml::from_str::<toml::Value>(&out).is_ok(),
                "valid TOML: {out}"
            );
            let cfg: rustmetrics::Config = toml::from_str(&out).unwrap();
            assert_eq!(cfg.thresholds.min_line_coverage, Some(0.93));
        }
    }

    #[test]
    fn cwd_fallback_refused_and_crate_root_and_explicit_config_paths() {
        let dir = tempfile::tempdir().unwrap();
        let crate_dir = dir.path().join("crate");
        let cwd_dir = dir.path().join("cwd");
        std::fs::create_dir_all(&crate_dir).unwrap();
        std::fs::create_dir_all(&cwd_dir).unwrap();
        let (script, marker) = fake_llvm_cov(dir.path(), "cwd", "93.52", "80.0");

        // Case 1: crate_root has NO config, CWD has config -> refuse, neither file created/edited.
        let cwd_cfg = cwd_dir.join("rustmetrics.toml");
        std::fs::write(&cwd_cfg, cfg_with(&script, "0.80")).unwrap();
        let cwd_before = std::fs::read(&cwd_cfg).unwrap();
        let out = run_bin(
            &cwd_dir,
            &[
                "--update-baseline",
                "--no-dead-code",
                "--no-function-size",
                crate_dir.to_str().unwrap(),
            ],
        );
        assert_eq!(out.status.code(), Some(2));
        assert_eq!(std::fs::read(&cwd_cfg).unwrap(), cwd_before);
        assert!(!crate_dir.join("rustmetrics.toml").exists());
        assert!(!marker.exists(), "refuse before running providers");

        // Case 2: running from a subdirectory CWD with crate_root = parent updates crate_root config.
        let sub = crate_dir.join("src");
        std::fs::create_dir_all(&sub).unwrap();
        let crate_cfg = crate_dir.join("rustmetrics.toml");
        std::fs::write(&crate_cfg, cfg_with(&script, "0.80")).unwrap();
        let cwd_cfg2 = sub.join("rustmetrics.toml");
        std::fs::write(&cwd_cfg2, cfg_with(&script, "0.50")).unwrap();
        let cwd_before2 = std::fs::read(&cwd_cfg2).unwrap();
        let out2 = run_bin(
            &sub,
            &[
                "--update-baseline",
                "--no-dead-code",
                "--no-function-size",
                "..",
            ],
        );
        assert!(
            out2.status.success(),
            "{}",
            String::from_utf8_lossy(&out2.stderr)
        );
        assert!(std::fs::read_to_string(&crate_cfg)
            .unwrap()
            .contains("min_line_coverage = 0.93"));
        assert_eq!(
            std::fs::read(&cwd_cfg2).unwrap(),
            cwd_before2,
            "subdirectory CWD config untouched"
        );

        // Case 3: explicit --config outside crate root allowed.
        let outside = dir.path().join("outside.toml");
        std::fs::write(&outside, cfg_with(&script, "0.80")).unwrap();
        let out3 = run_bin(
            &sub,
            &[
                "--update-baseline",
                "--config",
                outside.to_str().unwrap(),
                "--no-dead-code",
                "--no-function-size",
                crate_dir.to_str().unwrap(),
            ],
        );
        assert!(out3.status.success());
        assert!(std::fs::read_to_string(&outside)
            .unwrap()
            .contains("min_line_coverage = 0.93"));

        // Case 4: .rustmetrics.toml wins over rustmetrics.toml inside crate_root.
        let dot_cfg = crate_dir.join(".rustmetrics.toml");
        std::fs::write(&dot_cfg, cfg_with(&script, "0.80")).unwrap();
        let plain_before = std::fs::read(&crate_cfg).unwrap();
        let out4 = run_bin(
            &crate_dir,
            &[
                "--update-baseline",
                "--no-dead-code",
                "--no-function-size",
                ".",
            ],
        );
        assert!(out4.status.success());
        assert!(std::fs::read_to_string(&dot_cfg)
            .unwrap()
            .contains("min_line_coverage = 0.93"));
        assert_eq!(std::fs::read(&crate_cfg).unwrap(), plain_before);
    }

    #[test]
    fn n2_update_baseline_honors_strict_config_false_for_unknown_keys() {
        let dir = tempfile::tempdir().unwrap();
        let (script, marker) = fake_llvm_cov(dir.path(), "n2", "93.52", "80.0");
        let raw = format!("{}\n[extra_unknown]\nx = 1\n", cfg_with(&script, "0.80"));
        let cfg = dir.path().join("rustmetrics.toml");
        std::fs::write(&cfg, &raw).unwrap();

        // Default strict mode still refuses unknown keys (exit 2, bytes untouched).
        let strict_out = run_bin(
            dir.path(),
            &[
                "--update-baseline",
                "--config",
                cfg.to_str().unwrap(),
                "--no-dead-code",
                "--no-function-size",
                dir.path().to_str().unwrap(),
            ],
        );
        assert_eq!(strict_out.status.code(), Some(2));
        assert_eq!(std::fs::read(&cfg).unwrap(), raw.as_bytes());
        let _ = std::fs::remove_file(&marker);

        // Explicit --strict-config=false allows unknown keys and must reach + pass post-write check.
        let relaxed_out = run_bin(
            dir.path(),
            &[
                "--update-baseline",
                "--strict-config=false",
                "--config",
                cfg.to_str().unwrap(),
                "--no-dead-code",
                "--no-function-size",
                dir.path().to_str().unwrap(),
            ],
        );
        assert!(
            relaxed_out.status.success(),
            "stdout={} stderr={}",
            String::from_utf8_lossy(&relaxed_out.stdout),
            String::from_utf8_lossy(&relaxed_out.stderr)
        );
        let after = std::fs::read_to_string(&cfg).unwrap();
        assert!(after.contains("min_line_coverage = 0.93"), "{after}");
        assert!(after.contains("[extra_unknown]\nx = 1"), "{after}");
        assert_no_tmp_leftovers(dir.path());
    }

    #[test]
    fn update_baseline_skips_toml_diff_base_and_diff_gate_unless_pinning_diff() {
        let dir = tempfile::tempdir().unwrap();
        let (script, marker) = fake_llvm_cov(dir.path(), "nodiff", "93.52", "80.0");
        let raw = format!(
            "diff_base = \"nonexistent-ref-in-non-git-dir\"\n{}min_diff_coverage = 0.80\n",
            cfg_with(&script, "0.80")
        );
        let cfg = dir.path().join("rustmetrics.toml");
        std::fs::write(&cfg, &raw).unwrap();

        // Default baseline update pins only min_line_coverage: must not run diff preflight
        // or diff coverage even in a non-git directory with diff_base + min_diff_coverage set.
        let out = run_bin(
            dir.path(),
            &[
                "--update-baseline",
                "--config",
                cfg.to_str().unwrap(),
                "--no-dead-code",
                "--no-function-size",
                "--no-unused-deps",
                dir.path().to_str().unwrap(),
            ],
        );
        assert!(
            out.status.success(),
            "stdout={} stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let after = std::fs::read_to_string(&cfg).unwrap();
        assert!(after.contains("min_line_coverage = 0.93"), "{after}");
        assert!(
            after.contains("diff_base = \"nonexistent-ref-in-non-git-dir\""),
            "{after}"
        );
        assert!(after.contains("min_diff_coverage = 0.80"), "{after}");

        // Explicitly pinning min_diff_coverage still requires a working diff measurement.
        let out_diff = run_bin(
            dir.path(),
            &[
                "--update-baseline",
                "--baseline-keys",
                "min_diff_coverage",
                "--config",
                cfg.to_str().unwrap(),
                "--no-dead-code",
                "--no-function-size",
                "--no-unused-deps",
                dir.path().to_str().unwrap(),
            ],
        );
        assert_eq!(out_diff.status.code(), Some(3));
        assert!(
            String::from_utf8_lossy(&out_diff.stderr).contains("nonexistent-ref-in-non-git-dir"),
            "stderr={}",
            String::from_utf8_lossy(&out_diff.stderr)
        );
        let _ = std::fs::remove_file(&marker);
        assert_no_tmp_leftovers(dir.path());
    }
}
