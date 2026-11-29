#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::sync::OnceLock;
    use tauri::Manager;
    use windows::core::w;
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        DIB_RGB_COLORS, HBITMAP,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        DefSubclassProc, ITaskbarList3, SetWindowSubclass, TaskbarList, THBF_DISABLED,
        THBF_ENABLED, THBN_CLICKED, THB_FLAGS, THB_ICON, THB_TOOLTIP, THUMBBUTTON,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIconIndirect, DestroyIcon, PostMessageW, RegisterWindowMessageW, HICON, ICONINFO,
        WM_APP, WM_COMMAND, WM_NCDESTROY,
    };

    const SUBCLASS_ID: usize = 0x414D_5442;
    const WM_INIT_THUMBBAR: u32 = WM_APP + 0x55;
    const WM_UPDATE_THUMBBAR: u32 = WM_APP + 0x56;
    const CMD_PREV: u32 = 1001;
    const CMD_TOGGLE: u32 = 1002;
    const CMD_NEXT: u32 = 1003;

    struct Icons {
        prev: HICON,
        play: HICON,
        pause: HICON,
        next: HICON,
    }

    struct SubclassCtx {
        app: tauri::AppHandle,
        taskbar_created_msg: u32,
        taskbar: Option<ITaskbarList3>,
        added: bool,
        playing: bool,
        has_track: bool,
        icons: Icons,
    }

    fn copy_tip(dst: &mut [u16; 260], text: &str) {
        dst.fill(0);
        for (i, ch) in text.encode_utf16().take(259).enumerate() {
            dst[i] = ch;
        }
    }

    unsafe fn make_glyph_icon(kind: u8) -> HICON {
        const W: usize = 24;
        const H: usize = 24;
        let mut pixels = vec![0u32; W * H];

        let mut blend_pixel = |x: i32, y: i32, cov: f32| {
            if x < 0 || y < 0 || x >= W as i32 || y >= H as i32 || cov <= 0.01 {
                return;
            }
            let a = (cov.clamp(0.0, 1.0) * 255.0).round() as u32;
            // Premultiplied BGRA pure white glyph for clear contrast in dark & light themes
            let c = a;
            let val = (a << 24) | (c << 16) | (c << 8) | c;
            let idx = (y as usize) * W + (x as usize);
            let old_a = (pixels[idx] >> 24) & 0xFF;
            if a > old_a {
                pixels[idx] = val;
            }
        };

        let fill_rect = |x0: f32, y0: f32, x1: f32, y1: f32, b: &mut dyn FnMut(i32, i32, f32)| {
            for y in 0..H as i32 {
                for x in 0..W as i32 {
                    let fx = x as f32 + 0.5;
                    let fy = y as f32 + 0.5;
                    if fx >= x0 && fx <= x1 && fy >= y0 && fy <= y1 {
                        b(x, y, 1.0);
                    }
                }
            }
        };

        // Signed distance-based crisp triangle rasterizer (point-in-triangle with 4x4 SSAA)
        let fill_tri = |ax: f32, ay: f32, bx: f32, by: f32, cx: f32, cy: f32, b: &mut dyn FnMut(i32, i32, f32)| {
            let edge = |px: f32, py: f32, x1: f32, y1: f32, x2: f32, y2: f32| -> f32 {
                (px - x1) * (y2 - y1) - (py - y1) * (x2 - x1)
            };
            for y in 0..H as i32 {
                for x in 0..W as i32 {
                    let mut hits = 0;
                    for sy in 0..4 {
                        for sx in 0..4 {
                            let px = x as f32 + (sx as f32 + 0.5) * 0.25;
                            let py = y as f32 + (sy as f32 + 0.5) * 0.25;
                            let e1 = edge(px, py, ax, ay, bx, by);
                            let e2 = edge(px, py, bx, by, cx, cy);
                            let e3 = edge(px, py, cx, cy, ax, ay);
                            if (e1 >= 0.0 && e2 >= 0.0 && e3 >= 0.0) || (e1 <= 0.0 && e2 <= 0.0 && e3 <= 0.0) {
                                hits += 1;
                            }
                        }
                    }
                    if hits > 0 {
                        b(x, y, hits as f32 / 16.0);
                    }
                }
            }
        };

        match kind {
            // Prev |<
            0 => {
                fill_rect(4.5, 5.5, 7.2, 18.5, &mut blend_pixel);
                fill_tri(8.2, 12.0, 18.5, 5.5, 18.5, 18.5, &mut blend_pixel);
            }
            // Play >
            1 => {
                fill_tri(7.0, 4.8, 19.2, 12.0, 7.0, 19.2, &mut blend_pixel);
            }
            // Pause ||
            2 => {
                fill_rect(6.2, 5.2, 10.2, 18.8, &mut blend_pixel);
                fill_rect(13.8, 5.2, 17.8, 18.8, &mut blend_pixel);
            }
            // Next >|
            _ => {
                fill_tri(5.5, 5.5, 15.8, 12.0, 5.5, 18.5, &mut blend_pixel);
                fill_rect(16.8, 5.5, 19.5, 18.5, &mut blend_pixel);
            }
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: W as i32,
                biHeight: -(H as i32), // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let Ok(hbm_color) = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            return HICON::default();
        };
        if !bits.is_null() {
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u32, W * H);
        }
        let mask_bytes = vec![0u8; (W * H) / 8];
        let hbm_mask: HBITMAP = CreateBitmap(W as i32, H as i32, 1, 1, Some(mask_bytes.as_ptr() as *const c_void));

        let ii = ICONINFO {
            fIcon: BOOL(1),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let icon = CreateIconIndirect(&ii).unwrap_or_default();
        let _ = DeleteObject(hbm_color);
        let _ = DeleteObject(hbm_mask);
        icon
    }

    fn build_buttons(ctx: &SubclassCtx) -> [THUMBBUTTON; 3] {
        let flags = if ctx.has_track { THBF_ENABLED } else { THBF_DISABLED };
        let mask = THB_ICON | THB_TOOLTIP | THB_FLAGS;

        let mut b_prev = THUMBBUTTON {
            dwMask: mask,
            iId: CMD_PREV,
            hIcon: ctx.icons.prev,
            dwFlags: flags,
            ..Default::default()
        };
        copy_tip(&mut b_prev.szTip, "Предыдущий трек");

        let mut b_toggle = THUMBBUTTON {
            dwMask: mask,
            iId: CMD_TOGGLE,
            hIcon: if ctx.playing { ctx.icons.pause } else { ctx.icons.play },
            dwFlags: flags,
            ..Default::default()
        };
        copy_tip(
            &mut b_toggle.szTip,
            if ctx.playing { "Пауза" } else { "Воспроизвести" },
        );

        let mut b_next = THUMBBUTTON {
            dwMask: mask,
            iId: CMD_NEXT,
            hIcon: ctx.icons.next,
            dwFlags: flags,
            ..Default::default()
        };
        copy_tip(&mut b_next.szTip, "Следующий трек");

        [b_prev, b_toggle, b_next]
    }

    unsafe fn ensure_taskbar(ctx: &mut SubclassCtx, hwnd: HWND) {
        if ctx.taskbar.is_none() {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            if let Ok(tb) = CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER) {
                if tb.HrInit().is_ok() {
                    ctx.taskbar = Some(tb);
                }
            }
        }
        let Some(ref tb) = ctx.taskbar else {
            return;
        };
        let buttons = build_buttons(ctx);
        if !ctx.added {
            if tb.ThumbBarAddButtons(hwnd, &buttons).is_ok() {
                ctx.added = true;
            }
        } else {
            let _ = tb.ThumbBarUpdateButtons(hwnd, &buttons);
        }
    }

    unsafe extern "system" fn subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _uid_subclass: usize,
        dw_ref_data: usize,
    ) -> LRESULT {
        let ctx_ptr = dw_ref_data as *mut SubclassCtx;
        if !ctx_ptr.is_null() {
            let ctx = &mut *ctx_ptr;
            if msg == ctx.taskbar_created_msg {
                ctx.added = false;
                ensure_taskbar(ctx, hwnd);
            } else if msg == WM_INIT_THUMBBAR {
                ensure_taskbar(ctx, hwnd);
            } else if msg == WM_UPDATE_THUMBBAR {
                ctx.playing = (wparam.0 & 1) != 0;
                ctx.has_track = (wparam.0 & 2) != 0;
                ensure_taskbar(ctx, hwnd);
            } else if msg == WM_COMMAND {
                let notify_code = ((wparam.0 >> 16) & 0xFFFF) as u32;
                let btn_id = (wparam.0 & 0xFFFF) as u32;
                if notify_code == THBN_CLICKED {
                    let cmd = match btn_id {
                        CMD_PREV => Some("prev"),
                        CMD_TOGGLE => Some("toggle"),
                        CMD_NEXT => Some("next"),
                        _ => None,
                    };
                    if let Some(c) = cmd {
                        if let Some(win) = ctx.app.get_webview_window("main") {
                            let js = format!("window.__amorikNativeCmd && window.__amorikNativeCmd('{c}', 0);");
                            let _ = win.eval(&js);
                        }
                    }
                    return LRESULT(0);
                }
            } else if msg == WM_NCDESTROY {
                let res = DefSubclassProc(hwnd, msg, wparam, lparam);
                let boxed = Box::from_raw(ctx_ptr);
                let _ = DestroyIcon(boxed.icons.prev);
                let _ = DestroyIcon(boxed.icons.play);
                let _ = DestroyIcon(boxed.icons.pause);
                let _ = DestroyIcon(boxed.icons.next);
                return res;
            }
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }

    static TASKBAR_MSG_ID: OnceLock<u32> = OnceLock::new();

    pub fn install(
        win: &tauri::WebviewWindow,
        app_handle: tauri::AppHandle,
        mut state_rx: tokio::sync::watch::Receiver<(bool, bool)>,
    ) {
        let Ok(raw_hwnd) = win.hwnd() else {
            return;
        };
        let hwnd = HWND(raw_hwnd.0);
        let hwnd_raw = hwnd.0 as isize;
        let taskbar_created_msg = *TASKBAR_MSG_ID
            .get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) });

        unsafe {
            let ctx = Box::new(SubclassCtx {
                app: app_handle.clone(),
                taskbar_created_msg,
                taskbar: None,
                added: false,
                playing: false,
                has_track: false,
                icons: Icons {
                    prev: make_glyph_icon(0),
                    play: make_glyph_icon(1),
                    pause: make_glyph_icon(2),
                    next: make_glyph_icon(3),
                },
            });
            let ctx_ptr = Box::into_raw(ctx);
            if SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, ctx_ptr as usize).as_bool() {
                let _ = PostMessageW(hwnd, WM_INIT_THUMBBAR, WPARAM(0), LPARAM(0));
            } else {
                let _ = Box::from_raw(ctx_ptr);
                return;
            }
        }

        tauri::async_runtime::spawn(async move {
            while state_rx.changed().await.is_ok() {
                let (playing, has_track) = *state_rx.borrow();
                let wp = (if playing { 1usize } else { 0 }) | (if has_track { 2usize } else { 0 });
                unsafe {
                    let _ = PostMessageW(
                        HWND(hwnd_raw as *mut c_void),
                        WM_UPDATE_THUMBBAR,
                        WPARAM(wp),
                        LPARAM(0),
                    );
                }
            }
        });
    }

    pub fn register_url_protocol() {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let exe_str = exe.to_string_lossy().to_string();
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let cmd_val = format!("\"{exe_str}\" \"%1\"");
        let _ = std::process::Command::new("reg.exe")
            .args([
                "add",
                r"HKCU\Software\Classes\amorikfm",
                "/ve",
                "/t",
                "REG_SZ",
                "/d",
                "URL:AmorikFM Protocol",
                "/f",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        let _ = std::process::Command::new("reg.exe")
            .args([
                "add",
                r"HKCU\Software\Classes\amorikfm",
                "/v",
                "URL Protocol",
                "/t",
                "REG_SZ",
                "/d",
                "",
                "/f",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        let _ = std::process::Command::new("reg.exe")
            .args([
                "add",
                r"HKCU\Software\Classes\amorikfm\DefaultIcon",
                "/ve",
                "/t",
                "REG_SZ",
                "/d",
                &format!("\"{exe_str}\",0"),
                "/f",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        let _ = std::process::Command::new("reg.exe")
            .args([
                "add",
                r"HKCU\Software\Classes\amorikfm\shell\open\command",
                "/ve",
                "/t",
                "REG_SZ",
                "/d",
                &cmd_val,
                "/f",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
}

#[cfg(windows)]
pub use imp::{install, register_url_protocol};

#[cfg(not(windows))]
pub fn install(
    _win: &tauri::WebviewWindow,
    _app_handle: tauri::AppHandle,
    _state_rx: tokio::sync::watch::Receiver<(bool, bool)>,
) {
}

#[cfg(not(windows))]
pub fn register_url_protocol() {}
