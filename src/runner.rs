use crate::cli::Args;
use crate::config::{Config, DiffMode, ExitCodeMode};
use crate::diff::{DiffOptions, LineHitMap};
use crate::errors::{ExitError, DIFF_REMEDIATION, TIMEOUT_REMEDIATION};
use crate::model::{display_path, DiffCoverage, Report, ReportMeta, ThresholdViolation, TimingsMs};
use crate::partial;
use crate::providers::exec::CargoOptions;
use crate::providers::{
    coverage::CoverageProvider, dead_code::DeadCodeProvider, function_size::FunctionSizeProvider,
    unused_deps::UnusedDepsProvider, MetricError, MetricProvider, ProviderOutput,
};
use anyhow::Result;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Instant;

pub(crate) const SUMMARY_ONLY_DIFF_MSG: &str = "diff coverage requires per-line segments, but --coverage-report (or live coverage) has summary-only JSON with no non-empty files[].segments; regenerate full JSON with `cargo llvm-cov --json` WITHOUT `--summary-only` and pass it to --coverage-report";
pub(crate) const SUMMARY_ONLY_DIFF_REMEDIATION: &str = "regenerate the artifact on the same checkout with `cargo llvm-cov --json` (omit `--summary-only`) and pass that file to --coverage-report";

#[derive(Default)]
struct CoveragePassState {
    line_hits: Option<LineHitMap>,
    failed: bool,
}

pub struct Runner {
    pub providers: Vec<Arc<dyn MetricProvider>>,
    config: Config,
    crate_root: PathBuf,
    format: String,
    diff_base_override: Option<String>,
    coverage_report: Option<PathBuf>,
    coverage_invocations: Arc<AtomicU32>,
    exit_mode: ExitCodeMode,
    diff_options: DiffOptions,
    file_filter: Option<String>,
    include_meta: bool,
    include_timings: bool,
    full_args: Args,
}

impl Runner {
    pub fn new(config: Config, args: Args) -> Self {
        let full_args = args.clone();
        let exit_mode = args.exit_code_mode.unwrap_or(config.exit_codes.mode);
        let mut config = config;
        if args.partial_on_error {
            config.runner.partial_on_error = true;
        }
        if args.parallel_providers {
            config.runner.parallel_providers = true;
        }
        let cargo = CargoOptions::from_config_and_cli(&config.cargo, args.offline, args.frozen);
        let coverage_invocations = Arc::new(AtomicU32::new(0));
        let providers = build_providers(&config, &args, &cargo, &coverage_invocations);
        let diff_options = diff_options_for(&config, &args, cargo);
        Self {
            providers,
            config,
            crate_root: args.crate_root,
            format: args.format,
            diff_base_override: args.diff_base,
            coverage_report: args.coverage_report,
            coverage_invocations,
            exit_mode,
            diff_options,
            file_filter: args.file_filter,
            include_meta: args.meta || args.timings,
            include_timings: args.timings,
            full_args,
        }
    }

    pub fn format(&self) -> &str {
        &self.format
    }

    pub fn run(&self) -> Result<Report> {
        if crate::workspace::is_workspace_run(&self.full_args) {
            return crate::workspace::run_workspace(
                &self.config,
                &self.full_args,
                Arc::clone(&self.coverage_invocations),
            );
        }
        self.preflight_diff_base()?;
        let mut report = Report::new(self.crate_root.clone());
        self.init_meta(&mut report);
        let mut unevaluated = BTreeSet::new();
        let mut cov_state = CoveragePassState::default();
        let wall_started = Instant::now();
        self.collect_providers(&mut report, &mut unevaluated, &mut cov_state)?;
        let provider_wall_ms = wall_started.elapsed().as_millis();
        normalize_report_paths(&mut report);
        self.apply_file_filter(&mut report);
        let extra = self.attach_diff_coverage(&mut report, &mut unevaluated, &cov_state)?;
        if let Some(meta) = report.meta.as_mut() {
            let count = self
                .coverage_invocations
                .load(Ordering::Relaxed)
                .saturating_add(extra);
            meta.coverage_invocations = Some(count);
        }
        apply_thresholds(&mut report, &self.config, &unevaluated);
        self.emit_timing_summary(&report, provider_wall_ms);
        Ok(report)
    }

    fn init_meta(&self, report: &mut Report) {
        if !self.include_meta {
            return;
        }
        report.meta = Some(ReportMeta {
            rustmetrics_version: env!("CARGO_PKG_VERSION").to_string(),
            // Compile-time env only: never spawns `git` per run or in non-git dirs.
            git_commit: option_env!("RUSTMETRICS_GIT_COMMIT").map(str::to_string),
            timings_ms: self.include_timings.then(TimingsMs::default),
            truncated: false,
            coverage_invocations: None,
        });
    }

