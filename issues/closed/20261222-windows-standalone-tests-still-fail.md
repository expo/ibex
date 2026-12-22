# 31 standalone tests still fail on Windows

**Status:** Closed
**Resolution:** Keep path spelling as Node does, add a message channel for `fork`, refuse loopback connections without retries, compare file identity in `copyFile`, and correct the tests that assumed Unix paths. Clippy had 14 errors on Windows and is fixed too.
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

## What each group turned out to be

- **Product bugs.** In a directory with a short (8.3) name, `ibex -p 1+1` printed nothing and exited 0. `copyFile` onto a hard link of the source emptied the file. A refused loopback connection took about two seconds. `fork`, and so `ibex --test`, did not work at all. Source maps under `node_modules` ignored their setting. Test globs with a directory did not match.
- **Not a bug.** Node 24 also returns a `\\?\` path from `findPackageJSON` for a relative or URL lookup. Only a lookup by package name returns an ordinary path, and Ibex now does the same.
- **Test expectations.** Path separators, the line endings OpenSSL writes, and a file URL without a drive.

Clippy never ran in CI because the job stopped at the test failures. This ticket first said that it passed, which was wrong.
