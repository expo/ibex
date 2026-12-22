# Audit transient charges entering major collection under pressure

**Status:** Open
**Systems:** VM, Heap, AOT
**Author:** Codex
**Date:** 2026-12-22

A diagnostic change to `4101e7de` selected an earlier major collection
when the pending allocation exceeded the remaining charge. It kept
ordinary deletion, excluded direct windows, and used a 2 MiB old-space
threshold before observing live growth. The change remains experimental.

Run the 30-call Prettier handlers guest at `--max-heap-mb 8` under that
policy. Record the charged bytes before and after minor and major
collections. In two runs minor 245 ended at 7,421,909. Major four
started at 8,389,218, which exceeds 8 MiB by 610 bytes, and ended at
2,688,102. No proactive trigger immediately preceded that major.
The unmodified build ran out of memory earlier in the benchmark.

Audit the synchronization of nursery use and auxiliary charges, and
identify the first allocation or accounting update across the limit.
Determine whether the observed transient represents committed
allocation or a reporting discrepancy. The local research archive
keeps `gc/third.patch` and the two mode-12 traces for this experiment.
