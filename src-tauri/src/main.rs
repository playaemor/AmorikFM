#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use spotik_core::config::AppPaths;
use spotik_core::start_server;
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

mod win_taskbar;

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
}

fn main() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Failed to initialize Tokio runtime");
    let rt_handle = rt.handle().clone();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            show_main_window(app);
            if let Some(link) = args.iter().find(|a| a.starts_with("amorikfm://")) {
                if let Some(st) = app.try_state::<std::sync::Arc<spotik_core::AppState>>() {
                    let st_c = st.inner().clone();
                    let link_c = link.clone();
                    tauri::async_runtime::spawn(async move {
                        *st_c.pending_deep_link.lock().await = Some(link_c);
                    });
                }
                if let Some(win) = app.get_webview_window("main") {
                    if let Ok(q) = serde_json::to_string(link) {
                        let _ = win.eval(&format!(
                            "window.__amorikOnDeepLink && window.__amorikOnDeepLink({q});"
                        ));
                    }
                }
            }
        }))
        .setup(move |app| {
            let paths = AppPaths::discover();
            let (addr, state, _handle) = rt_handle
                .block_on(async { start_server(paths, None, None).await })
                .expect("Failed to start AmorikFM backend server");

            app.manage(state);

            let port = addr.port();
            let local_url: url::Url = format!("http://127.0.0.1:{port}")
                .parse()
                .expect("Invalid local URL");

            let show_item = MenuItemBuilder::with_id("tray_show", "Открыть AmorikFM").build(app)?;
            let quit_item = MenuItemBuilder::with_id("tray_quit", "Выйти").build(app)?;
            let menu = MenuBuilder::new(app)
                .items(&[&show_item, &quit_item])
                .build()?;

            let mut tray_builder = TrayIconBuilder::with_id("amorik-tray")
                .menu(&menu)
                .tooltip("AmorikFM")
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "tray_show" => show_main_window(app),
                    "tray_quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        if let Some(win) = app.get_webview_window("main") {
                            let is_vis = win.is_visible().unwrap_or(false);
                            let is_min = win.is_minimized().unwrap_or(false);
                            if is_vis && !is_min {
                                let _ = win.hide();
                            } else {
                                show_main_window(app);
                            }
                        }
                    }
                });

            if let Some(icon) = app.default_window_icon().cloned() {
                tray_builder = tray_builder.icon(icon);
            }
            let _tray = tray_builder.build(app)?;

            let win = WebviewWindowBuilder::new(app, "main", WebviewUrl::External(local_url))
                .title("AmorikFM")
                .inner_size(1240.0, 820.0)
                .min_inner_size(400.0, 620.0)
                .center()
                .build()?;
            let st = app
                .state::<std::sync::Arc<spotik_core::AppState>>()
                .inner()
                .clone();
            if let Some(arg_link) = std::env::args().skip(1).find(|a| a.starts_with("amorikfm://"))
            {
                let st_dl = st.clone();
                tauri::async_runtime::spawn(async move {
                    *st_dl.pending_deep_link.lock().await = Some(arg_link);
                });
            }
            let (tb_tx, tb_rx) = tokio::sync::watch::channel((false, false));
            let st_tb = st.clone();
            tauri::async_runtime::spawn(async move {
                *st_tb.taskbar_tx.write().await = Some(tb_tx);
            });
            win_taskbar::register_url_protocol();
            win_taskbar::install(&win, app.handle().clone(), tb_rx);
            Ok(())
        })
        .on_window_event(move |window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let to_tray = window
                    .app_handle()
                    .try_state::<std::sync::Arc<spotik_core::AppState>>()
                    .and_then(|st| st.settings.try_read().ok().map(|s| s.minimize_to_tray))
                    .unwrap_or(true);
                if to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("Error running AmorikFM desktop app");
}
