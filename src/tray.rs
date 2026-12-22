use std::path::PathBuf;
use tokio::sync::watch;

#[cfg(windows)]
pub struct SingleInstanceGuard(windows::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

#[cfg(not(windows))]
pub struct SingleInstanceGuard;

#[cfg(windows)]
pub fn acquire_single_instance() -> Option<SingleInstanceGuard> {
    use windows::core::w;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;

    let handle = unsafe { CreateMutexW(None, true, w!("Local\\CompanionServerMutex")) }.ok()?;
    let last_err = unsafe { GetLastError() };
    if last_err == ERROR_ALREADY_EXISTS {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(handle);
        }
        return None;
    }
    Some(SingleInstanceGuard(handle))
}

#[cfg(not(windows))]
pub fn acquire_single_instance() -> Option<SingleInstanceGuard> {
    Some(SingleInstanceGuard)
}

#[cfg(windows)]
pub fn is_autostart_enabled() -> bool {
    use windows::core::w;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
    };

    let mut hkey = HKEY::default();
    if unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Run"),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
    }
    .is_err()
    {
        return false;
    }
    let mut size: u32 = 0;
    let exists = unsafe {
        RegQueryValueExW(hkey, w!("Companion"), None, None, None, Some(&mut size)).is_ok()
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    exists
}

#[cfg(not(windows))]
pub fn is_autostart_enabled() -> bool {
    false
}

#[cfg(windows)]
pub fn set_autostart(enabled: bool) -> Result<(), String> {
    use windows::core::w;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    };

    let mut hkey = HKEY::default();
    let res = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Run"),
            Some(0),
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
    };
    if res.is_err() {
        return Err("Nao foi possivel abrir a chave Run no registro".to_string());
    }

    let result = if enabled {
        let exe = std::env::current_exe()
            .map_err(|e| format!("Falha ao obter caminho do executavel: {e}"))?;
        let cmd = format!("\"{}\" serve --autostart", exe.display());
        let wide: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = unsafe {
            std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2)
        };
        let st = unsafe { RegSetValueExW(hkey, w!("Companion"), Some(0), REG_SZ, Some(bytes)) };
        if st.is_ok() {
            Ok(())
        } else {
            Err(format!("Falha ao gravar autostart: {st:?}"))
        }
    } else {
        let _ = unsafe { RegDeleteValueW(hkey, w!("Companion")) };
        Ok(())
    };

    unsafe {
        let _ = RegCloseKey(hkey);
    }
    result
}

