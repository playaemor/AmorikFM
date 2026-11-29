use spotik_core::config::AppPaths;
use spotik_core::start_server;
use std::ffi::CStr;
use std::os::raw::c_char;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Mutex, OnceLock};

static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
static BOUND_PORT: AtomicU16 = AtomicU16::new(0);
static START_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

#[no_mangle]
pub extern "C" fn amorik_start_server(data_dir: *const c_char) -> u16 {
    let lock = START_LOCK.get_or_init(|| Mutex::new(()));
    let _guard = match lock.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };

    let existing = BOUND_PORT.load(Ordering::SeqCst);
    if existing > 0 {
        return existing;
    }

    if data_dir.is_null() {
        return 0;
    }
    let dir_str = unsafe {
        match CStr::from_ptr(data_dir).to_str() {
            Ok(s) => s.trim().to_string(),
            Err(_) => return 0,
        }
    };
    if dir_str.is_empty() {
        return 0;
    }

    let root = PathBuf::from(&dir_str);
    let _ = std::fs::create_dir_all(&root);
    let paths = AppPaths::from_data_dir(root);

    let rt = RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(4)
            .build()
            .expect("Failed to create Tokio runtime for AmorikFM iOS")
    });

    match rt.block_on(async { start_server(paths, Some("127.0.0.1".to_string()), Some(8765)).await }) {
        Ok((addr, _state, handle)) => {
            // Keep the server task alive permanently on the background Tokio runtime
            std::mem::forget(handle);
            let port = addr.port();
            BOUND_PORT.store(port, Ordering::SeqCst);
            port
        }
        Err(err) => {
            eprintln!("AmorikFM iOS start_server failed: {err:?}");
            0
        }
    }
}
