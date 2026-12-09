// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 devgalib and Skiff contributors

//! Windows notification-area icon (Shell_NotifyIcon), with its own thread and
//! message loop so it keeps working while the main window is hidden. It also
//! drives the taskbar button's progress bar (ITaskbarList3) and shows toast
//! notifications (see `toast_windows`), falling back to the icon's balloons.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, GetDC, ReleaseDC, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS,
};
use windows_sys::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{Shell_NotifyIconW, NOTIFYICONDATAW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics, IsIconic, IsWindowVisible, PostMessageW,
    RegisterClassW, RegisterWindowMessageW, SendMessageW, SetForegroundWindow, SetMenuDefaultItem, ShowWindowAsync,
    TrackPopupMenu, TranslateMessage, HICON, ICONINFO, MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG, SM_CXSMICON,
    SW_RESTORE, SW_SHOW, TPM_BOTTOMALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CONTEXTMENU,
    WM_LBUTTONDBLCLK, WM_NULL, WM_USER, WNDCLASSW,
};

use super::{Shell, Tray, TrayView};

const NIM_ADD: u32 = 0;
const NIM_MODIFY: u32 = 1;
const NIM_DELETE: u32 = 2;
const NIM_SETVERSION: u32 = 4;
const NIF_MESSAGE: u32 = 0x01;
const NIF_ICON: u32 = 0x02;
const NIF_TIP: u32 = 0x04;
const NIF_INFO: u32 = 0x10;
const NIF_SHOWTIP: u32 = 0x80;
const NIIF_INFO: u32 = 0x01;
const NIIF_USER: u32 = 0x04;
const NIIF_LARGE_ICON: u32 = 0x20;
const NOTIFYICON_VERSION_4: u32 = 4;
const NIN_SELECT: u32 = WM_USER;
const NIN_KEYSELECT: u32 = WM_USER + 1;
const NIN_BALLOONUSERCLICK: u32 = WM_USER + 5;

const MSG_TRAY: u32 = WM_APP + 1;
const MSG_APPLY: u32 = WM_APP + 2;
const MSG_REMOVE: u32 = WM_APP + 3;
const CMD_OPEN: usize = 1;
const CMD_QUIT: usize = 2;

const TBPF_NOPROGRESS: i32 = 0;
const TBPF_NORMAL: i32 = 2;
const TBPF_PAUSED: i32 = 8;
const CLSID_TASKBAR_LIST: GUID = GUID::from_u128(0x56fdf344_fd6d_11d0_958a_006097c9a090);
const IID_ITASKBAR_LIST3: GUID = GUID::from_u128(0xea1afb91_9e28_4b86_90e9_9e9f8a5eefaf);

/// Work for the tray thread, posted from the watcher.
#[derive(Default)]
struct Pending {
    view: Option<TrayView>,
    balloons: VecDeque<(String, String)>,
}

struct State {
    shell: Arc<Shell>,
    hwnd: AtomicIsize,
    pending: Mutex<Pending>,
}

static STATE: OnceLock<Arc<State>> = OnceLock::new();

pub struct WinTray(Arc<State>);

impl Tray for WinTray {
    fn update(&self, view: &TrayView) {
        self.0.pending.lock().unwrap_or_else(|e| e.into_inner()).view = Some(view.clone());
        self.post();
    }

    fn notify(&self, title: &str, body: &str) {
        self.0.pending.lock().unwrap_or_else(|e| e.into_inner()).balloons.push_back((title.into(), body.into()));
        self.post();
    }

    fn remove(&self) {
        let hwnd = self.0.hwnd.load(Relaxed);
        if hwnd != 0 {
            // Synchronous: the icon is gone before the process exits.
            unsafe { SendMessageW(hwnd as HWND, MSG_REMOVE, 0, 0) };
        }
    }
}

