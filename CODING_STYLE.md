<!-- Copyright (c) Microsoft Corporation. Licensed under the MIT license. -->

# DeadOS coding style

This is the project's coding style guide. Prefer the fastest correct
implementation for the supported hardware and actual workload. Preserve API
behavior, output quality, safety and compatibility when optimizing.

## Structure and clarity

- Follow the surrounding naming and formatting conventions.
- Keep ownership, lifetimes and subsystem boundaries clear. Applications use
  shared NT/Win32 providers as described in [CONTRIBUTING.md](CONTRIBUTING.md).
- Explain invariants, safety requirements and unusual optimizations near the
  code. Comments should explain decisions rather than narrate each operation.
- Use abstractions when they help. Specialization, generated code, duplication
  and larger functions are acceptable when they improve measured performance.
  An aesthetic preference alone is not a reason to reject a faster implementation.

## Measure the real workload

Define the workload, supported machines, correctness requirements and primary
metric before optimizing. Use the existing project requirements; include setup,
allocation, I/O and teardown when they affect the result.

Compare optimized builds using the same inputs, compiler settings and hardware.
Make outputs observable, repeat measurements and control competing load. Check
important individual cases as well as averages. A faster isolated loop does not
necessarily make the application faster; report the effect actually measured.

Profile first, then choose a technique that addresses the limiting resource.
Re-profile after substantial changes. Instruction counts and analysis tools help
explain results but do not replace timing the actual workload.

## Remove work and memory traffic

- Improve algorithms and skip work when validated input properties allow it.
- Reuse buffers, tables and scratch space. Avoid repeated allocation, clearing,
  copying and conversions; write directly into the next consumer's storage.
- Use dense layouts, compact IDs, bitsets and hot/cold data separation where
  they improve locality. Choose array layouts for the operations using them.
- Consider caching, precomputation, fused passes and tiling. Include their setup,
  invalidation, memory and reuse costs in the comparison.
- Specialize useful common cases and retain general fallbacks. Select paths
  from validated properties, never benchmark filenames or expected outputs.

## Low-level optimization

Bit-parallel algorithms, word-at-a-time operations, SIMD, intrinsics and
handwritten assembly are welcome when they provide a measured benefit.

Preserve overflow, signedness, rounding, saturation and floating-point behavior.
Check zero/full masks, shift widths, alignment and tails. A bit trick's output
must have the exact meaning its caller needs.

Keep feature dispatch outside tiny inner loops where possible. Respect the
CPU baseline and the kernel's register-state rules; a fallback does not make
globally enabled CPU features safe on unsupported machines. Wider vectors,
branchless code and larger lookup tables are candidates to measure.

Inspect the project's optimized machine code when instruction selection matters.
Assembly must honor the ABI, clobbers, alignment and memory effects. Treat
inlining, unrolling, LTO, PGO, prefetching and compiler flags as experiments,
accounting for code size, register pressure and whole-program effects.

## Unsafe code

Use `unsafe` for hardware access or a justified implementation need. Establish
and document the required bounds, checked arithmetic, initialization, alignment,
ownership, aliasing and CPU features at the boundary.

A safe API must enforce the conditions required by its unsafe implementation.
Wide reads must stay within valid initialized storage; spare capacity or nearby
mapped memory is not permission to read beyond an allocation. Unchecked indexing,
raw pointers and assumptions do not establish a performance improvement by
themselves. Undefined behavior invalidates the result.

## Scheduling and validation

Partition independent work with clear ownership when the platform supports it.
Account for synchronization, queueing, contention and tail latency. Avoid busy
waiting for idle work; do not assume extra workers will improve performance.

Test the behavior affected by the change, including boundaries, malformed input,
error paths and lifetime. Compare optimized kernels with an appropriate reference
and exercise supported fallback paths. Use memory-safety and concurrency tools
where relevant and available.

Keep verification proportional to the change. Remove unsuccessful experiments
and stop repeating checks once the relevant risks are covered. Describe retained
changes with their measured benefit and significant tradeoffs. If a result is
within measurement noise, say so.
