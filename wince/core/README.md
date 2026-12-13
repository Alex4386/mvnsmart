# wince-core

An ARMv4T (ARM + Thumb) user-mode interpreter with a software page table and a frame allocator. It is the CPU of
the wince emulator (Windows CE 5.0 on an ARM920T), but it knows nothing about Windows CE and can be used on its own,
from Rust or through a C API.

- **ARM**: all data-processing ops and shifter forms (with carry-out), MUL/MLA and the long multiplies, every
  LDR/STR/LDRB/STRB/LDRH/STRH/LDRSB/LDRSH addressing mode, LDM/STM (all four modes, writeback, base in list, S bit
  treated as plain), SWP/SWPB, B/BL/BX, MRS/MSR (flags only), SWI. ARMv5 extras: CLZ, BLX (immediate and register),
  BKPT, PLD (no-op). Coprocessor instructions exit with `EXIT_UNDEF`.
- **Thumb**: every ARMv4T format, the two-halfword BL executed as two instructions, plus BLX and BKPT.
- **ARM920T details**: unaligned LDR rotates, STR/LDRH/STRH/LDRSH align down; STR/STM of PC store the instruction
  address + 12; reading PC gives + 8 (ARM) / + 4 (Thumb, word aligned for PC-relative loads and `ADD Rd, PC`).
- **Interworking**: BX/BLX and loads into PC (`LDR pc`, `LDM {..pc}`, `POP {pc}`) switch state on bit 0 (ARMv5
  style). Data-processing writes to PC do not interwork (ARMv4T).
- **Exits** (`run` returns them): `EXIT_BUDGET`, `EXIT_TRAP` (fetch from a `PTE_TRAP` page), `EXIT_FAULT`,
  `EXIT_UNDEF`, `EXIT_SWI`, `EXIT_BKPT`, `EXIT_BREAKPOINT`. On FAULT/UNDEF/SWI/BKPT the PC stays on the instruction
  and nothing architectural changed (LDM/STM/SWP validate every address first), so the host fixes the cause and
  runs again.
- **Memory**: 4 KiB pages; PTE = host frame offset | flags. The core sets `PTE_ACCESSED` and `PTE_DIRTY`. Frames
  come from a chunked arena that never moves, so host pointers stay valid for the lifetime of the core. No global
  state: any number of cores can coexist.

## Rust API

```rust
use wince_core::{Core, abi::*};

let mut c = Core::new();
let f = c.alloc_frame();
c.set_pte(0x10000, f | PTE_PRESENT | PTE_EXEC);
c.host_slice(f, 8).copy_from_slice(&[0x2a, 0x00, 0xa0, 0xe3,   // mov r0, #42
                                     0x01, 0x00, 0x00, 0xef]); // swi #1
c.set_reg(15, 0x10000);
assert_eq!(c.run(1000), EXIT_SWI);
assert_eq!(c.exit_args(), (0x10004, 1));
assert_eq!(c.reg(0), 42);
```

`reg/set_reg`, `cpsr/set_cpsr`, `branch_to` (BX-style), `run`, `exit_args`, `insn_count`, `set_breakpoint`,
`pte/set_pte`, `alloc_frame/alloc_frames/free_frame/frames_in_use`, `host_slice/try_host_slice/host_ptr`,
`invalidate`. Constants are in `wince_core::abi`.

## C API

Header: [`include/wince_core.h`](include/wince_core.h). `cargo build --release -p wince-core` (run in `wince/`)
produces `target/release/wince_core.lib` (Windows), `libwince_core.a` (Unix) and the shared library. On
wasm32 (`--target wasm32-unknown-unknown`) the same functions are exports of `wince_core.wasm`, and pointers are
offsets into its `memory`.

```c
#include <string.h>
#include "wince_core.h"

int main(void) {
    static const uint32_t prog[] = { 0xE3A0002A /* mov r0, #42 */, 0xEF000001 /* swi #1 */ };
    uint32_t a0, a1;
    WceCore *c = wce_core_new();
    uint32_t frame = wce_core_alloc_frame(c);
    wce_core_set_pte(c, 0x10000, frame | WCE_PTE_PRESENT | WCE_PTE_EXEC);
    memcpy(wce_core_host_ptr(c, frame), prog, sizeof prog);   /* little-endian host */
    wce_core_set_reg(c, WCE_REG_PC, 0x10000);
    if (wce_core_run(c, 1000) == WCE_EXIT_SWI) {
        wce_core_exit_args(c, &a0, &a1);                      /* a0 = 0x10004 (pc), a1 = 1 */
    }
    wce_core_free(c);
    return 0;
}
```

A fuller example (ARM to Thumb interworking, a trap page standing in for an HLE call, SWI, a fault) is
[`examples/c/smoke.c`](examples/c/smoke.c). Build and run it with MSVC:

```
wince\core\examples\c\build-smoke.bat
```

The script locates VS 2022 with `vswhere`, runs `vcvars64.bat`, runs `cargo build --release -p wince-core` and then
compiles with:

```
cl /nologo /std:c11 /W4 /MD /I wince\core\include wince\core\examples\c\smoke.c ^
   /link wince\target\release\wince_core.lib kernel32.lib ntdll.lib userenv.lib ws2_32.lib dbghelp.lib synchronization.lib
```

The extra system libraries are the ones Rust's std needs; list them for your toolchain with
`cargo rustc --release -p wince-core --crate-type staticlib -- --print native-static-libs`. On Linux/macOS:
`cc -std=c99 -I wince/core/include smoke.c wince/target/release/libwince_core.a -lpthread -ldl -lm`.

## Tests and benchmark

```
cargo test -p wince-core                                               # all instruction classes, exits, C API
cargo test --release -p wince-core --test bench -- --ignored --nocapture   # native MIPS
cargo build --release --target wasm32-unknown-unknown -p wince-core
node wince/core/bench/wasm-bench.mjs                                   # wasm MIPS (node)
wince\core\bench\run-bench.bat                                         # both
```

The benchmark loop is `add; ldr; add; str; subs; bne` (ARM and Thumb). Measured on the development machine (MIPS,
several runs): native ARM 125–189, Thumb 171–260; wasm (node 23) ARM 113–172, Thumb 138–182.

## Layout

| file | contents |
|---|---|
| `src/abi.rs` | constants (mirrored by `include/wince_core.h`) |
| `src/cpu.rs` | `Core`, public API, run loop, flags |
| `src/arena.rs` | non-moving chunked frame arena and allocator |
| `src/mem.rs` | two-level page table, data TLBs, code-page cache |
| `src/access.rs` | data access with ARM920T semantics, block transfers |
| `src/alu.rs` | barrel shifter |
| `src/arm.rs`, `src/arm_mem.rs` | ARM state |
| `src/thumb.rs`, `src/thumb_mem.rs` | Thumb state |
| `src/capi.rs` | `wce_core_*` C API |
