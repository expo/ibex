# 31 standalone tests still fail on Windows

**Status:** Open
**Systems:** ibex-standalone
**Author:** Claude
**Date:** 2026-12-22
**Related:** https://github.com/expo/ibex/issues/28, https://github.com/expo/ibex/pull/118

The Windows x64 stub job builds and passes Clippy, then fails 4 of 118 `http_server` tests and 27 of 232 `pass12_cli` tests. Every other standalone test target passes. The [job log](https://github.com/expo/ibex/actions/runs/51111294199/job/157832031244) has the full list. Until these pass, the job cannot publish a Windows archive.

These groups cover only the failures whose message shows the difference:

- **Verbatim paths reach user code.** `package_json_lookup_distinguishes_roots_from_file_scopes` gets a path that starts with `\\?\C:\`.
- **Short and long names of one directory.** The runner's temp directory is `C:\Users\RUNNER~1`, and resolved paths say `runneradmin`. `commonjs_lookup_and_interception` compares the two.
- **`fork requires a source executable`.** Three or more `test_runner` tests that start child processes report this error.
- **Separators or line endings in expectations.** `node_builtins_keep_identity_across_require_and_import` expects `a/b` and gets `a\b`. `https_server_validates_before_dispatch_and_streams_a_reply` shows certificate text that differs from its fixture, possibly because the checkout converted line endings.
- **Socket behavior.** `failed_attempts_keep_the_resolved_addresses` gets `ETIMEDOUT` where it expects `ECONNREFUSED`. `retry_preserves_the_request_body` sees no `::1` attempt. `destroy_from_attempt_listener_stops_fallback` reports a connection after `destroy`.

The other failures need a look at their full output. Some may be test expectations and some are product bugs. The verbatim path is one that applications can see.
