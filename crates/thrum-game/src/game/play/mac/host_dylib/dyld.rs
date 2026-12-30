//! Dynamic loader calls shared by file and memory loading.

use std::ffi::{c_char, c_int, c_void};

pub(super) const RTLD_LOCAL: c_int = 0x4;
pub(super) const RTLD_NOW: c_int = 0x2;

#[expect(
    unsafe_code,
    reason = "macOS dyld loader calls are the narrow dynamic-library reload boundary"
)]
unsafe extern "C" {
    pub(super) fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    pub(super) fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    pub(super) fn dlerror() -> *const c_char;
}
