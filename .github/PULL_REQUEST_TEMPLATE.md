## Summary

<!-- Briefly describe what this pull request changes and why. -->

## Related Issues

<!-- e.g. Closes #123 -->

## Checklist

- [ ] Code formatted with `cargo fmt --all`
- [ ] `cargo clippy -p lunq-debloater-core --all-targets --features tokio -- -D warnings` passes
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes
- [ ] `cargo test --workspace` passes (mock-based tests only — no host OS mutation)
- [ ] Preserved all invariants in `AGENTS.md` (WinRT never called under `TrustedInstaller`, no `StateRepository-Machine.srd` edits, `asInvoker` CLI, `stdout`/`stderr` separation)
- [ ] Updated `README.md`, `README.ru.md`, and `CHANGELOG.md` (if user-visible behavior, CLI flags, presets, or public APIs changed)

## Verification Notes

<!-- Mention the Windows 11 build/edition (if tested live in Windows Sandbox / VM) or CI results. -->
