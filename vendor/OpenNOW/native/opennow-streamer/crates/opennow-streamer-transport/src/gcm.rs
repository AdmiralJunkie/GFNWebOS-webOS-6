//! gfn-webos: opens AES-GCM packets with the processor's own AES and PMULL instructions.
//!
//! Every video packet is encrypted, and in software each one cost the TV a large part of a core.

#[cfg(all(target_arch = "arm", target_os = "linux"))]
mod armv8 {
    use std::ffi::c_ulong;

    unsafe extern "C" {
        fn getauxval(kind: c_ulong) -> c_ulong;
        fn gfn_gcm_init(key: *mut HardwareGcm, bytes: *const u8, length: u32);
        fn gfn_gcm_open(
            key: *const HardwareGcm,
            iv: *const u8,
            aad: *const u8,
            aad_length: usize,
            data: *mut u8,
            length: usize,
            tag: *mut u8,
        );
    }

    const AT_HWCAP2: c_ulong = 26;
    const HWCAP2_AES: c_ulong = 1 << 0;
    const HWCAP2_PMULL: c_ulong = 1 << 1;

    /// A key made ready for use; `struct gcm_key` in `gcm_armv8.c`.
    #[derive(Clone)]
    #[repr(C, align(16))]
    pub(crate) struct HardwareGcm([u8; 320]);

    impl HardwareGcm {
        /// `None` when the processor lacks the instructions or `check` says the key's results are
        /// wrong, and the software has to do it.
        pub(crate) fn new(key: &[u8], check: impl FnOnce(&Self) -> bool) -> Option<Self> {
            let wanted = HWCAP2_AES | HWCAP2_PMULL;
            if !matches!(key.len(), 16 | 32) || unsafe { getauxval(AT_HWCAP2) } & wanted != wanted {
                return None;
            }
            let mut prepared = Self([0; 320]);
            // SAFETY: the processor has the instructions, and the sizes are the ones the C code uses.
            unsafe { gfn_gcm_init(&mut prepared, key.as_ptr(), key.len() as u32) };
            check(&prepared).then_some(prepared)
        }

        /// Decrypts `data` in place and returns the tag it should have come with. The result must
        /// not be used until that tag has been compared.
        pub(crate) fn open(&self, iv: &[u8; 12], aad: &[u8], data: &mut [u8]) -> [u8; 16] {
            let mut tag = [0; 16];
            // SAFETY: as above; every pointer comes with its slice's length.
            unsafe {
                gfn_gcm_open(
                    self,
                    iv.as_ptr(),
                    aad.as_ptr(),
                    aad.len(),
                    data.as_mut_ptr(),
                    data.len(),
                    tag.as_mut_ptr(),
                )
            };
            tag
        }
    }
}

#[cfg(not(all(target_arch = "arm", target_os = "linux")))]
mod armv8 {
    /// Never made on other systems.
    #[derive(Clone)]
    pub(crate) enum HardwareGcm {}

    impl HardwareGcm {
        pub(crate) fn new(_: &[u8], _: impl FnOnce(&Self) -> bool) -> Option<Self> {
            None
        }

        pub(crate) fn open(&self, _: &[u8; 12], _: &[u8], _: &mut [u8]) -> [u8; 16] {
            match *self {}
        }
    }
}

pub(crate) use armv8::HardwareGcm;