    fn collect_providers(
        &self,
        report: &mut Report,
        unevaluated: &mut BTreeSet<String>,
        cov_state: &mut CoveragePassState,
    ) -> Result<()> {
        if !self.config.runner.parallel_providers {
            for provider in &self.providers {
                let started = Instant::now();
                let collected = provider.collect(&self.crate_root);
                self.record_timing(report, provider.name(), started.elapsed().as_millis());
                self.apply_provider_result(
                    provider.name(),
                    collected,
                    report,
                    unevaluated,
                    cov_state,
                )?;
            }
            return Ok(());
        }

        // All scoped workers are joined BEFORE any result is folded into `report`, so
        // an error can never drop scoped handles or reorder `errors`/`violations`.
        let outcomes = self.collect_providers_parallel();
        for (name, elapsed_ms, collected) in outcomes {
            self.record_timing(report, name, elapsed_ms);
            self.apply_provider_result(name, collected, report, unevaluated, cov_state)?;
        }
        Ok(())
    }

    fn collect_providers_parallel(&self) -> Vec<ProviderOutcome> {
        std::thread::scope(|scope| {
            let handles: Vec<_> = self
                .providers
                .iter()
                .map(|provider| {
                    let root = self.crate_root.as_path();
                    scope.spawn(move || {
                        let started = Instant::now();
                        let name = provider.name();
                        let collected =
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                provider.collect(root)
                            }))
                            .unwrap_or_else(|_| Err(provider_panicked_error(name)));
                        (name, started.elapsed().as_millis(), collected)
                    })
                })
                .collect();
            handles
                .into_iter()
                .zip(self.providers.iter())
                .map(|(handle, provider)| {
                    handle.join().unwrap_or_else(|_| {
                        (
                            provider.name(),
                            0,
                            Err(provider_panicked_error(provider.name())),
                        )
                    })
                })
                .collect()
        })
    }

    fn apply_provider_result(
        &self,
        provider_name: &str,
        collected: Result<ProviderOutput, MetricError>,
        report: &mut Report,
        unevaluated: &mut BTreeSet<String>,
        cov_state: &mut CoveragePassState,
    ) -> Result<()> {
        match collected {
            Ok(output) => absorb_output(report, output, cov_state),
            Err(e) if !self.config.runner.partial_on_error => {
                return Err(self.fail_fast_error(provider_name, &e).into());
            }
            Err(e) => {
                let mut info = partial::from_metric_error(provider_name, &e, &self.config);
                if provider_name == "coverage" {
                    cov_state.failed = true;
                    if self.want_diff() {
                        extend_unique(
                            &mut info.affected_thresholds,
                            partial::diff_affected_thresholds(&self.config),
                        );
                    }
                }
                unevaluated.extend(info.affected_thresholds.iter().cloned());
                report.errors.push(info);
            }
        }
        Ok(())
    }

    fn emit_timing_summary(&self, report: &Report, provider_wall_ms: u128) {
        if !self.include_timings || self.diff_options.quiet {
            return;
        }
        let mut parts = Vec::new();
        if let Some(timings) = report.meta.as_ref().and_then(|m| m.timings_ms.as_ref()) {
            for (label, value) in [
                ("coverage", timings.coverage),
                ("dead_code", timings.dead_code),
                ("function_size", timings.function_size),
                ("unused_deps", timings.unused_deps),
                ("diff_coverage", timings.diff_coverage),
            ] {
                if let Some(ms) = value {
                    parts.push(format!("{label}={:.3}s", ms as f64 / 1000.0));
                }
            }
        }
        let mode = if self.config.runner.parallel_providers {
            "parallel"
        } else {
            "sequential"
        };
        eprintln!(
            "timing: {} ({mode} wall={:.3}s)",
            parts.join(" "),
            provider_wall_ms as f64 / 1000.0
        );
    }

    fn record_timing(&self, report: &mut Report, provider_name: &str, elapsed_ms: u128) {
        if !self.include_timings {
            return;
        }
        let Some(timings) = report.meta.as_mut().and_then(|m| m.timings_ms.as_mut()) else {
            return;
        };
        let ms = u64::try_from(elapsed_ms).unwrap_or(u64::MAX);
        match partial::canonical_provider_name(provider_name) {
            "coverage" => timings.coverage = Some(ms),
            "dead_code" => timings.dead_code = Some(ms),
            "function_size" => timings.function_size = Some(ms),
            "unused_deps" => timings.unused_deps = Some(ms),
            _ => {}
        }
    }

    fn record_diff_timing(&self, report: &mut Report, elapsed_ms: u128) {
        if !self.include_timings {
            return;
        }
        if let Some(timings) = report.meta.as_mut().and_then(|m| m.timings_ms.as_mut()) {
            timings.diff_coverage = Some(u64::try_from(elapsed_ms).unwrap_or(u64::MAX));
        }
    }

    /// Display-only filter on `file_coverage`; aggregate `coverage` and gates are untouched.
    fn apply_file_filter(&self, report: &mut Report) {
        if let Some(pattern) = &self.file_filter {
            report.file_coverage.retain(|fc| {
                let rel = fc.file.to_string_lossy().replace('\\', "/");
                glob_match(pattern, &rel)
            });
        }
        report.file_coverage.sort_by(|a, b| a.file.cmp(&b.file));
    }

    fn fail_fast_error(&self, provider_name: &str, e: &MetricError) -> ExitError {
        provider_fail_fast_exit(provider_name, e, self.exit_mode)
    }

    fn want_diff(&self) -> bool {
        self.diff_base_override.is_some()
            || self.config.diff_base.is_some()
            || self.config.thresholds.min_diff_coverage.is_some()
    }

    /// Validate diff base ref (and merge-base with `HEAD` in merge-base mode) BEFORE
    /// running providers or spawning live coverage. Placed inside `Runner::run` so
    /// early-exit paths in `lib.rs` never trigger git (`--update-baseline` clears diff
    /// config before `Runner::new` unless pinning `min_diff_coverage`). Never routed
    /// through partial-on-error so bad refs are never swallowed by fail-open.
    fn preflight_diff_base(&self) -> Result<()> {
        if !self.want_diff() {
            return Ok(());
        }
        let base = crate::diff::resolve_base_ref(&self.crate_root, self.configured_diff_base());
        crate::diff::preflight_diff_base(&self.crate_root, &base, self.diff_options.diff_mode)
            .map(|_| ())
            .map_err(|e| diff_error_exit(&e, self.exit_mode).into())
    }

    fn shared_line_hits(
        &self,
        cov_state: &CoveragePassState,
    ) -> Result<Option<LineHitMap>, MetricError> {
        if let Some(hits) = &cov_state.line_hits {
            return Ok(Some(hits.clone()));
        }
        match &self.coverage_report {
            Some(path) => CoverageProvider::line_hits_from_report(path, &self.crate_root),
            None => Ok(None),
        }
    }

    /// Returns how many standalone diff LCOV passes were spawned (0 on single-pass sharing).
    fn attach_diff_coverage(
        &self,
        report: &mut Report,
        unevaluated: &mut BTreeSet<String>,
        cov_state: &CoveragePassState,
    ) -> Result<u32> {
        if !self.want_diff() || cov_state.failed {
            // Coverage failure in partial mode already unevaluates diff gates on its own error.
            return Ok(0);
        }
        let started = Instant::now();
        let shared_hits = match self.shared_line_hits(cov_state) {
            Ok(hits) => hits,
            Err(e) => {
                self.record_diff_timing(report, started.elapsed().as_millis());
                return self.handle_diff_outcome(
                    Err(anyhow::Error::new(e)),
                    0,
                    report,
                    unevaluated,
                );
            }
        };
        if let Some(hits) = shared_hits {
            let collected = crate::diff::collect_from_line_hits(
                &self.crate_root,
                &crate::diff::resolve_base_ref(&self.crate_root, self.configured_diff_base()),
                &hits,
                &self.diff_options,
            );
            self.record_diff_timing(report, started.elapsed().as_millis());
            return self.handle_diff_outcome(collected, 0, report, unevaluated);
        }
        if self.coverage_report.is_some() {
            self.record_diff_timing(report, started.elapsed().as_millis());
            return self.summary_only_diff_error(report, unevaluated);
        }
        // Fallback: coverage disabled (`--no-coverage`) or live custom command emitted no segments.
        let base = crate::diff::resolve_base_ref(&self.crate_root, self.configured_diff_base());
        let collected =
            crate::diff::collect_with_options(&self.crate_root, &base, &self.diff_options);
        self.record_diff_timing(report, started.elapsed().as_millis());
        let spawned = if collected.is_ok() || err_spawned_lcov(&collected) {
            1
        } else {
            0
        };
        self.handle_diff_outcome(collected, spawned, report, unevaluated)
    }

    fn configured_diff_base(&self) -> Option<&str> {
        self.diff_base_override
            .as_deref()
            .or(self.config.diff_base.as_deref())
    }

    fn summary_only_diff_error(
        &self,
        report: &mut Report,
        unevaluated: &mut BTreeSet<String>,
    ) -> Result<u32> {
        if !self.config.runner.partial_on_error {
            return Err(
                ExitError::tool(SUMMARY_ONLY_DIFF_MSG, SUMMARY_ONLY_DIFF_REMEDIATION)
                    .with_mode(self.exit_mode)
                    .into(),
            );
        }
        let mut info = partial::from_diff_error(SUMMARY_ONLY_DIFF_MSG, &self.config);
        info.kind = partial::KIND_PARSE_FAILED.to_string();
        info.remediation = SUMMARY_ONLY_DIFF_REMEDIATION.to_string();
        unevaluated.extend(info.affected_thresholds.iter().cloned());
        report.errors.push(info);
        Ok(0)
    }

    fn handle_diff_outcome(
        &self,
        collected: Result<DiffCoverage>,
        spawned: u32,
        report: &mut Report,
        unevaluated: &mut BTreeSet<String>,
    ) -> Result<u32> {
        match collected {
            Ok(dc) => {
                report.diff_coverage = Some(dc);
                Ok(spawned)
            }
            Err(e) if !self.config.runner.partial_on_error => {
                Err(diff_error_exit(&e, self.exit_mode).into())
            }
            Err(e) => {
                let mut info = partial::from_diff_error(&format!("{e:#}"), &self.config);
                if is_timeout_chain(&e) {
                    info.kind = partial::KIND_TIMEOUT.to_string();
                    info.remediation = TIMEOUT_REMEDIATION.to_string();
                }
                unevaluated.extend(info.affected_thresholds.iter().cloned());
                report.errors.push(info);
                Ok(spawned)
            }
        }
    }
}

