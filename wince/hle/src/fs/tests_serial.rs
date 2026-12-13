//! Serial / GPS tests: per-handle cursors, ring overrun, COMMTIMEOUTS planning and the retry decision.

use super::comm_api::is_gps_port;
use super::constants::*;
use super::serial::*;
use super::*;
use crate::emu::Config;
use crate::testing::fake_emu;

#[test]
fn per_handle_cursors() {
    let mut s = Serial::default();
    let a = s.open("COM2:", true);
    s.ring.push(b"$GPGGA,1*00\r\n");
    let b = s.open("COM2:", true);
    let other = s.open("COM1:", false);
    s.ring.push(b"$GPRMC,2*00\r\n");
    assert_eq!(s.available(a), Some(26));
    assert_eq!(s.available(b), Some(13));
    assert_eq!(s.available(other), Some(0));
    assert_eq!(s.read(a, 6), b"$GPGGA");
    assert_eq!(s.available(a), Some(20));
    assert_eq!(s.read(b, 100), b"$GPRMC,2*00\r\n");
    assert_eq!(s.available(b), Some(0));
    assert!(s.read(other, 10).is_empty());
    s.purge_rx(a);
    assert_eq!(s.available(a), Some(0));
    s.close(a);
    assert_eq!(s.available(a), None);
}

#[test]
fn ring_overrun() {
    let mut s = Serial::default();
    let a = s.open("COM1:", true);
    let chunk = vec![b'x'; GPS_RING_CAPACITY / 2 + 1];
    s.ring.push(&chunk);
    s.ring.push(&chunk);
    assert_eq!(s.available(a), Some(GPS_RING_CAPACITY as u64));
    let got = s.read(a, usize::MAX);
    assert_eq!(got.len(), GPS_RING_CAPACITY);
    assert_eq!(s.ports[&a].errors & CE_RXOVER, CE_RXOVER);
    assert_eq!(s.available(a), Some(0));
}

#[test]
fn timeout_plans() {
    // Polling: MAXDWORD interval, zero totals.
    assert_eq!(read_plan(&[MAXDWORD, 0, 0, 0, 0], 100), ReadPlan::Immediate);
    assert_eq!(read_plan(&[50, 10, 100, 0, 0], 0), ReadPlan::Immediate);
    // "Return on any byte or after the constant".
    assert_eq!(read_plan(&[MAXDWORD, MAXDWORD, 500, 0, 0], 100), ReadPlan::Wait { min_bytes: 1, timeout_ms: Some(500) });
    // No timeouts at all: wait for every byte.
    assert_eq!(read_plan(&[0, 0, 0, 0, 0], 64), ReadPlan::Wait { min_bytes: 64, timeout_ms: None });
    // Total timeout = multiplier * n + constant.
    assert_eq!(read_plan(&[0, 2, 100, 0, 0], 50), ReadPlan::Wait { min_bytes: 50, timeout_ms: Some(200) });
    // Interval timeout: returns once data has arrived.
    assert_eq!(read_plan(&[20, 0, 1000, 0, 0], 512), ReadPlan::Wait { min_bytes: 1, timeout_ms: Some(1000) });
    assert_eq!(read_plan(&[20, 0, 0, 0, 0], 512), ReadPlan::Wait { min_bytes: 1, timeout_ms: None });
    // Saturation.
    assert_eq!(read_plan(&[0, MAXDWORD - 1, 5, 0, 0], 10), ReadPlan::Wait { min_bytes: 10, timeout_ms: Some(MAXDWORD) });
}

#[test]
fn retry_steps() {
    let plan = ReadPlan::Wait { min_bytes: 1, timeout_ms: Some(500) };
    assert_eq!(read_step(plan, 0, false, 0.0), ReadStep::Block { min_bytes: 1, timeout_ms: Some(500) });
    assert_eq!(read_step(plan, 3, false, 0.0), ReadStep::Return);
    // Woken by data.
    assert_eq!(read_step(plan, 1, false, 120.0), ReadStep::Return);
    // Timed out with nothing: return (0 bytes).
    assert_eq!(read_step(plan, 0, true, 500.0), ReadStep::Return);
    // Spurious wake: block for the remaining time only.
    assert_eq!(read_step(plan, 0, false, 120.5), ReadStep::Block { min_bytes: 1, timeout_ms: Some(380) });
    assert_eq!(read_step(plan, 0, false, 600.0), ReadStep::Return);
    let forever = ReadPlan::Wait { min_bytes: 8, timeout_ms: None };
    assert_eq!(read_step(forever, 7, false, 1e9), ReadStep::Block { min_bytes: 8, timeout_ms: None });
    assert_eq!(read_step(ReadPlan::Immediate, 0, false, 0.0), ReadStep::Return);
}

#[test]
fn gps_port_selection() {
    assert!(is_gps_port(&[], "COM4:"));
    let ports = vec!["com2".to_string(), "COM7:".to_string()];
    assert!(is_gps_port(&ports, "COM2:"));
    assert!(is_gps_port(&ports, "COM7:"));
    assert!(!is_gps_port(&ports, "COM1:"));
}

#[test]
fn push_reaches_open_ports_through_emu() {
    let (mut emu, _) = fake_emu(Config::default());
    let early = emu.fs.serial.open("COM1:", true);
    push_gps_data(&mut emu, b"$GPGSV");
    let late = emu.fs.serial.open("COM1:", true);
    push_gps_data(&mut emu, b"$GPVTG");
    assert_eq!(emu.fs.serial.read(early, 64), b"$GPGSV$GPVTG");
    assert_eq!(emu.fs.serial.read(late, 64), b"$GPVTG");
    assert_eq!(default_dcb()[4..8], CBR_4800.to_le_bytes());
    assert_eq!(default_dcb()[0..4], (DCB_SIZE as u32).to_le_bytes());
}
