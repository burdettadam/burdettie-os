//! Measure the in-process loader against a direct process launch when available.

#![allow(clippy::print_stderr)] // Keep progress and diagnostics off stdout.

use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use clap::Parser;
use macho_runtime::ShimSet;
use perf_bench::matrix::{self, ToolBenchmark};
use perf_bench::timing;

#[derive(Parser)]
#[command(about = "Measure a trusted Mach-O fixture or a selection of corpus tools")]
struct Args {
    /// Untimed launches per tool and backend.
    #[arg(long, default_value_t = 1)]
    warmup: u32,
    /// Successful launches required per measurement.
    #[arg(long, default_value = "3")]
    iterations: NonZeroU32,
    /// Select tools by name substring.
    #[arg(long, value_parser = clap::builder::NonEmptyStringValueParser::new())]
    filter: Option<String>,
    /// Benchmark one source-built input directly without building the corpus.
    #[arg(long, conflicts_with = "filter")]
    fixture: Option<PathBuf>,
    /// Only for an explicit C fixture without ObjC, Foundation or CoreGraphics.
    #[arg(long, requires = "fixture", conflicts_with = "filter")]
    c_only: bool,
    /// Emit machine-readable results.
    #[arg(long)]
    json: bool,
    /// Separate JSON from guest stdout when called by the matrix script.
    #[arg(long, requires = "json", hide = true)]
    json_output: Option<PathBuf>,
}

fn main() -> Result<(), String> {
    let args = Args::parse();
    let mut tools = if let Some(fixture) = &args.fixture {
        // Direct execution must use the same file as the loader, even for a bare name.
        let path = fixture
            .canonicalize()
            .map_err(|e| format!("{}: {e}", fixture.display()))?;
        vec![(fixture.display().to_string(), path)]
    } else {
        discover_corpus()
    };
    if let Some(pattern) = &args.filter {
        tools.retain(|(name, _)| name.contains(pattern));
    }
    if tools.is_empty() {
        return Err("no matching corpus tools, check --filter and corpus/build_corpus.sh".into());
    }

    let mut shims = ShimSet::default();
    if args.c_only {
        shims.objc = false;
        shims.foundation = false;
        shims.cg = false;
    }
    eprintln!(
        "Benchmarking {} tools ({} warmup + {} measured, {} shims)",
        tools.len(),
        args.warmup,
        args.iterations,
        if args.c_only { "C-only" } else { "default" }
    );

    let mut benchmarks = Vec::new();
    let mut failed = 0;
    for (name, binary) in tools {
        let (native_duration, native_trials) = match measure(&args, || run_native(&binary)) {
            Ok(times) => (
                Some(times.iter().sum::<Duration>() / args.iterations.get()),
                times.len(),
            ),
            Err((count, error)) => {
                eprintln!("{name}: native unavailable after {count} measured launches ({error})");
                (None, count)
            }
        };

        let mut metadata = None;
        let timings = measure(&args, || {
            let (result, timing) = timing::timed_load_and_run_with_shims(&binary, &shims)?;
            if result.exit_code != 0 {
                return Err(format!("guest exited with {}", result.exit_code));
            }
            metadata = Some((
                result.exit_code,
                result.images_loaded,
                result.shims_installed,
            ));
            Ok(timing)
        });
        let timings = match timings {
            Ok(times) => times,
            Err((count, error)) => {
                eprintln!("{name}: loader failed after {count} measured launches ({error})");
                failed += 1;
                continue;
            }
        };
        let (exit_code, images_loaded, shims_installed) =
            metadata.ok_or("missing loader result")?;
        let row = ToolBenchmark {
            name,
            native_duration,
            native_trials,
            loader_trials: timings.len(),
            c_only: args.c_only,
            loader_timing: average_timing(&timings),
            exit_code,
            passed: exit_code == 0,
            images_loaded,
            shims_installed,
        };
        eprintln!(
            "{:<24} native={:>8}  loader={:>8}  ratio={}",
            row.name,
            row.native_label(),
            matrix::fmt_duration(row.loader_timing.total),
            row.ratio_label()
        );
        benchmarks.push(row);
    }

    if !args.json {
        matrix::print_matrix(&benchmarks);
    }
    if failed != 0 {
        return Err(format!("{failed} loader benchmarks failed"));
    }
    if args.json {
        let json = matrix::export_json(&benchmarks).map_err(|e| e.to_string())?;
        if let Some(path) = args.json_output {
            std::fs::write(path, format!("{json}\n")).map_err(|e| e.to_string())?;
        } else {
            println!("{json}");
        }
    }
    Ok(())
}

/// Discard the whole sample set on failure, including during warmup.
fn measure<T>(
    args: &Args,
    mut launch: impl FnMut() -> Result<T, String>,
) -> Result<Vec<T>, (usize, String)> {
    for _ in 0..args.warmup {
        launch().map_err(|e| (0, format!("warmup: {e}")))?;
    }
    let mut samples = Vec::new();
    for _ in 0..args.iterations.get() {
        samples.push(launch().map_err(|e| (samples.len(), e))?);
    }
    Ok(samples)
}