pub(crate) fn provider_fail_fast_exit(
    provider_name: &str,
    e: &MetricError,
    mode: ExitCodeMode,
) -> ExitError {
    if matches!(e, MetricError::Timeout { .. }) {
        ExitError::timeout(
            format!("provider {provider_name} timed out: {}", e.summary()),
            TIMEOUT_REMEDIATION,
        )
        .with_mode(mode)
    } else {
        let key = partial::canonical_provider_name(provider_name);
        ExitError::tool(
            format!("provider {provider_name} failed: {}", e.summary()),
            &e.remediation(key),
        )
        .with_mode(mode)
    }
}

type ProviderOutcome = (&'static str, u128, Result<ProviderOutput, MetricError>);

fn provider_panicked_error(provider_name: &str) -> MetricError {
    MetricError::CommandFailed {
        command: format!("provider {provider_name} worker thread"),
        source: std::io::Error::other("provider thread panicked"),
    }
}

pub(crate) fn err_spawned_lcov(res: &Result<DiffCoverage>) -> bool {
    res.as_ref().err().is_some_and(|e| {
        e.chain().any(|c| {
            matches!(
                c.downcast_ref::<MetricError>(),
                Some(
                    MetricError::Timeout { .. }
                        | MetricError::CommandFailed { .. }
                        | MetricError::CommandExit { .. }
                        | MetricError::ToolNotFound { .. }
                )
            )
        })
    })
}

fn extend_unique(target: &mut Vec<String>, items: Vec<String>) {
    for item in items {
        if !target.contains(&item) {
            target.push(item);
        }
    }
}

fn build_providers(
    config: &Config,
    args: &Args,
    cargo: &CargoOptions,
    cov_counter: &Arc<AtomicU32>,
) -> Vec<Arc<dyn MetricProvider>> {
    let mut providers: Vec<Arc<dyn MetricProvider>> = Vec::new();
    let is_agent = matches!(
        args.format.trim().to_ascii_lowercase().as_str(),
        "agent" | "llm"
    );
    let cov = &config.providers.coverage;
    let uncovered_lines = args.uncovered_lines || cov.uncovered_lines || is_agent;
    let per_file = args.per_file_coverage || cov.per_file || uncovered_lines || is_agent;
    let quiet = args.quiet;
    let timeout_for = |configured: u64| args.timeout.unwrap_or(configured);

    if cov.enabled && !args.no_coverage {
        providers.push(Arc::new(
            CoverageProvider::with_branch(cov.command.clone(), cov.branch)
                .with_command_argv(cov.command_argv.clone())
                .with_extra_args(cov.extra_args.clone())
                .with_timeout_secs(timeout_for(cov.timeout_secs))
                .with_cargo_options(cargo.clone())
                .with_per_file(per_file, uncovered_lines)
                .with_quiet(quiet)
                .with_jobs(args.jobs)
                .with_report_path(args.coverage_report.clone())
                .with_keep_artifacts(args.keep_coverage_artifacts)
                .with_invocation_counter(Arc::clone(cov_counter)),
        ));
    }

    let dc = &config.providers.dead_code;
    if dc.enabled && !args.no_dead_code {
        providers.push(Arc::new(
            DeadCodeProvider::new(dc.rustflags.clone())
                .with_command_argv(dc.command_argv.clone())
                .with_extra_args(dc.extra_args.clone())
                .with_timeout_secs(timeout_for(dc.timeout_secs))
                .with_cargo_options(cargo.clone())
                .with_quiet(quiet)
                .with_jobs(args.jobs),
        ));
    }

    if config.providers.function_size.enabled && !args.no_function_size {
        providers.push(Arc::new(FunctionSizeProvider::new().with_quiet(quiet)));
    }

    let ud = &config.providers.unused_deps;
    if (ud.enabled || args.unused_deps) && !args.no_unused_deps {
        providers.push(Arc::new(
            UnusedDepsProvider::new(ud.command.clone())
                .with_command_argv(ud.command_argv.clone())
                .with_extra_args(ud.extra_args.clone())
                .with_timeout_secs(timeout_for(ud.timeout_secs))
                .with_cargo_options(cargo.clone())
                .with_quiet(quiet)
                .with_jobs(args.jobs),
        ));
    }
    providers
}

pub(crate) fn diff_options_for(config: &Config, args: &Args, cargo: CargoOptions) -> DiffOptions {
    let cov = &config.providers.coverage;
    DiffOptions {
        coverage_command: cov.command.clone(),
        command_argv: cov.command_argv.clone(),
        extra_args: cov.extra_args.clone(),
        timeout_secs: args.timeout.unwrap_or(cov.timeout_secs),
        cargo,
        quiet: args.quiet,
        diff_mode: if args.diff_merge_base {
            DiffMode::MergeBase
        } else {
            args.diff_mode.unwrap_or(config.diff_mode)
        },
        include_untracked: args.include_untracked || config.include_untracked,
        jobs: args.jobs,
    }
}

pub(crate) fn is_timeout_chain(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        matches!(
            cause.downcast_ref::<MetricError>(),
            Some(MetricError::Timeout { .. })
        )
    })
}

