//! Tests of the API glue's pure parts: registration, struct layouts, seeking, WAV parsing, WSADATA.

use super::audio::{riff_len, wav_duration_ms};
use super::constants::*;
use super::file_api::seek_target;
use super::guest::{by_handle_info_bytes, filetime_to_ms, ms_to_filetime};
use super::misc_api::{wsa_version, wsadata_bytes};
use super::VfsStat;
use crate::api::{self, ApiTable};

#[test]
fn every_owned_api_is_registered() {
    let mut t = ApiTable::default();
    super::register(&mut t);
    let owned = [
        "CeCreateDatabase", "CeDeleteDatabase", "CeFindFirstDatabase", "CeFindNextDatabase", "CeOidGetInfo",
        "CeOpenDatabase", "CeReadRecordProps", "CeSeekDatabase", "CeSetDatabaseInfo", "CeWriteRecordProps",
        "CopyFileW", "CreateDirectoryW", "CreateFileW", "DeleteFileW", "FindClose", "FindFirstFileW", "FindNextFileW",
        "FlushFileBuffers", "GetFileAttributesW", "GetFileInformationByHandle", "GetFileSize", "GetFileTime",
        "GetStoreInformation", "MessageBeep", "MoveFileW", "PlaySoundW", "PurgeComm", "ReadFile", "RegCloseKey",
        "RegCreateKeyExW", "RegDeleteKeyW", "RegDeleteValueW", "RegEnumKeyExW", "RegEnumValueW", "RegOpenKeyExW",
        "RegQueryValueExW", "RegSetValueExW", "SetCommMask", "SetCommState", "SetCommTimeouts", "SetEndOfFile",
        "SetFileAttributesW", "SetFilePointer", "SetFileTime", "SetupComm", "waveOutGetVolume", "waveOutSetVolume",
        "WriteFile",
        // Extras present in the CE ordinal table.
        "RemoveDirectoryW", "GetDiskFreeSpaceExW", "GetTempPathW", "GetCommState", "GetCommMask", "GetCommTimeouts",
        "ClearCommError", "EscapeCommFunction", "WaitCommEvent", "RegQueryInfoKeyW", "waveOutGetNumDevs",
        "GetCommModemStatus",
    ];
    for name in owned {
        assert!(t.get("coredll.dll", name).is_some(), "{name} not registered");
    }
    assert!(t.get("ws2.dll", "WSAStartup").is_some());
    assert!(t.get("ws2.dll", "WSACleanup").is_some());
    // Every coredll name we register exists in the CE ordinal table (so imports by ordinal resolve).
    let coredll = api::ordinals::ORDINAL_TABLES.iter().find(|(d, _)| *d == "coredll.dll").unwrap().1;
    for d in t.iter().filter(|d| d.dll == "coredll.dll") {
        assert!(coredll.iter().any(|(_, n)| *n == d.name), "{} not in coredll ordinals", d.name);
    }
}

#[test]
fn by_handle_layout() {
    assert_eq!(BY_HANDLE_INFO_SIZE, 56);
    let st = VfsStat { size: 0x2_0000_0010, attributes: FILE_ATTRIBUTE_READONLY, ..Default::default() };
    let b = by_handle_info_bytes(&st, 0xABCD);
    assert_eq!(b.len(), 56);
    let w = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    assert_eq!(w(0), FILE_ATTRIBUTE_READONLY);
    assert_eq!(w(28), VOLUME_SERIAL);
    assert_eq!((w(32), w(36)), (2, 0x10));
    assert_eq!(w(40), 1);
    assert_eq!((w(48), w(52)), (0xABCD, 0xABCD));
}

#[test]
fn filetimes() {
    assert_eq!(ms_to_filetime(0.0), 116_444_736_000_000_000);
    assert_eq!(filetime_to_ms(116_444_736_000_000_000 + 10_000), 1.0);
    assert_eq!(ms_to_filetime(-1e20), 0);
}

