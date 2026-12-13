//! coredll's C runtime: strings, printf/scanf, math, soft-float and division helpers, setjmp/longjmp, qsort,
//! stdio, codepage conversion. Owner: crt agent. Keep the pub signatures. Add submodules freely.

use crate::api::ApiTable;
use crate::emu::Emu;

#[derive(Default)]
pub struct CrtState {}

pub fn init(emu: &mut Emu) {
    let _ = emu;
}

pub fn register(t: &mut ApiTable) {
    let _ = t;
}

/// Codepages: 949 (ANSI and OEM; 0 = CP_ACP and 1 = CP_OEMCP mean 949), 1252, 65001 (UTF-8).
pub mod codepage {
    pub fn decode(bytes: &[u8], codepage: u32) -> String {
        let _ = (bytes, codepage);
        todo!("codepage::decode")
    }
    /// Unmappable characters become '?'.
    pub fn encode(s: &str, codepage: u32) -> Vec<u8> {
        let _ = (s, codepage);
        todo!("codepage::encode")
    }
    pub fn is_lead_byte(b: u8, codepage: u32) -> bool {
        let _ = (b, codepage);
        todo!("codepage::is_lead_byte")
    }
}