impl WinTray {
    fn post(&self) {
        let hwnd = self.0.hwnd.load(Relaxed);
        if hwnd != 0 {
            unsafe { PostMessageW(hwnd as HWND, MSG_APPLY, 0, 0) };
        }
    }
}

pub fn start(shell: Arc<Shell>) -> Option<Box<dyn Tray>> {
    let state = Arc::new(State { shell, hwnd: AtomicIsize::new(0), pending: Mutex::new(Pending::default()) });
    STATE.set(state.clone()).ok()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new().name("skiff-tray".into()).spawn(move || unsafe { run(tx) }).ok()?;
    rx.recv().ok().filter(|ok| *ok)?;
    Some(Box::new(WinTray(state)))
}

/// Shows a hidden or minimized window and brings it to the front. Works from
/// any thread, also while eframe has stopped drawing the hidden window.
pub fn show_native(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    let hwnd = hwnd as HWND;
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindowAsync(hwnd, SW_RESTORE);
        } else if IsWindowVisible(hwnd) == 0 {
            ShowWindowAsync(hwnd, SW_SHOW);
        }
        SetForegroundWindow(hwnd);
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Copies `s` into a fixed UTF-16 field, cut to fit with a terminating zero.
fn fill(dst: &mut [u16], s: &str) {
    let mut n = 0;
    for (d, c) in dst.iter_mut().zip(s.encode_utf16()) {
        *d = c;
        n += 1;
    }
    let end = n.min(dst.len() - 1);
    if n >= dst.len() && end >= 1 {
        dst[end - 1] = '…' as u16;
    }
    dst[end] = 0;
}

unsafe fn run(ready: std::sync::mpsc::Sender<bool>) {
    let Some(state) = STATE.get().cloned() else {
        let _ = ready.send(false);
        return;
    };
    CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
    let hinst = GetModuleHandleW(std::ptr::null());
    let class = wide("SkiffTrayWindow");
    let wc =
        WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hinst, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
    RegisterClassW(&wc);
    // A hidden top-level window (not message-only), so it also receives the
    // "TaskbarCreated" broadcast after Explorer restarts.
    let hwnd = CreateWindowExW(
        0,
        class.as_ptr(),
        class.as_ptr(),
        0,
        0,
        0,
        0,
        0,
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        hinst,
        std::ptr::null(),
    );
    if hwnd.is_null() {
        let _ = ready.send(false);
        return;
    }
    state.hwnd.store(hwnd as isize, Relaxed);
    let toasts = crate::toast_windows::Toasts::new(state.shell.clone());
    let mut tray = TrayThread {
        hwnd,
        icon: std::ptr::null_mut(),
        balloon_icon: std::ptr::null_mut(),
        view: None,
        taskbar: taskbar_list(),
        toasts,
    };
    let added = tray.add();
    let _ = ready.send(added);
    if !added {
        return;
    }
    let taskbar_created = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
    let mut msg: MSG = std::mem::zeroed();
    while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
        if msg.hwnd == hwnd {
            match msg.message {
                MSG_APPLY => {
                    tray.apply(&state);
                    continue;
                }
                m if m == taskbar_created => {
                    tray.add();
                    continue;
                }
                _ => {}
            }
        }
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}

struct TrayThread {
    hwnd: HWND,
    icon: HICON,
    /// Kept for the shell to use while a notification is up.
    balloon_icon: HICON,
    view: Option<TrayView>,
    taskbar: *mut c_void,
    /// Real toasts; the icon's balloon is the fallback.
    toasts: Option<crate::toast_windows::Toasts>,
}

impl TrayThread {
    unsafe fn data(&self) -> NOTIFYICONDATAW {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = self.hwnd;
        nid.uID = 1;
        nid
    }

