//! coredll's C runtime: strings, printf/scanf, math, soft-float and division helpers, setjmp/longjmp, qsort,
//! stdio, codepage conversion. Owner: crt agent. Keep the pub signatures. Add submodules freely.
//!
//! Layout: pure engines (codepage, numparse, printf + fmtfloat, scanf, sort, intdiv, softfloat) are testable without
//! an Emu; the *_api / API files wrap them over guest memory.

use crate::api::ApiTable;
use crate::emu::Emu;
use crate::kernel::ThreadId;
use std::collections::HashMap;

pub mod codepage;
pub mod constants;
pub mod ctype;
pub mod fmtfloat;
pub mod intdiv;
pub mod numparse;
pub mod printf;
pub mod scanf;
pub mod softfloat;
pub mod sort;

mod convert;
mod fmtmsg;
mod math;
mod misc;
mod nls;
mod printf_api;
mod stdio;
mod stdio_fmt;
mod strings;
mod util;

#[cfg(test)]
mod audit_tests;
#[cfg(test)]
mod tests;

#[derive(Default)]
pub struct CrtState {
    /// strtok/wcstok continuation pointer per thread (0 = exhausted).
    strtok: HashMap<ThreadId, u32>,
    wcstok: HashMap<ThreadId, u32>,
    /// rand() seed per thread (absent = 1).
    rand: HashMap<ThreadId, u32>,
    /// Open stdio streams by FILE* address.
    files: HashMap<u32, stdio::CrtFile>,
    /// FILE* of stdin, stdout, stderr once `_getstdfilex` created them.
    std_files: [u32; 3],
}

pub fn init(emu: &mut Emu) {
    let _ = emu;
}

pub fn register(t: &mut ApiTable) {
    softfloat::register(t);
    intdiv::register(t);
    math::register(t);
    strings::register(t);
    convert::register(t);
    ctype::register(t);
    printf_api::register(t);
    misc::register(t);
    sort::register(t);
    stdio::register(t);
    nls::register(t);
    fmtmsg::register(t);
}