fn run_native(binary: &Path) -> Result<Duration, String> {
    let start = Instant::now();
    let status = Command::new(binary)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(status.to_string());
    }
    Ok(start.elapsed())
}

/// Discover corpus tool binaries (corpus/<name>/app).
fn discover_corpus() -> Vec<(String, PathBuf)> {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map(|root| root.join("corpus"))
        .unwrap_or_else(|| PathBuf::from("corpus"));

    let mut tools = Vec::new();

    let Ok(entries) = std::fs::read_dir(&base) else {
        return tools;
    };

    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let Some(fname) = dir.file_name() else {
            continue;
        };
        let name = fname.to_string_lossy().to_string();
        let bin = dir.join("app");
        if bin.is_file() {
            tools.push((name, bin));
        }
    }

    tools.sort_by(|a, b| a.0.cmp(&b.0));
    tools
}

fn average_timing(timings: &[timing::PhaseTiming]) -> timing::PhaseTiming {
    #[allow(clippy::cast_possible_truncation)]
    let n = timings.len() as u32;
    if n == 0 {
        return timing::PhaseTiming::default();
    }
    timing::PhaseTiming {
        total: timings.iter().map(|t| t.total).sum::<Duration>() / n,
        parse: timings.iter().map(|t| t.parse).sum::<Duration>() / n,
        security: timings.iter().map(|t| t.security).sum::<Duration>() / n,
        map_images: timings.iter().map(|t| t.map_images).sum::<Duration>() / n,
        fixups: timings.iter().map(|t| t.fixups).sum::<Duration>() / n,
        objc_registration: timings
            .iter()
            .map(|t| t.objc_registration)
            .sum::<Duration>()
            / n,
        protect: timings.iter().map(|t| t.protect).sum::<Duration>() / n,
        initialize: timings.iter().map(|t| t.initialize).sum::<Duration>() / n,
        execution: timings.iter().map(|t| t.execution).sum::<Duration>() / n,
        map_images_breakdown: average_breakdown(timings.iter().map(|t| &t.map_images_breakdown)),
        objc_registration_breakdown: average_breakdown(
            timings.iter().map(|t| &t.objc_registration_breakdown),
        ),
    }
}

fn average_breakdown<'a>(
    breakdowns: impl Iterator<Item = &'a timing::PhaseBreakdown>,
) -> timing::PhaseBreakdown {
    let mut timing_sums: std::collections::BTreeMap<String, u128> =
        std::collections::BTreeMap::new();
    let mut counter_sums: std::collections::BTreeMap<String, u64> =
        std::collections::BTreeMap::new();
    let mut count = 0u64;

    for breakdown in breakdowns {
        if breakdown.is_empty() {
            continue;
        }
        count += 1;
        for metric in &breakdown.timings {
            *timing_sums.entry(metric.name.clone()).or_default() += metric.micros;
        }
        for metric in &breakdown.counters {
            *counter_sums.entry(metric.name.clone()).or_default() += metric.value;
        }
    }

    if count == 0 {
        return timing::PhaseBreakdown::default();
    }

    let mut timings: Vec<timing::SubphaseTiming> = timing_sums
        .into_iter()
        .map(|(name, total)| timing::SubphaseTiming {
            name,
            micros: total / u128::from(count),
        })
        .collect();
    timings.sort_by(|a, b| b.micros.cmp(&a.micros));

    let counters: Vec<timing::CounterMetric> = counter_sums
        .into_iter()
        .map(|(name, total)| timing::CounterMetric {
            name,
            value: total / count,
        })
        .collect();

    timing::PhaseBreakdown { timings, counters }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_samples_and_explicit_c_selection() {
        assert!(Args::try_parse_from(["bench", "--iterations", "0"]).is_err());
        assert!(Args::try_parse_from(["bench", "--c-only"]).is_err());
        assert!(Args::try_parse_from(["bench", "--c-only", "--filter", "fixture"]).is_err());
        assert!(Args::try_parse_from(["bench", "--c-only", "--fixture", "app"]).is_ok());
    }

    #[test]
    fn failed_warmup_and_incomplete_runs_have_no_average() {
        let args = Args::parse_from(["bench", "--warmup", "1", "--iterations", "2"]);
        for failure in 1..=3 {
            let mut launches = 0;
            let result = measure(&args, || {
                launches += 1;
                if launches == failure {
                    Err("failed".into())
                } else {
                    Ok(launches)
                }
            });
            assert_eq!(launches, failure);
            assert_eq!(
                result.err().map(|(count, _)| count),
                Some(usize::from(failure == 3))
            );
        }
        let mut launches = 0;
        assert_eq!(
            measure(&args, || {
                launches += 1;
                Ok(launches)
            }),
            Ok(vec![2, 3])
        );
    }

    #[cfg(unix)]
    #[test]
    fn only_successful_native_exits_count() {
        assert!(run_native(Path::new("/usr/bin/true")).is_ok());
        assert!(run_native(Path::new("/usr/bin/false")).is_err());
        assert!(run_native(Path::new("/dev/null/no-program")).is_err());
    }
}