pub(crate) fn diff_error_exit(err: &anyhow::Error, mode: ExitCodeMode) -> ExitError {
    if is_timeout_chain(err) {
        ExitError::timeout(
            format!("diff coverage timed out: {err:#}"),
            TIMEOUT_REMEDIATION,
        )
        .with_mode(mode)
    } else {
        ExitError::tool(format!("{err:#}"), DIFF_REMEDIATION).with_mode(mode)
    }
}

fn relative_posix_buf(path: &Path, crate_root: &Path) -> PathBuf {
    PathBuf::from(display_path(path, crate_root))
}

/// Relativize all report path fields and apply deterministic tie-break ordering
/// so default JSON bytes never depend on host checkout prefix or walk order.
pub(crate) fn normalize_report_paths(report: &mut Report) {
    let root = report.crate_root.clone();
    for item in &mut report.dead_code {
        item.file = relative_posix_buf(&item.file, &root);
    }
    for f in &mut report.function_sizes {
        f.file = relative_posix_buf(&f.file, &root);
    }
    for fc in &mut report.file_coverage {
        fc.file = relative_posix_buf(&fc.file, &root);
    }
    for v in &mut report.threshold_violations {
        if let Some(file) = &v.file {
            v.file = Some(relative_posix_buf(file, &root));
        }
    }
    for dep in &mut report.unused_deps {
        dep.manifest_path = relative_posix_buf(&dep.manifest_path, &root);
    }

    report.dead_code.sort_by(|a, b| {
        (&a.file, a.line, &a.name, a.column).cmp(&(&b.file, b.line, &b.name, b.column))
    });
    report
        .function_sizes
        .sort_by(|a, b| (&a.file, a.line_start, &a.name).cmp(&(&b.file, b.line_start, &b.name)));
    report.unused_deps.sort_by(|a, b| {
        (&a.manifest_path, &a.name, &a.package_name).cmp(&(
            &b.manifest_path,
            &b.name,
            &b.package_name,
        ))
    });
}

