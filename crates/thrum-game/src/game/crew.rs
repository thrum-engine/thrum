//! A host chooses the simulation budget once, before the first scene starts.
//! Only the policy crosses into the deterministic runtime.
use thrum_core::sim::{CrewPolicy, CrewSide};

/// The only scheduling choice carried across a native code edit. A
/// recording or a match image always uses the receiving host's budget.
#[derive(Clone, Copy, Debug, serde::Deserialize, serde::Serialize)]
pub(super) enum Side {
    First,
    Second,
}

pub(super) fn interactive(side: Option<Side>) -> CrewPolicy {
    let beside = side.map(|side| match side {
        Side::First => CrewSide::First,
        Side::Second => CrewSide::Second,
    });
    CrewPolicy::Interactive {
        performance_cores: performance_cores(),
        beside,
    }
}

#[cfg(target_vendor = "apple")]
#[expect(
    unsafe_code,
    reason = "Darwin exposes the performance-core count through sysctlbyname"
)]
fn performance_cores() -> usize {
    use std::ffi::{c_char, c_int, c_void};
    unsafe extern "C" {
        fn sysctlbyname(
            name: *const c_char,
            old: *mut c_void,
            old_len: *mut usize,
            new: *mut c_void,
            new_len: usize,
        ) -> c_int;
    }
    let mut cores = 0_i32;
    let mut length = size_of_val(&cores);
    // SAFETY: the name is NUL terminated, the writable output has exactly
    // length bytes, and no new value is supplied. Darwin retains no pointers.
    let result = unsafe {
        sysctlbyname(
            c"hw.perflevel0.physicalcpu".as_ptr(),
            (&raw mut cores).cast(),
            &raw mut length,
            std::ptr::null_mut(),
            0,
        )
    };
    if result == 0 && length == size_of_val(&cores) {
        usize::try_from(cores).unwrap_or(0)
    } else {
        // An unknown Apple topology is never a reason to spin on efficiency cores.
        0
    }
}

#[cfg(all(not(target_vendor = "apple"), not(target_arch = "wasm32")))]
fn performance_cores() -> usize {
    std::thread::available_parallelism().map_or(0, usize::from)
}

#[cfg(target_arch = "wasm32")]
fn performance_cores() -> usize {
    0
}

#[cfg(test)]
mod tests {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[test]
    fn native_budget_uses_the_performance_cluster() {
        let reply = std::process::Command::new("/usr/sbin/sysctl")
            .args(["-n", "hw.perflevel0.physicalcpu"])
            .output()
            .unwrap();
        assert!(reply.status.success());
        let count = std::str::from_utf8(&reply.stdout)
            .unwrap()
            .trim()
            .parse::<usize>()
            .unwrap();
        assert_eq!(super::performance_cores(), count);
        assert!(count > 0);
    }
}
