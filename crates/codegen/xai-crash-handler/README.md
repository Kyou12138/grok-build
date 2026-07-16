# xai-crash-handler

Cross-platform crash handler with best-effort backtrace capture.

- **Unix**: SIGBUS / SIGSEGV (and related fatal signals) via `sigaction(2)`.
- **Windows**: access violations and related fatal exceptions via
  `SetUnhandledExceptionFilter`.

## How it works

`install()` registers a platform crash handler. On crash it writes a binary
blob (`GCRX` format) to `crash_dir/last-crash.bin` and restores the terminal
via pre-computed escape sequences where applicable.

On next launch, `check_previous_crash()` reads the blob, resolves IPs to
symbols via `backtrace` when available, writes `last-crash-report.txt`, and
archives it (keeping the last 5 reports).

On musl-based Linux (release builds), the handler still records
signal/address/version but may skip frame capture when `backtrace()` is
unavailable.

## Limitations

### Frame capture is best-effort

Frame capture uses async-signal-safe / exception-safe techniques:

1. The crash instruction pointer is taken from the OS context (`ucontext_t` on
   Unix; `CONTEXT` on Windows x86_64).
2. Additional frames are captured by walking the frame-pointer chain when
   available (RBP on x86_64, x29 on aarch64 Unix).

In release builds without `-C force-frame-pointers`, the frame-pointer chain
may be incomplete or empty. The crash PC is captured on Unix and on Windows
x86_64. Windows ARM64 currently records the fault without a reliable frame
walk (CONTEXT layout is intentionally not assumed).

### sigaltstack is per-thread (Unix)

The alternate signal stack is installed only on the thread that calls
`install()`. Tokio worker threads do not inherit it. Stack overflows on
worker threads will still trigger the handler (sigaction is process-wide),
but without altstack protection the handler itself may fault on the
overflowed stack.

## Usage

```rust
use std::path::PathBuf;

let crash_dir = PathBuf::from("/home/user/.myapp/crash");

// check_previous_crash MUST be called before install(), because
// install() opens last-crash.bin with O_TRUNC.
if let Some(r) = xai_crash_handler::check_previous_crash(&crash_dir) {
    eprintln!("Crashed last session: {}", r.signal_name);
    eprintln!("Report: {}", r.report_path.display());
}

// install() before any threads or async runtime — sigaltstack is per-thread
// on Unix. Creates crash_dir if it does not exist.
xai_crash_handler::install(xai_crash_handler::CrashHandlerConfig {
    app_version: env!("CARGO_PKG_VERSION").to_string(),
    crash_dir,
});
```