fn absorb_output(report: &mut Report, output: ProviderOutput, cov_state: &mut CoveragePassState) {
    match output {
        ProviderOutput::Coverage(summary) => report.coverage = Some(summary),
        ProviderOutput::CoverageWithFiles(summary, files) => {
            report.coverage = Some(summary);
            report.file_coverage = files;
        }
        ProviderOutput::CoverageDetailed {
            summary,
            files,
            line_hits,
        } => {
            report.coverage = Some(summary);
            if let Some(files) = files {
                report.file_coverage = files;
            }
            cov_state.line_hits = line_hits;
        }
        ProviderOutput::DeadCode(items) => report.dead_code.extend(items),
        ProviderOutput::FunctionSizes(metrics) => report.function_sizes.extend(metrics),
        ProviderOutput::UnusedDeps(items) => report.unused_deps.extend(items),
    }
}

fn apply_thresholds(report: &mut Report, config: &Config, unevaluated: &BTreeSet<String>) {
    let thresholds = partial::thresholds_excluding(config, unevaluated);
    let violations = collect_threshold_violations(
        report.coverage.as_ref(),
        &report.function_sizes,
        report.dead_code.len(),
        report.diff_coverage.as_ref(),
        report.unused_deps.len(),
        &thresholds,
    );
    report.threshold_violations.extend(violations);
}