    unsafe fn add(&mut self) -> bool {
        let view = self.view.clone().unwrap_or_else(|| TrayView {
            title: "Skiff".into(),
            detail: "Ready to receive".into(),
            progress: None,
            paused: false,
            bytes: None,
        });
        self.set_icon(&view);
        let mut nid = self.data();
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        nid.uCallbackMessage = MSG_TRAY;
        nid.hIcon = self.icon;
        fill(&mut nid.szTip, &tooltip(&view));
        if Shell_NotifyIconW(NIM_ADD, &nid) == 0 {
            // Already there (Explorer kept it): update instead.
            Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
        nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        Shell_NotifyIconW(NIM_SETVERSION, &nid) != 0
    }

    unsafe fn set_icon(&mut self, view: &TrayView) {
        let size = GetSystemMetrics(SM_CXSMICON).clamp(16, 64) as u32;
        let new = make_icon(&super::tray_icon(size, view), size as i32);
        if !new.is_null() {
            if !self.icon.is_null() {
                DestroyIcon(self.icon);
            }
            self.icon = new;
        }
    }

    unsafe fn apply(&mut self, state: &State) {
        let (view, balloons) = {
            let mut p = state.pending.lock().unwrap_or_else(|e| e.into_inner());
            (p.view.take(), std::mem::take(&mut p.balloons))
        };
        if let Some(view) = view {
            let icon_changed = self.view.as_ref().map(icon_key) != Some(icon_key(&view));
            if icon_changed {
                self.set_icon(&view);
            }
            let mut nid = self.data();
            nid.uFlags = NIF_TIP | NIF_SHOWTIP | if icon_changed { NIF_ICON } else { 0 };
            nid.hIcon = self.icon;
            fill(&mut nid.szTip, &tooltip(&view));
            Shell_NotifyIconW(NIM_MODIFY, &nid);
            self.taskbar_progress(state, &view);
            *STATUS.lock().unwrap_or_else(|e| e.into_inner()) = Some(view.clone());
            self.view = Some(view);
        }
        for (title, body) in balloons {
            if self.toasts.as_mut().is_some_and(|t| t.show(&title, &body)) {
                continue;
            }
            let mut nid = self.data();
            nid.uFlags = NIF_INFO;
            fill(&mut nid.szInfoTitle, &title);
            fill(&mut nid.szInfo, if body.is_empty() { " " } else { &body });
            // Skiff's own icon at notification size; the plain info style if refused.
            if self.balloon_icon.is_null() {
                self.balloon_icon = make_icon(&crate::icon::render(32), 32);
            }
            nid.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON;
            nid.hBalloonIcon = self.balloon_icon;
            if Shell_NotifyIconW(NIM_MODIFY, &nid) == 0 {
                nid.dwInfoFlags = NIIF_INFO;
                nid.hBalloonIcon = std::ptr::null_mut();
                Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
        }
    }

    /// The taskbar button fills up like a progress bar while data moves.
    unsafe fn taskbar_progress(&self, state: &State, view: &TrayView) {
        let main = state.shell.hwnd.load(Relaxed);
        if self.taskbar.is_null() || main == 0 {
            return;
        }
        let vtbl = *(self.taskbar as *const *const usize);
        type SetValue = unsafe extern "system" fn(*mut c_void, HWND, u64, u64) -> i32;
        type SetState = unsafe extern "system" fn(*mut c_void, HWND, i32) -> i32;
        let set_value: SetValue = std::mem::transmute(*vtbl.add(9));
        let set_state: SetState = std::mem::transmute(*vtbl.add(10));
        match view.bytes {
            Some((done, total)) if total > 0 => {
                set_state(self.taskbar, main as HWND, if view.paused { TBPF_PAUSED } else { TBPF_NORMAL });
                set_value(self.taskbar, main as HWND, done, total);
            }
            _ => {
                set_state(self.taskbar, main as HWND, TBPF_NOPROGRESS);
            }
        }
    }
}

/// Redraw the icon only when the bar would look different (each 1/50).
fn icon_key(v: &TrayView) -> (Option<u32>, bool) {
    (v.progress.map(|p| (p * 50.0) as u32), v.paused)
}

fn tooltip(v: &TrayView) -> String {
    if v.progress.is_some() {
        format!("{}\n{}", v.title, v.detail)
    } else {
        format!("Skiff\n{}", v.detail)
    }
}

/// The shell's ITaskbarList3, or null when unavailable.
unsafe fn taskbar_list() -> *mut c_void {
    let mut p: *mut c_void = std::ptr::null_mut();
    if CoCreateInstance(&CLSID_TASKBAR_LIST, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &IID_ITASKBAR_LIST3, &mut p)
        != 0
        || p.is_null()
    {
        return std::ptr::null_mut();
    }
    let vtbl = *(p as *const *const usize);
    type HrInit = unsafe extern "system" fn(*mut c_void) -> i32;
    let hr_init: HrInit = std::mem::transmute(*vtbl.add(3));
    if hr_init(p) != 0 {
        return std::ptr::null_mut();
    }
    p
}

unsafe fn make_icon(rgba: &[u8], size: i32) -> HICON {
    let mut bi: BITMAPINFO = std::mem::zeroed();
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = size;
    bi.bmiHeader.biHeight = -size; // top-down
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB;
    let mut bits: *mut c_void = std::ptr::null_mut();
    let hdc = GetDC(std::ptr::null_mut());
    let color = CreateDIBSection(hdc, &bi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
    ReleaseDC(std::ptr::null_mut(), hdc);
    if color.is_null() || bits.is_null() {
        return std::ptr::null_mut();
    }
    let dst = std::slice::from_raw_parts_mut(bits as *mut u8, (size * size * 4) as usize);
    for (d, s) in dst.as_chunks_mut::<4>().0.iter_mut().zip(rgba.as_chunks::<4>().0) {
        *d = [s[2], s[1], s[0], s[3]];
    }
    let stride = ((size + 15) / 16 * 2) as usize;
    let mask_bits = vec![0u8; stride * size as usize];
    let mask = CreateBitmap(size, size, 1, 1, mask_bits.as_ptr() as *const c_void);
    let info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
    let icon = CreateIconIndirect(&info);
    DeleteObject(color);
    DeleteObject(mask);
    icon
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == MSG_REMOVE {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        Shell_NotifyIconW(NIM_DELETE, &nid);
        return 0;
    }
    if msg == MSG_TRAY {
        let Some(state) = STATE.get() else {
            return 0;
        };
        match (lparam as u32) & 0xffff {
            NIN_SELECT | NIN_KEYSELECT | WM_LBUTTONDBLCLK | NIN_BALLOONUSERCLICK => state.shell.show_window(),
            WM_CONTEXTMENU => menu(hwnd, state),
            _ => {}
        }
        return 0;
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn menu(hwnd: HWND, state: &State) {
    let m = CreatePopupMenu();
    if m.is_null() {
        return;
    }
    let open = wide("Open Skiff");
    let quit = wide("Quit Skiff");
    AppendMenuW(m, MF_STRING, CMD_OPEN, open.as_ptr());
    if let Some(v) = STATUS.lock().ok().and_then(|s| s.clone()) {
        let line = wide(&if v.progress.is_some() { format!("{} · {}", v.title, v.detail) } else { v.detail.clone() });
        AppendMenuW(m, MF_STRING | MF_GRAYED, 0, line.as_ptr());
    }
    AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
    AppendMenuW(m, MF_STRING, CMD_QUIT, quit.as_ptr());
    SetMenuDefaultItem(m, CMD_OPEN as u32, 0);
    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    // Required so the menu closes when clicking elsewhere.
    SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(
        m,
        TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
        pt.x,
        pt.y,
        0,
        hwnd,
        std::ptr::null(),
    );
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(m);
    match cmd as usize {
        CMD_OPEN => state.shell.show_window(),
        CMD_QUIT => state.shell.request_quit(),
        _ => {}
    }
}

/// The last view applied, for the menu's status line.
static STATUS: Mutex<Option<TrayView>> = Mutex::new(None);