#[cfg(not(windows))]
pub fn set_autostart(_enabled: bool) -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
pub fn run_tray_loop(port: u16, root: PathBuf, shutdown_tx: watch::Sender<bool>) {
    use std::ffi::c_void;
    use std::sync::Mutex;

    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_ERROR, NIIF_INFO,
        NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
        DispatchMessageW, GetCursorPos, GetMessageW, LoadIconW, PostMessageW, PostQuitMessage,
        RegisterClassW, SetForegroundWindow, TrackPopupMenu, TranslateMessage, CW_USEDEFAULT,
        IDI_APPLICATION, MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, TPM_BOTTOMALIGN,
        TPM_LEFTALIGN, WM_APP, WM_COMMAND, WM_DESTROY, WM_LBUTTONDBLCLK, WM_RBUTTONUP,
        WNDCLASSW, WS_OVERLAPPEDWINDOW,
    };

    const WM_TRAY: u32 = WM_APP + 1;
    const WM_TRAY_BALLOON: u32 = WM_APP + 2;
    const ID_OPEN: usize = 1001;
    const ID_CONNECT: usize = 1002;
    const ID_AUTOSTART: usize = 1003;
    const ID_EXIT: usize = 1004;

    struct TrayCtx {
        port: u16,
        root: PathBuf,
        shutdown_tx: watch::Sender<bool>,
    }

    static TRAY_CTX: std::sync::OnceLock<TrayCtx> = std::sync::OnceLock::new();
    static PENDING_BALLOON: std::sync::OnceLock<Mutex<Option<(String, String, bool)>>> =
        std::sync::OnceLock::new();

    fn copy_wide(dst: &mut [u16], text: &str) {
        let limit = dst.len().saturating_sub(1);
        let mut iter = text.encode_utf16();
        for slot in dst.iter_mut().take(limit) {
            if let Some(ch) = iter.next() {
                *slot = ch;
            } else {
                *slot = 0;
                break;
            }
        }
        if let Some(last) = dst.last_mut() {
            *last = 0;
        }
    }

    fn show_balloon(hwnd: HWND, title: &str, body: &str, is_error: bool) {
        let mut nid = NOTIFYICONDATAW::default();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_INFO;
        nid.dwInfoFlags = if is_error { NIIF_ERROR } else { NIIF_INFO };
        copy_wide(&mut nid.szInfoTitle, title);
        copy_wide(&mut nid.szInfo, body);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_TRAY => {
                let ev = (lparam.0 & 0xFFFF) as u32;
                if ev == WM_LBUTTONDBLCLK {
                    if let Some(ctx) = TRAY_CTX.get() {
                        let url = format!("http://localhost:{}", ctx.port);
                        let _ = crate::launcher::open_with_shell(&url);
                    }
                    return LRESULT(0);
                }
                if ev == WM_RBUTTONUP {
                    if let Ok(menu) = CreatePopupMenu() {
                        let _ = AppendMenuW(menu, MF_STRING, ID_OPEN, w!("Abrir Companion"));
                        let _ = AppendMenuW(
                            menu,
                            MF_STRING,
                            ID_CONNECT,
                            w!("Conectar celular (USB)"),
                        );
                        let auto_flags = if is_autostart_enabled() {
                            MF_STRING | MF_CHECKED
                        } else {
                            MF_STRING | MF_UNCHECKED
                        };
                        let _ = AppendMenuW(
                            menu,
                            auto_flags,
                            ID_AUTOSTART,
                            w!("Iniciar com o Windows"),
                        );
                        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                        let _ = AppendMenuW(menu, MF_STRING, ID_EXIT, w!("Sair"));

                        let mut pt = POINT::default();
                        let _ = GetCursorPos(&mut pt);
                        let _ = SetForegroundWindow(hwnd);
                        let _ = TrackPopupMenu(
                            menu,
                            TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                            pt.x,
                            pt.y,
                            None,
                            hwnd,
                            None,
                        );
                        let _ = DestroyMenu(menu);
                    }
                    return LRESULT(0);
                }
                LRESULT(0)
            }
            WM_TRAY_BALLOON => {
                if let Some(mutex) = PENDING_BALLOON.get() {
                    if let Ok(mut guard) = mutex.lock() {
                        if let Some((title, body, is_err)) = guard.take() {
                            show_balloon(hwnd, &title, &body, is_err);
                        }
                    }
                }
                LRESULT(0)
            }
            WM_COMMAND => {
                let cmd_id = wparam.0 & 0xFFFF;
                if let Some(ctx) = TRAY_CTX.get() {
                    match cmd_id {
                        ID_OPEN => {
                            let url = format!("http://localhost:{}", ctx.port);
                            let _ = crate::launcher::open_with_shell(&url);
                        }
                        ID_CONNECT => {
                            let root = ctx.root.clone();
                            let port = ctx.port;
                            let hwnd_raw = hwnd.0 as isize;
                            std::thread::spawn(move || {
                                let (title, body, is_err) =
                                    match crate::adb::connect_device(&root, port) {
                                        Ok(msg) => ("Companion".to_string(), msg, false),
                                        Err(err) => ("Companion - USB".to_string(), err, true),
                                    };
                                let mutex = PENDING_BALLOON.get_or_init(|| Mutex::new(None));
                                if let Ok(mut guard) = mutex.lock() {
                                    *guard = Some((title, body, is_err));
                                }
                                let _ = PostMessageW(
                                    Some(HWND(hwnd_raw as *mut c_void)),
                                    WM_TRAY_BALLOON,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            });
                        }
                        ID_AUTOSTART => {
                            let next = !is_autostart_enabled();
                            if let Err(err) = set_autostart(next) {
                                show_balloon(hwnd, "Companion", &err, true);
                            }
                        }
                        ID_EXIT => {
                            let _ = ctx.shutdown_tx.send(true);
                            PostQuitMessage(0);
                        }
                        _ => {}
                    }
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                if let Some(ctx) = TRAY_CTX.get() {
                    let _ = ctx.shutdown_tx.send(true);
                }
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    let _ = TRAY_CTX.set(TrayCtx {
        port,
        root,
        shutdown_tx,
    });

    unsafe {
        let Ok(hinstance) = GetModuleHandleW(None) else {
            return;
        };
        let class_name = w!("CompanionTrayWindow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let Ok(hwnd) = CreateWindowExW(
            Default::default(),
            class_name,
            w!("Companion"),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            0,
            0,
            None,
            None,
            Some(hinstance.into()),
            None,
        ) else {
            return;
        };

        let mut nid = NOTIFYICONDATAW::default();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
        copy_wide(&mut nid.szTip, &format!("Companion (localhost:{port})"));
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

#[cfg(not(windows))]
pub fn run_tray_loop(_port: u16, _root: PathBuf, shutdown_tx: watch::Sender<bool>) {
    let _ = shutdown_tx.send(true);
}