/// Evaluate all configured (already unevaluated-filtered) thresholds on a metric snapshot.
pub(crate) fn collect_threshold_violations(
    coverage: Option<&crate::model::CoverageSummary>,
    functions: &[crate::model::FunctionMetric],
    dead_count: usize,
    diff_coverage: Option<&DiffCoverage>,
    unused_count: usize,
    t: &crate::config::Thresholds,
) -> Vec<ThresholdViolation> {
    let mut violations = Vec::new();
    collect_coverage_violations(coverage, t, &mut violations);
    collect_function_violations(functions, t, &mut violations);
    collect_dead_code_violation(dead_count, t.max_dead_code_items, &mut violations);
    collect_diff_violation(diff_coverage, t.min_diff_coverage, &mut violations);
    collect_unused_deps_violation(unused_count, t.max_unused_deps, &mut violations);
    violations
}

fn push_violation(
    out: &mut Vec<ThresholdViolation>,
    threshold: &str,
    actual: f64,
    limit: f64,
    detail: String,
    loc: Option<(std::path::PathBuf, usize)>,
) {
    let (file, line) = match loc {
        Some((f, l)) => (Some(f), Some(l)),
        None => (None, None),
    };
    out.push(ThresholdViolation {
        threshold: threshold.to_string(),
        actual,
        limit,
        detail,
        file,
        line,
        member: None,
    });
}

fn collect_min_rate(
    out: &mut Vec<ThresholdViolation>,
    key: &str,
    rate: Option<f64>,
    min: Option<f64>,
    label: &str,
) {
    let Some(min) = min else {
        return;
    };
    match rate {
        Some(rate) if rate < min => {
            push_violation(
                out,
                key,
                rate,
                min,
                format!("{label} {}% is below {}%", rate * 100.0, min * 100.0),
                None,
            );
        }
        Some(_) => {}
        None => {
            push_violation(
                out,
                key,
                0.0,
                min,
                format!(
                    "{label} metric is unavailable in the coverage report (gate requires >= {}%); failing closed instead of passing an unmeasured gate (unset {key} in rustmetrics.toml to opt out)",
                    min * 100.0
                ),
                None,
            );
        }
    }
}

fn collect_coverage_violations(
    coverage: Option<&crate::model::CoverageSummary>,
    t: &crate::config::Thresholds,
    out: &mut Vec<ThresholdViolation>,
) {
    let Some(coverage) = coverage else {
        return;
    };
    collect_min_rate(
        out,
        "min_line_coverage",
        Some(coverage.line_rate),
        t.min_line_coverage,
        "line coverage",
    );
    collect_min_rate(
        out,
        "min_branch_coverage",
        coverage.branch_rate,
        t.min_branch_coverage,
        "branch coverage",
    );
    collect_min_rate(
        out,
        "min_function_coverage",
        coverage.function_rate,
        t.min_function_coverage,
        "function coverage",
    );
}

fn collect_function_violations(
    functions: &[crate::model::FunctionMetric],
    t: &crate::config::Thresholds,
    out: &mut Vec<ThresholdViolation>,
) {
    for func in functions {
        let loc = || Some((func.file.clone(), func.line_start));
        if let Some(max) = t.max_function_lines {
            if func.line_count > max {
                let detail = format!("{} has {} lines", func.name, func.line_count);
                push_violation(
                    out,
                    "max_function_lines",
                    func.line_count as f64,
                    max as f64,
                    detail,
                    loc(),
                );
            }
        }
        if let Some(max) = t.max_function_statements {
            if func.statement_count > max {
                let detail = format!("{} has {} statements", func.name, func.statement_count);
                push_violation(
                    out,
                    "max_function_statements",
                    func.statement_count as f64,
                    max as f64,
                    detail,
                    loc(),
                );
            }
        }
    }
}