#[test]
fn seeking() {
    assert_eq!(seek_target(10, 100, 5, FILE_BEGIN, false), Ok(5));
    assert_eq!(seek_target(10, 100, -5, FILE_CURRENT, false), Ok(5));
    assert_eq!(seek_target(10, 100, -1, FILE_END, false), Ok(99));
    assert_eq!(seek_target(10, 100, 50, FILE_END, false), Ok(150));
    assert_eq!(seek_target(10, 100, -11, FILE_CURRENT, false), Err(ERROR_NEGATIVE_SEEK));
    assert_eq!(seek_target(0, 0, 0, 3, false), Err(ERROR_INVALID_PARAMETER));
    assert_eq!(seek_target(0, 0, 0x1_0000_0000, FILE_BEGIN, true), Ok(0x1_0000_0000));
}

#[test]
fn seeking_without_high_part_must_fit_32_bits() {
    // 0xFFFFFFFF itself is a valid position (the caller tells it apart from failure through GetLastError).
    assert_eq!(seek_target(0, 0, 0xFFFF_FFFF, FILE_BEGIN, false), Ok(0xFFFF_FFFF));
    // FILE_CURRENT from 0xFFFFFFF0 + 0x20 crosses 4 GiB: only legal with lpDistanceToMoveHigh.
    assert_eq!(seek_target(0xFFFF_FFF0, 0, 0x20, FILE_CURRENT, false), Err(ERROR_INVALID_PARAMETER));
    assert_eq!(seek_target(0xFFFF_FFF0, 0, 0x20, FILE_CURRENT, true), Ok(0x1_0000_0010));
    // FILE_END of a > 4 GiB file without a high part.
    assert_eq!(seek_target(0, 0x1_2000_0000, -1, FILE_END, false), Err(ERROR_INVALID_PARAMETER));
    // Big negative 64-bit distance from the end.
    assert_eq!(seek_target(0, 0x1_0000_0000, -0x1_0000_0000, FILE_END, true), Ok(0));
}

fn wav(data_len: u32, byte_rate: u32) -> Vec<u8> {
    let mut v = b"RIFF".to_vec();
    v.extend((36 + data_len).to_le_bytes());
    v.extend(b"WAVEfmt ");
    v.extend(16u32.to_le_bytes());
    v.extend(1u16.to_le_bytes()); // PCM
    v.extend(1u16.to_le_bytes()); // mono
    v.extend((byte_rate / 2).to_le_bytes()); // sample rate
    v.extend(byte_rate.to_le_bytes());
    v.extend(2u16.to_le_bytes());
    v.extend(16u16.to_le_bytes());
    v.extend(b"data");
    v.extend(data_len.to_le_bytes());
    v.extend(vec![0u8; data_len as usize]);
    v
}

#[test]
fn wav_parsing() {
    let w = wav(32000, 16000);
    assert_eq!(riff_len(&w[..8]), Some(w.len()));
    assert_eq!(wav_duration_ms(&w), Some(2000.0));
    assert_eq!(riff_len(b"RIFX0000"), None);
    assert_eq!(wav_duration_ms(b"RIFF\0\0\0\0WAVE"), None);
    assert_eq!(wav_duration_ms(&wav(100, 0)), None);
}

#[test]
fn wsadata() {
    assert_eq!(wsa_version(0x0202), Some(0x0202));
    assert_eq!(wsa_version(0x0101), Some(0x0101));
    assert_eq!(wsa_version(0x0303), Some(0x0202));
    assert_eq!(wsa_version(0x0100), None);
    let b = wsadata_bytes(0x0101);
    assert_eq!(b.len(), 400);
    assert_eq!(&b[0..4], &[1, 1, 2, 2]);
    assert_eq!(&b[4..15], b"WinSock 2.0");
    assert_eq!(WSADATA_OFF_STATUS, 261);
    assert_eq!(&b[261..268], b"Running");
    assert_eq!(WSADATA_OFF_MAXSOCK, 390);
    assert_eq!(u16::from_le_bytes([b[390], b[391]]), 100);
    assert_eq!(WSADATA_OFF_VENDOR, 396);
}
