//! Console output: directory listings and the end-of-run summary.

use crate::platform::{Shared, state_name};
use wince_hle::Emu;
use wince_hle::platform::HostEvent;

pub fn print_listing(emu: &mut Emu, ce_path: &str) {
    match emu.list_dir(ce_path) {
        None => println!("{ce_path}: not found"),
        Some(v) => {
            println!("{ce_path}: {} entries", v.len());
            for e in v {
                if e.is_dir {
                    println!("  {:>12}  {}\\", "<DIR>", e.name);
                } else {
                    println!("  {:>12}  {}", e.size, e.name);
                }
            }
        }
    }
}

pub struct Summary<'a> {
    pub reason: &'a str,
    pub still_running: bool,
    pub run_secs: f64,
    pub insns: u64,
    pub steps: u64,
    pub frames_written: u32,
    pub shared: &'a Shared,
}

pub fn print_summary(s: &Summary) {
    let sh = s.shared;
    println!("==== wince-run summary ====");
    println!("stopped:     {}", s.reason);
    match &sh.last_state {
        Some((st, detail)) => println!("last state:  {} {}", state_name(*st), detail),
        None => println!("last state:  (none reported)"),
    }
    if s.still_running {
        println!("             (the process was still running and was stopped by the runner)");
    }
    let mips = if s.run_secs > 0.0 { s.insns as f64 / s.run_secs / 1e6 } else { 0.0 };
    println!("time:        {:.2} s, {} steps", s.run_secs, s.steps);
    println!("guest insns: {} ({mips:.2} MIPS)", s.insns);
    println!("presents:    {} ({} PNG written)", sh.presents, s.frames_written);
    println!("sounds:      {}", sh.sounds);
    let lc = sh.log_counts;
    println!("log lines:   debug {} info {} warn {} error {}", lc[0], lc[1], lc[2], lc[3]);
    if let Some((mips, frames, api)) = sh.last_stats {
        println!("hle stats:   {api} API calls, {frames} frames, {mips:.2} MIPS (as reported by the emulator)");
    }
    for c in &sh.crashes {
        if let HostEvent::Crash { reason, pc, regs, backtrace } = c {
            println!("---- crash: {reason}");
            println!("pc = {pc:#010x}  cpsr = {:#010x}", regs[16]);
            for row in 0..4 {
                let line: Vec<String> = (0..4).map(|i| row * 4 + i).map(|r| format!("r{r:<2}= {:#010x}", regs[r])).collect();
                println!("  {}", line.join("  "));
            }
            if !backtrace.is_empty() {
                println!("backtrace:");
                for b in backtrace {
                    println!("  {b}");
                }
            }
        }
    }
}
