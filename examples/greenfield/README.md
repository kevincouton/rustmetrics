# greenfield

A new Rust library starting with strict gates from day one (`min_line_coverage = 0.90`, `max_function_lines = 60`, `max_dead_code_items = 0`).

Run from repository root after building `rustmetrics`:

```bash
cargo build
target/debug/rustmetrics examples/greenfield
```

`examples/run-all.sh` runs this gate and verifies exit code `0` and an empty `threshold_violations` list in JSON output. The `[workspace]` table in `Cargo.toml` isolates this crate from the outer `rustmetrics` workspace.
