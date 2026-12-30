use super::{ComputeBackend, GpuMonitor, RecoveryError};
use async_trait::async_trait;
use std::ffi::{c_void, CStr};

#[link(name = "Metal", kind = "framework")]
unsafe extern "C" {
    fn MTLCreateSystemDefaultDevice() -> *mut c_void;
}
#[link(name = "objc")]
unsafe extern "C" {
    fn objc_release(object: *mut c_void);
}

fn sysctl<const N: usize>(name: &CStr) -> Option<[u8; N]> {
    let mut bytes = [0u8; N];
    let mut length = N;
    // SAFETY: a read-only query with a terminated key and a caller-owned byte buffer.
    let result = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            bytes.as_mut_ptr().cast(),
            &mut length,
            std::ptr::null_mut(),
            0,
        )
    };
    (result == 0 && length == N).then_some(bytes)
}

pub fn unified_memory_bytes() -> Option<u64> {
    sysctl(c"hw.memsize").map(u64::from_ne_bytes)
}

pub struct AppleSilicon {
    metal: bool,
}

impl Default for AppleSilicon {
    fn default() -> Self {
        // SAFETY: Metal's Create function returns a retained reference or nil.
        let device = unsafe { MTLCreateSystemDefaultDevice() };
        let metal = !device.is_null();
        if metal {
            unsafe { objc_release(device) };
        }
        Self {
            metal: metal && cfg!(target_arch = "aarch64"),
        }
    }
}

#[async_trait]
impl GpuMonitor for AppleSilicon {
    fn backend(&self) -> ComputeBackend {
        ComputeBackend::AppleMps
    }

    async fn available_vram_mb(&self) -> Result<u64, RecoveryError> {
        // Unified memory has no separate pool of free VRAM.
        Err(RecoveryError::QueryFailed)
    }

    fn unified_memory_ready(&self) -> Result<bool, RecoveryError> {
        if !self.metal {
            return Err(RecoveryError::MetalUnavailable);
        }
        match sysctl(c"kern.memorystatus_vm_pressure_level").map(u32::from_ne_bytes) {
            Some(1) => Ok(true),
            Some(2 | 4) => Ok(false),
            _ => Err(RecoveryError::QueryFailed),
        }
    }
}
