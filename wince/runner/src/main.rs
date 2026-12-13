//! wince-run: headless native runner. Runs a CE exe over host directories, with fontdue text, PNG frame dumps,
//! NMEA replay and scripted taps, then prints a summary. See `wince-run --help`.

mod cli;
mod constants;
mod fonts;
mod frames;
mod gps;
mod hostfs;
#[cfg(test)]
mod hostfs_tests;
mod platform;
mod report;
mod storage;
mod profile;
mod tz;

use constants::*;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use wince_hle::{Config, Emu, InputEvent, PointerAction, StepResult};

/// Retired guest instructions so far.
fn insn_count(emu: &Emu) -> u64 {
    emu.core.insn_count()
}

fn storage_path(o: &cli::Options) -> PathBuf {
    if let Some(p) = &o.storage {
        return p.clone();
    }
    match o.frames.as_ref().and_then(|f| f.parent()) {
        Some(parent) => parent.join(STORAGE_FILE),
        None => PathBuf::from(STORAGE_FILE),
    }
}

/// (time in ms since start, event) for every tap: down at the tap time, up TAP_HOLD_MS later.
fn tap_events(taps: &[cli::Tap]) -> VecDeque<(f64, InputEvent)> {
    let mut v: Vec<(f64, InputEvent)> = taps
        .iter()
        .flat_map(|t| {
            let at = t.at_s * 1000.0;
            [
                (at, InputEvent::Pointer { action: PointerAction::Down, x: t.x, y: t.y }),
                (at + TAP_HOLD_MS, InputEvent::Pointer { action: PointerAction::Up, x: t.x, y: t.y }),
            ]
        })
        .collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v.into()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let o = match cli::parse(&args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("wince-run: {e}");
            std::process::exit(2);
        }
    };
    if o.help {
        print!("{}", cli::HELP);
        return;
    }
    std::process::exit(run(o));
}

