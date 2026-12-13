//! Interpreter speed. The small variants run in every `cargo test`; the full benchmark is ignored by default:
//!   cargo test --release -p wince-core --test bench -- --ignored --nocapture

mod common;
use common::*;
use std::time::Instant;

/// ARM: loop: ADD r1, r1, r0; LDR r3, [r2]; ADD r3, r3, #1; STR r3, [r2]; SUBS r0, r0, #1; BNE loop; SWI 0
fn arm_loop() -> Vec<u32> {
    vec![
        dp(ADD, false, 1, 1, op_sh(0, LSL, 0)),
        ldst_imm(true, false, true, true, false, 3, 2, 0),
        dp(ADD, false, 3, 3, op_imm(1, 0)),
        ldst_imm(false, false, true, true, false, 3, 2, 0),
        dp(SUB, true, 0, 0, op_imm(1, 0)),
        cond(0x1, b(false, CODE + 20, CODE)),
        0xef00_0000,
    ]
}

/// Thumb: loop: ADD r1, r0; LDR r3, [r2]; ADD r3, #1; STR r3, [r2]; SUB r0, #1; BNE loop; SWI 0
const THUMB_LOOP: [u16; 7] = [0x1809, 0x6813, 0x3301, 0x6013, 0x3801, 0xd1f9, 0xdf00];

fn measure(thumb_mode: bool, iters: u32) -> f64 {
    let mut c = setup();
    if thumb_mode {
        thumb(&mut c, &THUMB_LOOP);
    } else {
        arm(&mut c, &arm_loop());
    }
    c.set_reg(0, iters);
    c.set_reg(2, DATA);
    let t = Instant::now();
    let mut exit = EXIT_BUDGET;
    while exit == EXIT_BUDGET {
        exit = c.run(10_000_000);
    }
    assert_eq!(exit, EXIT_SWI);
    let secs = t.elapsed().as_secs_f64();
    let n = c.insn_count();
    assert_eq!(n, iters as u64 * 6);
    assert_eq!(c.reg(1), (iters as u64 * (iters as u64 + 1) / 2) as u32);
    assert_eq!(r32(&mut c, DATA), iters);
    n as f64 / secs / 1e6
}

#[test]
fn bench_small() {
    let a = measure(false, 100_000);
    let t = measure(true, 100_000);
    println!("small: ARM {a:.0} MIPS, Thumb {t:.0} MIPS");
}

#[test]
#[ignore]
fn bench_full() {
    for _ in 0..2 {
        let a = measure(false, 50_000_000);
        let t = measure(true, 50_000_000);
        println!("ARM loop {a:.0} MIPS, Thumb loop {t:.0} MIPS");
    }
}
