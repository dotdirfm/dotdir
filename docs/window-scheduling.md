# Window scheduling

Each window has a single ordered inbox. The UI task waits for the next message
or a maintenance deadline. A received message counts toward the same 200-item
budget as the subsequent nonblocking reads. The task yields for 33 ms if a
batch leaves a backlog. Otherwise it coalesces events within 8 ms of starting
the wait. There is no separate signal queue to fill or drain.

Active transfers, terminal input, running shells, pending redraws and drags use
a 33 ms maintenance delay. Idle windows use 100 ms. Changes that don't use the
inbox (for example a background PTY writing to an idle shell) can therefore
take up to one idle interval to be polled. GPUI handles user input separately.
Command dispatch, prompt sync and focus updates retain their order.

## Measuring the tradeoff

Run the following on macOS with a graphical session. The script opens two
temporary windows per schedule, uses a disposable profile and terminates only
its own child. Each window must report one editor, one terminal and one loaded
QuickJS extension. Only debug builds expose the fixture and timing probes.

```sh
cargo build --locked -p dotdir --features fast-ui
python3 -B scripts/benchmark-window-loop.py
```

Medians of three paired runs on Apple Silicon. Both schedules use the same
debug executable and inbox. The fixed control wakes on the former 33 ms timer
only. Each run samples five idle seconds and 120 input messages from worker
threads, 60 per window at 71 ms intervals.

| Metric across both windows | Fixed | Adaptive |
| --- | ---: | ---: |
| Window loop passes per second | 56.4 | 21.6 |
| Desktop process CPU, percent of one core | 16.2 | 15.2 |
| Median worker-to-handler delay, ms | 19.84 | 0.29 |
| p95 worker-to-handler delay, ms | 33.01 | 7.51 |

The reduction in idle passes and message delay repeated across all three runs.
CPU ranged from 14.8 to 16.6 percent for fixed and 14.6 to 15.8 for adaptive.
These ranges overlap. The experiment measures application loop activity and
queue latency. Kernel wakeups, physical input-to-display latency and energy
consumption require separate profiling.
