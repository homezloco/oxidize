//! Save persistence. localStorage on wasm (via the miniquad plugin registered
//! in index.html), a plain file on native.

#[cfg(target_arch = "wasm32")]
mod imp {
    const CAP: usize = 1 << 20; // 1 MiB save buffer
    static mut BUF: [u8; CAP] = [0; CAP];

    #[link(wasm_import_module = "env")]
    extern "C" {
        fn oxidation_save(ptr: *const u8, len: usize);
        fn oxidation_load(buf: *mut u8, cap: usize) -> usize;
        fn oxidation_clear();
    }

    pub fn save(data: &str) {
        unsafe { oxidation_save(data.as_ptr(), data.len()) }
    }

    pub fn load() -> Option<String> {
        unsafe {
            let buf = std::ptr::addr_of_mut!(BUF) as *mut u8;
            let n = oxidation_load(buf, CAP);
            if n == 0 {
                return None;
            }
            let bytes = std::slice::from_raw_parts(buf, n);
            Some(String::from_utf8_lossy(bytes).into_owned())
        }
    }

    pub fn clear() {
        unsafe { oxidation_clear() }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    const PATH: &str = "oxidation-save.ron";

    pub fn save(data: &str) {
        let _ = std::fs::write(PATH, data);
    }

    pub fn load() -> Option<String> {
        std::fs::read_to_string(PATH).ok()
    }

    pub fn clear() {
        let _ = std::fs::remove_file(PATH);
    }
}

pub use imp::*;
