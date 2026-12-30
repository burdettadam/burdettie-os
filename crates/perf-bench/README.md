# Measuring the Mach-O loader

Run these commands from the repository root. The harness runs programs directly
and inside the current process with the permissive test configuration. Use
trusted, source-built programs that exit with zero on success.

```sh
scripts/perf_matrix.sh --filter cache --iterations 10 --json
scripts/perf_matrix.sh --fixture /path/to/test-app --iterations 10 --json
scripts/perf_matrix.sh --fixture /path/to/c-only-app --c-only --iterations 10 --json
```

The first command uses the [Objective-C corpus](../../corpus/README.md).
If no corpus binaries exist, the script runs its macOS build recipe. A single
`--fixture` skips that step. The optional `--c-only` mode requires one explicit
fixture and disables Objective-C, Foundation and CoreGraphics registration.
Use it only when those services are outside the test. It leaves loader
validation and the default runtime configuration unchanged.

In JSON mode the script sends progress and guest output to stderr. It writes
one successful run under `CARGO_TARGET_DIR` (otherwise `target`) and prints
the same bytes to stdout. Use the script for machine-readable output, since
directly invoked guests can write to the benchmark process's stdout.

- `native_ms` measures starting a new process through its exit. It is null
  after a launch error, signal or nonzero exit, including during warmup.
- `loader_total_ms` measures the instrumented sequence inside a running
  process. Phase times exclude the outer harness. Use separate processes
  with `--warmup 0 --iterations 1` to study first use.
- `native_trials` and `loader_trials` count successful measured launches.
  `overhead_ratio` divides the two mean times only for complete, successful
  pairs with a positive native baseline. Missing ratios are excluded from
  rankings. The two clocks include different startup costs.
- A loader failure discards that tool's samples. The remaining tools still
  run for diagnostics. The command exits unsuccessfully and the script
  publishes no partial JSON file. An empty selection or zero iterations
  also fails.

A native launch failure is expected when a Linux kernel cannot execute a
Mach-O directly. A successful loader measurement alone says nothing about
Darling startup time.