/// Glob matcher over `/`-separated relative paths (`**` crosses directories).
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let pat_segs: Vec<&str> = pattern.split('/').filter(|s| !s.is_empty()).collect();
    let text_segs: Vec<&str> = text.split('/').filter(|s| !s.is_empty()).collect();
    let cols = text_segs.len() + 1;
    let mut dp = vec![vec![false; cols]; pat_segs.len() + 1];
    dp[0][0] = true;
    for i in 1..=pat_segs.len() {
        if pat_segs[i - 1] == "**" {
            dp[i][0] = dp[i - 1][0];
        }
        for j in 1..cols {
            dp[i][j] = if pat_segs[i - 1] == "**" {
                dp[i - 1][j] || dp[i][j - 1]
            } else {
                dp[i - 1][j - 1] && segment_glob_match(pat_segs[i - 1], text_segs[j - 1])
            };
        }
    }
    dp[pat_segs.len()][text_segs.len()]
}

fn segment_glob_match(pattern: &str, text: &str) -> bool {
    let pat: Vec<char> = pattern.chars().collect();
    let txt: Vec<char> = text.chars().collect();
    let (mut p, mut t) = (0, 0);
    let (mut star, mut star_txt) = (None, 0);
    while t < txt.len() {
        if p < pat.len() && (pat[p] == '?' || pat[p] == txt[t]) {
            p += 1;
            t += 1;
        } else if p < pat.len() && pat[p] == '*' {
            star = Some(p);
            star_txt = t;
            p += 1;
        } else if let Some(s) = star {
            star_txt += 1;
            t = star_txt;
            p = s + 1;
        } else {
            return false;
        }
    }
    while p < pat.len() && pat[p] == '*' {
        p += 1;
    }
    p == pat.len()
}

fn collect_dead_code_violation(
    count: usize,
    max: Option<usize>,
    out: &mut Vec<ThresholdViolation>,
) {
    if let Some(max) = max {
        if count > max {
            push_violation(
                out,
                "max_dead_code_items",
                count as f64,
                max as f64,
                format!("{count} dead-code items found"),
                None,
            );
        }
    }
}

fn collect_diff_violation(
    dc: Option<&crate::model::DiffCoverage>,
    min: Option<f64>,
    out: &mut Vec<ThresholdViolation>,
) {
    let Some(min) = min else {
        return;
    };
    match dc {
        Some(dc) if dc.line_rate < min => {
            push_violation(
                out,
                "min_diff_coverage",
                dc.line_rate,
                min,
                format!(
                    "diff line coverage {}% ({} of {} changed lines) is below {}%",
                    dc.line_rate * 100.0,
                    dc.lines_covered,
                    dc.lines_changed,
                    min * 100.0
                ),
                None,
            );
        }
        Some(_) => {}
        None => {
            push_violation(
                out,
                "min_diff_coverage",
                0.0,
                min,
                format!(
                    "diff coverage metric is unavailable (gate requires >= {}%); failing closed instead of passing an unmeasured gate (unset min_diff_coverage in rustmetrics.toml to opt out)",
                    min * 100.0
                ),
                None,
            );
        }
    }
}

fn collect_unused_deps_violation(
    count: usize,
    max: Option<usize>,
    out: &mut Vec<ThresholdViolation>,
) {
    if let Some(max) = max {
        if count > max {
            push_violation(
                out,
                "max_unused_deps",
                count as f64,
                max as f64,
                format!("{count} unused dependencies found"),
                None,
            );
        }
    }
}

#[cfg(test)]
mod threshold_tests {
    use super::*;

