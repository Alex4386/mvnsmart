/* smoke.c - minimal C client of wince-core: maps memory, writes an ARM + Thumb program, runs it and handles a trap.
 * Build: see core/README.md ("C API"). Exit code 0 = success. */
#include <stdio.h>
#include <string.h>
#include "wince_core.h"

#define CODE 0x00010000u
#define DATA 0x00020000u
#define THUNK 0xF0000000u

static int fail(const char *what) {
    fprintf(stderr, "smoke: FAILED: %s\n", what);
    return 1;
}

static void put32(uint8_t *p, uint32_t v) {
    p[0] = (uint8_t)v; p[1] = (uint8_t)(v >> 8); p[2] = (uint8_t)(v >> 16); p[3] = (uint8_t)(v >> 24);
}

static void put16(uint8_t *p, uint16_t v) {
    p[0] = (uint8_t)v; p[1] = (uint8_t)(v >> 8);
}

int main(void) {
    static const uint32_t arm_code[] = {
        0xE3A00000, /* 0x00  mov   r0, #0                                   */
        0xE0800001, /* 0x04  loop: add r0, r0, r1                           */
        0xE2511001, /* 0x08  subs  r1, r1, #1                               */
        0x1AFFFFFC, /* 0x0C  bne   loop                                     */
        0xE28F3009, /* 0x10  add   r3, pc, #9  -> 0x21 = Thumb code | 1     */
        0xE12FFF13, /* 0x14  bx    r3                                       */
    };
    static const uint16_t thumb_code[] = {
        0x6010, /* 0x20  str  r0, [r2]                                    */
        0x4720, /* 0x22  bx   r4    (r4 = THUNK: an HLE call)             */
        0xDF2A, /* 0x24  swi  #42   (reached after the host "returns")    */
    };
    uint32_t a0 = 0, a1 = 0, exit_reason, code, data, i;
    uint8_t *p;
    WceCore *c;

    if (wce_core_abi_version() != WCE_CORE_ABI_VERSION) return fail("ABI version");
    c = wce_core_new();
    if (!c) return fail("wce_core_new");

    code = wce_core_alloc_frame(c);
    data = wce_core_alloc_frame(c);
    if (!code || !data) return fail("alloc_frame");
    wce_core_set_pte(c, CODE, code | WCE_PTE_PRESENT | WCE_PTE_EXEC);
    wce_core_set_pte(c, DATA, data | WCE_PTE_PRESENT | WCE_PTE_WRITE);
    wce_core_set_pte(c, THUNK, WCE_PTE_TRAP);

    p = wce_core_host_ptr(c, code);
    if (!p) return fail("host_ptr");
    for (i = 0; i < sizeof arm_code / sizeof arm_code[0]; i++) put32(p + 4 * i, arm_code[i]);
    for (i = 0; i < sizeof thumb_code / sizeof thumb_code[0]; i++) put16(p + 0x20 + 2 * i, thumb_code[i]);

    wce_core_set_reg(c, 1, 100);
    wce_core_set_reg(c, 2, DATA + 0x10);
    wce_core_set_reg(c, 4, THUNK + 0x40);
    wce_core_set_reg(c, WCE_REG_PC, CODE);
    wce_core_set_cpsr(c, WCE_CPSR_MODE_USER);

    /* First exit: the Thumb code jumps to the trap page. */
    exit_reason = wce_core_run(c, 100000);
    wce_core_exit_args(c, &a0, &a1);
    if (exit_reason != WCE_EXIT_TRAP || a0 != THUNK + 0x40) return fail("expected a trap");
    if (memcmp(wce_core_host_ptr(c, data) + 0x10, "\xBA\x13\x00\x00", 4) != 0) return fail("sum 1..100 = 5050");
    printf("trap at 0x%08X, r0 = %u, T = %u\n", a0, wce_core_reg(c, 0), (wce_core_cpsr(c) & WCE_CPSR_T) ? 1u : 0u);

    /* "Handle" the call: return to the instruction after the BX. BX to an even address switched to ARM state, so
     * the return (like BX to an odd address) restores Thumb state. */
    if (wce_core_cpsr(c) & WCE_CPSR_T) return fail("BX to an even address must select ARM state");
    wce_core_set_reg(c, WCE_REG_PC, CODE + 0x24);
    wce_core_set_cpsr(c, wce_core_cpsr(c) | WCE_CPSR_T);
    exit_reason = wce_core_run(c, 100000);
    wce_core_exit_args(c, &a0, &a1);
    if (exit_reason != WCE_EXIT_SWI || a0 != CODE + 0x24 || a1 != 42) return fail("expected SWI #42");
    printf("swi #%u at 0x%08X after %llu instructions\n", a1, a0, (unsigned long long)wce_core_insn_count(c));

    /* A fault leaves PC on the instruction. */
    wce_core_set_reg(c, 2, 0x00500000);
    wce_core_set_reg(c, WCE_REG_PC, CODE + 0x20);
    exit_reason = wce_core_run(c, 10);
    wce_core_exit_args(c, &a0, &a1);
    if (exit_reason != WCE_EXIT_FAULT || a0 != 0x00500000 || a1 != WCE_FAULT_WRITE) return fail("expected a fault");
    if (wce_core_reg(c, WCE_REG_PC) != CODE + 0x20) return fail("PC after fault");

    wce_core_free(c);
    printf("smoke: OK\n");
    return 0;
}