fn run(o: cli::Options) -> i32 {
    let start = Instant::now();
    let fonts = fonts::Fonts::load(o.font.as_deref());
    let store = storage::Storage::open(storage_path(&o));
    let tz = o.tz.unwrap_or_else(tz::host_tz_offset_min);
    eprintln!("[info] runner: font {}, storage {}, tz {tz:+} min", fonts.source, store.path().display());
    let mut plat = platform::NativePlatform::new(start, tz, store, fonts, o.frames.clone(), o.frame_every, o.log_level);
    let shared = plat.shared.clone();

    let loaded = match profile::find(o.profile.as_deref(), &o.mounts) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("wince-run: {e}");
            return 2;
        }
    };
    if let Some(l) = &loaded {
        let name = l.profile.name.as_deref().unwrap_or("unnamed");
        eprintln!("[info] runner: device profile \"{name}\" from {}", l.path.display());
    }
    let wanted = match profile::resolve_mounts(loaded.as_ref(), &o.mounts, profile::ask_on_terminal) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("wince-run: {e}");
            return 2;
        }
    };
    let (exe, args) = match (&o.run, loaded.as_ref().and_then(|l| l.profile.autorun.as_ref())) {
        (Some(r), _) => (Some(r.clone()), o.args.clone()),
        (None, Some(a)) => (Some(a.exe.clone()), if o.args.is_empty() { a.args.clone() } else { o.args.clone() }),
        (None, None) => (None, o.args.clone()),
    };
    if exe.is_none() && o.list.is_empty() {
        eprintln!("wince-run: nothing to do: give --run EXE, --list CEPATH or a profile with autorun (try --help)");
        return 2;
    }

    let mut mounts = Vec::new();
    for (ce, dir) in &wanted {
        if !dir.is_dir() {
            eprintln!("wince-run: --mount {ce}: {} is not a directory", dir.display());
            return 2;
        }
        mounts.push((ce.clone(), plat.fs.add_root(dir.clone())));
    }
    let mut feed = match &o.gps_nmea {
        Some(p) => match gps::NmeaFeed::load(p) {
            Ok(f) => {
                eprintln!("[info] runner: {} NMEA epochs from {}", f.len(), p.display());
                Some(f)
            }
            Err(e) => {
                eprintln!("wince-run: --gps-nmea {e}");
                return 2;
            }
        },
        None => None,
    };

    let mut cfg = loaded.map_or_else(Config::default, |l| l.profile.config);
    if let Some((w, h)) = o.screen {
        (cfg.screen_width, cfg.screen_height) = (w, h);
    }
    cfg.trace_api |= o.trace_api;
    let mut emu = Emu::new(Box::new(plat), cfg);
    for (ce, id) in &mounts {
        if !emu.mount(ce, *id) {
            eprintln!("wince-run: cannot mount {ce}");
            return 2;
        }
    }
    for p in &o.list {
        report::print_listing(&mut emu, p);
    }
    let Some(exe) = &exe else { return 0 };
    eprintln!("[info] runner: run {exe}{}{args}", if args.is_empty() { "" } else { " " });
    if let Err(e) = emu.run_exe(exe, &args) {
        eprintln!("wince-run: cannot start {exe}: {e}");
        return 1;
    }

    let elapsed_ms = || start.elapsed().as_secs_f64() * 1000.0;
    let run_start_ms = elapsed_ms();
    let deadline_ms = run_start_ms + o.seconds * 1000.0;
    let mut taps = tap_events(&o.taps);
    let mut steps: u64 = 0;
    let reason;
    loop {
        let now = elapsed_ms();
        if now >= deadline_ms {
            reason = "wall-clock budget reached";
            break;
        }
        if let Some(f) = feed.as_mut() {
            for epoch in f.due(now - run_start_ms) {
                emu.push_gps(&epoch);
            }
        }
        while taps.front().is_some_and(|(t, _)| *t + run_start_ms <= now) {
            if let Some((_, ev)) = taps.pop_front() {
                emu.input(ev);
            }
        }
        if o.trace_from.is_some_and(|n| insn_count(&emu) >= n) {
            emu.cfg.trace_api = true;
        }
        let r = emu.step(STEP_BUDGET_MS);
        steps += 1;
        if o.max_insns.is_some_and(|m| insn_count(&emu) >= m) {
            reason = "instruction limit reached";
            break;
        }
        match r {
            StepResult::Exited => {
                reason = "process ended";
                break;
            }
            StepResult::Busy => {}
            StepResult::Idle => {
                let mut wake = emu.next_wake_ms().min(deadline_ms);
                if let Some((t, _)) = taps.front() {
                    wake = wake.min(*t + run_start_ms);
                }
                if let Some(t) = feed.as_ref().and_then(|f| f.next_due_ms()) {
                    wake = wake.min(t + run_start_ms);
                }
                let sleep = (wake - elapsed_ms()).clamp(0.0, MAX_IDLE_SLEEP_MS);
                if sleep > 0.0 {
                    std::thread::sleep(Duration::from_secs_f64(sleep / 1000.0));
                }
            }
        }
    }
    let run_secs = (elapsed_ms() - run_start_ms) / 1000.0;
    let insns = insn_count(&emu);
    let still_running = reason != "process ended";
    if still_running {
        emu.stop();
    }
    drop(emu);

    let s = shared.borrow();
    let mut frames_written = s.frames_written;
    if let (Some(dir), Some((w, h, rgba))) = (&o.frames, &s.frame) {
        match frames::write_png(&dir.join("last.png"), *w, *h, rgba) {
            Ok(()) => frames_written += 1,
            Err(e) => eprintln!("[warn] frames: last.png: {e}"),
        }
    }
    report::print_summary(&report::Summary {
        reason,
        still_running,
        run_secs,
        insns,
        steps,
        frames_written,
        shared: &s,
    });
    if s.crashes.is_empty() { 0 } else { 1 }
}