    #[test]
    fn missing_rate_with_configured_min_fails_closed() {
        let mut out = Vec::new();
        collect_min_rate(
            &mut out,
            "min_branch_coverage",
            None,
            Some(0.7),
            "branch coverage",
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].threshold, "min_branch_coverage");
        assert_eq!(out[0].actual, 0.0);
        assert!((out[0].limit - 0.7).abs() < f64::EPSILON);
        assert!(out[0].detail.contains("unavailable"));
    }

    #[test]
    fn missing_rate_without_min_is_ignored() {
        let mut out = Vec::new();
        collect_min_rate(
            &mut out,
            "min_branch_coverage",
            None,
            None,
            "branch coverage",
        );
        assert!(out.is_empty());
    }

    #[test]
    fn measured_rate_above_and_below_min_behave() {
        let mut out = Vec::new();
        collect_min_rate(
            &mut out,
            "min_branch_coverage",
            Some(0.85),
            Some(0.7),
            "branch coverage",
        );
        assert!(out.is_empty());
        collect_min_rate(
            &mut out,
            "min_branch_coverage",
            Some(0.65),
            Some(0.7),
            "branch coverage",
        );
        assert_eq!(out.len(), 1);
        assert!(out[0].detail.contains("below"));
    }

    #[test]
    fn missing_diff_coverage_with_min_fails_closed() {
        let mut out = Vec::new();
        collect_diff_violation(None, Some(0.8), &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].threshold, "min_diff_coverage");
        assert!(out[0].detail.contains("unavailable"));
        collect_diff_violation(None, None, &mut out);
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn function_violations_carry_structured_file_and_line() {
        use crate::model::FunctionMetric;
        use std::path::PathBuf;
        let mut out = Vec::new();
        let funcs = vec![FunctionMetric {
            file: PathBuf::from("src/service.rs"),
            name: "process_refund".into(),
            line_start: 42,
            line_end: 184,
            line_count: 143,
            statement_count: 90,
        }];
        let t = crate::config::Thresholds {
            max_function_lines: Some(100),
            max_function_statements: Some(50),
            ..Default::default()
        };
        collect_function_violations(&funcs, &t, &mut out);
        assert_eq!(out.len(), 2);
        for v in &out {
            assert_eq!(
                v.file.as_deref(),
                Some(std::path::Path::new("src/service.rs"))
            );
            assert_eq!(v.line, Some(42));
        }
    }

    #[test]
    fn measured_diff_coverage_branches() {
        use crate::model::DiffCoverage;
        let mut out = Vec::new();
        let good = DiffCoverage {
            base_ref: "origin/main".into(),
            lines_changed: 10,
            lines_covered: 9,
            line_rate: 0.9,
        };
        let bad = DiffCoverage {
            line_rate: 0.5,
            ..good.clone()
        };
        collect_diff_violation(Some(&good), Some(0.8), &mut out);
        assert!(out.is_empty());
        collect_diff_violation(Some(&bad), Some(0.8), &mut out);
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn glob_match_supports_recursive_and_segment_wildcards() {
        assert!(glob_match("src/**", "src/api/pay.rs"));
        assert!(glob_match("src/**", "src/lib.rs"));
        assert!(glob_match("src/**/*.rs", "src/api/pay.rs"));
        assert!(!glob_match("*.rs", "src/lib.rs"));
        assert!(glob_match("src/*.rs", "src/lib.rs"));
        assert!(!glob_match("src/*.rs", "src/api/pay.rs"));
        assert!(glob_match("src/**/pay.rs", "src/api/pay.rs"));
        assert!(glob_match("src/**/*.rs", "src/lib.rs"));
        assert!(!glob_match("tests/**", "src/lib.rs"));
    }

    #[test]
    fn file_filter_never_changes_aggregate_coverage_or_gate() {
        use crate::model::{CoverageSummary, FileCoverage};
        use clap::Parser;
        let mut config = Config::default();
        config.thresholds.min_line_coverage = Some(0.80);
        let mut args = Args::parse_from(["rustmetrics"]);
        args.format = "json".to_string();
        args.file_filter = Some("src/core/**".to_string());
        args.per_file_coverage = true;
        let runner = Runner::new(config, args);
        let mut report = Report::new(std::path::PathBuf::from("."));
        report.coverage = Some(CoverageSummary {
            line_rate: 0.70,
            branch_rate: None,
            function_rate: None,
            lines_covered: 70,
            lines_total: 100,
        });
        report.file_coverage = vec![
            FileCoverage {
                file: std::path::PathBuf::from("src/other/bad.rs"),
                lines_covered: 0,
                lines_total: 50,
                line_rate: 0.0,
                uncovered_lines: vec![1, 2],
            },
            FileCoverage {
                file: std::path::PathBuf::from("src/core/good.rs"),
                lines_covered: 40,
                lines_total: 50,
                line_rate: 0.8,
                uncovered_lines: vec![3],
            },
        ];
        runner.apply_file_filter(&mut report);
        assert_eq!(report.file_coverage.len(), 1);
        assert_eq!(
            report.file_coverage[0].file,
            std::path::PathBuf::from("src/core/good.rs")
        );
        assert_eq!(report.coverage.as_ref().unwrap().line_rate, 0.70);
    }
}
