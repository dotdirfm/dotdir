# Measuring desktop workflows

Build a dedicated binary with `cargo build --locked -p dotdir --release --features workflow-bench`. Run `python3 scripts/benchmark-workflows.py target/release/dotdir` on an idle macOS or Linux desktop. For packaged builds pass the path to the corresponding executable inside the package. Do not use a production build without instrumentation. The probe launches visible windows and exits only the processes it starts.

Each sample creates a separate profile. The second pass reuses that profile and the same files. OS caches are uncontrolled. The first launch is therefore a fresh profile measurement, not a cold-cache claim. Both panes list the same seeded directory. Worker measurements cover listing and sorting. Startup extends from process launch to observing both lists complete. End-key dispatch, opening the 10 MiB file and switching tabs are measured to the next frame callback that observes the expected state. These are software timings, not hardware display latency. Idle RSS and CPU cover only the desktop process.

Inspect raw timings, medians and nearest-rank p95 in `target/workflow.json`. Compare runs with the same build type, hardware and dataset. Results are report-only. To smoke-test use `--entries 10000 --samples 1`. A single sample cannot establish a budget. SSH and network timing need a separate loopback fixture.
