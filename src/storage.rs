//! Save persistence keyed by string slot. localStorage on wasm (via the
//! miniquad plugin registered in index.html), one file per key on native.

#[cfg(target_arch = "wasm32")]
mod imp {
    const CAP: usize = 1 << 20; // 1 MiB save buffer
    static mut BUF: [u8; CAP] = [0; CAP];

    #[link(wasm_import_module = "env")]
    extern "C" {
        fn oxidation_save(kptr: *const u8, klen: usize, vptr: *const u8, vlen: usize);
        fn oxidation_load(kptr: *const u8, klen: usize, buf: *mut u8, cap: usize) -> usize;
        fn oxidation_clear(kptr: *const u8, klen: usize);
    }

    pub fn save(key: &str, data: &str) {
        unsafe { oxidation_save(key.as_ptr(), key.len(), data.as_ptr(), data.len()) }
    }

    pub fn load(key: &str) -> Option<String> {
        unsafe {
            let buf = std::ptr::addr_of_mut!(BUF) as *mut u8;
            let n = oxidation_load(key.as_ptr(), key.len(), buf, CAP);
            if n == 0 {
                return None;
            }
            let bytes = std::slice::from_raw_parts(buf, n);
            Some(String::from_utf8_lossy(bytes).into_owned())
        }
    }

    pub fn clear(key: &str) {
        unsafe { oxidation_clear(key.as_ptr(), key.len()) }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    fn path(key: &str) -> String {
        format!("oxidation-{key}.ron")
    }

    pub fn save(key: &str, data: &str) {
        let _ = std::fs::write(path(key), data);
    }

    pub fn load(key: &str) -> Option<String> {
        std::fs::read_to_string(path(key)).ok()
    }

    pub fn clear(key: &str) {
        let _ = std::fs::remove_file(path(key));
    }
}

pub use imp::*;
