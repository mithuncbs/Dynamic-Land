//! The taskbar's own Control Panel: its own window and thread, apart from the island.
use crate::controls::{audio::Audio, display::{Display, Screen}, system};
use std::sync::atomic::{AtomicIsize, Ordering::SeqCst};
use windows::Win32::{Foundation::*, Graphics::{Dwm::*, Gdi::*}};
use windows::Win32::System::{Com::*, Power::SetSuspendState};
use windows::Win32::UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*};
use windows::core::w;

static OPEN: AtomicIsize = AtomicIsize::new(0);
static CLOSED_AT: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

#[derive(Clone, Copy)]
enum Act { Bright(Screen), Volume, Mute, Mic, Open(&'static str), Keys(&'static [u16]), Sleep, Power(&'static str) }
struct Row { act: Act, label: String, value: Option<f32>, at: RECT }
struct Panel { rows: Vec<Row>, display: Display, audio: Option<Audio>, focus: usize, confirm: Option<usize>, note: String, scale: f32 }

/// A click on the dock's button: opens, or closes what is open.
pub fn toggle() {
    let open = OPEN.load(SeqCst);
    if open != 0 {
        let _ = unsafe { PostMessageW(Some(HWND(open as _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        return;
    }
    // The click that took the focus away has just closed it.
    if CLOSED_AT.lock().is_ok_and(|t| t.is_some_and(|t| t.elapsed().as_millis() < 300)) || OPEN.swap(-1, SeqCst) != 0 {
        return;
    }
    std::thread::spawn(|| unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        run();
        OPEN.store(0, SeqCst);
        CoUninitialize();
    });
}

fn build() -> Panel {
    let mut display = Display::new();
    let mut rows = Vec::new();
    let mut add = |act, label: &str, value| rows.push(Row { act, label: label.into(), value, at: RECT::default() });
    for (i, s) in display.screens().into_iter().enumerate() {
        display.choose(s);
        let name = match s { Screen::BuiltIn => "Built-in display".to_string(), Screen::External(n) => display.name(n) };
        add(Act::Bright(s), &format!("{} {name}", i + 1), display.brightness());
    }
    let audio = Audio::new().ok();
    if let Some((v, muted)) = audio.as_ref().and_then(|a| a.volume()) {
        add(Act::Volume, "Volume", Some(v));
        add(Act::Mute, if muted { "Unmute speaker" } else { "Mute speaker" }, None);
    }
    if let Some(m) = audio.as_ref().and_then(|a| a.mic_muted()) {
        add(Act::Mic, if m { "Unmute microphone" } else { "Mute microphone" }, None);
    }
    for (label, to) in [("Display settings", "ms-settings:display"), ("Night light", "ms-settings:nightlight"), ("Sound devices", "ms-settings:sound"), ("Wi-Fi & network", "ms-settings:network"), ("Bluetooth", "ms-settings:bluetooth"), ("Airplane mode", "ms-settings:network-airplanemode"), ("Power & battery", "ms-settings:powersleep"), ("Personalization", "ms-settings:personalization"), ("Accessibility", "ms-settings:easeofaccess"), ("High contrast", "ms-settings:easeofaccess-highcontrast"), ("Magnifier", "magnify.exe"), ("Narrator", "narrator.exe"), ("On-screen keyboard", "osk.exe"), ("Task Manager", "taskmgr.exe"), ("File Explorer", "explorer.exe"), ("All settings", "ms-settings:")] {
        add(Act::Open(to), label, None);
    }
    add(Act::Keys(&[0x5B, 0x09]), "Task View", None);
    add(Act::Sleep, "Sleep", None);
    add(Act::Power("/r"), "Restart", None);
    add(Act::Power("/s"), "Shut down", None);
    let missing = display.screens().is_empty();
    let note = if missing { "No display here accepts brightness control." } else { "Unlisted displays don’t support brightness control." };
    Panel { rows, display, audio, focus: 0, confirm: None, note: note.into(), scale: 1.0 }
}

/// Sliders take a full line, everything else half of one. Returns the height.
fn arrange(p: &mut Panel) -> i32 {
    let s = |v: i32| (v as f32 * p.scale) as i32;
    let (mut y, mut col) = (12, 0);
    for r in &mut p.rows {
        let wide = r.value.is_some();
        if wide && col == 1 { y += 36; col = 0; }
        let x = 12 + col * 172;
        let h = if wide { 46 } else { 32 };
        r.at = RECT { left: s(x), top: s(y), right: s(x + if wide { 336 } else { 164 }), bottom: s(y + h) };
        if wide { y += 50 } else if col == 1 { y += 36; col = 0 } else { col = 1 }
    }
    s(y + if col == 1 { 36 } else { 0 } + 30)
}

unsafe fn run() {
    unsafe {
        let class = w!("DynamicLandPanel");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: class, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() });
        let mut p = Box::new(build());
        let Ok(hwnd) = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED, class, w!("Control Panel"), WS_POPUP, 0, 0, 1, 1, None, None, None, None) else { return };
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut *p as *mut Panel as isize);
        OPEN.store(hwnd.0 as isize, SeqCst);
        place(hwnd, &mut p);
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 240, LWA_ALPHA);
        let round = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as _, 4);
        let _ = AnimateWindow(hwnd, 120, AW_BLEND);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            DispatchMessageW(&m);
        }
    }
}

/// Bottom right of the primary monitor's work area.
unsafe fn place(hwnd: HWND, p: &mut Panel) {
    unsafe {
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut info);
        let a = info.rcWork;
        let _ = SetWindowPos(hwnd, None, a.left, a.top, 1, 1, SWP_NOZORDER | SWP_NOACTIVATE);
        p.scale = GetDpiForWindow(hwnd) as f32 / 96.0;
        let h = arrange(p);
        let width = (360.0 * p.scale) as i32;
        let _ = SetWindowPos(hwnd, None, a.right - width - 8, (a.bottom - h - 8).max(a.top), width, h, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

unsafe fn paint(hwnd: HWND, p: &Panel) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let screen = BeginPaint(hwnd, &mut ps);
        let mut all = RECT::default();
        let _ = GetClientRect(hwnd, &mut all);
        let dc = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, all.right, all.bottom);
        let old = SelectObject(dc, bmp.into());
        let fill = |r: &RECT, c: u32| { let b = CreateSolidBrush(COLORREF(c)); FillRect(dc, r, b); let _ = DeleteObject(b.into()); };
        let font = CreateFontW(-(14.0 * p.scale) as i32, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI"));
        let old_font = SelectObject(dc, font.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0xF4F4F4));
        let text = |s: &str, r: RECT, f| { let mut t: Vec<u16> = s.encode_utf16().collect(); let mut r = r; DrawTextW(dc, &mut t, &mut r, f); };
        fill(&all, 0x241F1F);
        for (i, r) in p.rows.iter().enumerate() {
            fill(&r.at, if i == p.focus { 0x504646 } else { 0x342E2E });
            let inner = RECT { left: r.at.left + 8, top: r.at.top + 4, right: r.at.right - 8, ..r.at };
            let label = if p.confirm == Some(i) { "Click again to confirm" } else { &r.label };
            match r.value {
                Some(v) => {
                    text(label, inner, DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS);
                    text(&format!("{}%", (v * 100.0).round()), inner, DT_RIGHT | DT_SINGLELINE);
                    let mut bar = RECT { top: r.at.bottom - 12, bottom: r.at.bottom - 7, ..inner };
                    fill(&bar, 0x706868);
                    bar.right = bar.left + ((bar.right - bar.left) as f32 * v) as i32;
                    fill(&bar, 0xFFB060);
                }
                None => text(label, r.at, DT_CENTER | DT_VCENTER | DT_SINGLELINE),
            }
        }
        let foot = RECT { top: all.bottom - (24.0 * p.scale) as i32, ..all };
        text(&p.note, foot, DT_CENTER | DT_SINGLELINE);
        let _ = BitBlt(screen, 0, 0, all.right, all.bottom, Some(dc), 0, 0, SRCCOPY);
        SelectObject(dc, old_font);
        SelectObject(dc, old);
        let _ = DeleteObject(font.into());
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(dc);
        let _ = EndPaint(hwnd, &ps);
    }
}

fn set(p: &mut Panel, i: usize, v: f32) {
    let v = v.clamp(0.0, 1.0);
    let ok = match p.rows[i].act {
        Act::Bright(s) => { p.display.choose(s); p.display.set_brightness(v) }
        Act::Volume => p.audio.as_ref().is_some_and(|a| a.set_volume(v).is_ok()),
        _ => return,
    };
    if ok { p.rows[i].value = Some(v) } else { p.note = "The device rejected that change.".into() }
}

unsafe fn press(hwnd: HWND, p: &mut Panel, i: usize) {
    let close = || unsafe { let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)); };
    match p.rows[i].act {
        Act::Mute => if let Some(a) = &p.audio && let Some((_, m)) = a.volume() && a.set_speaker_mute(!m).is_ok() { p.rows[i].label = if m { "Mute speaker" } else { "Unmute speaker" }.into() },
        Act::Mic => if let Some(a) = &p.audio && let Some(m) = a.mic_muted() && a.set_mic_mute(!m).is_ok() { p.rows[i].label = if m { "Mute microphone" } else { "Unmute microphone" }.into() },
        Act::Open(to) => { system::open(to); close() }
        Act::Keys(k) => { close(); system::send_keys(k) }
        Act::Sleep => { close(); unsafe { let _ = SetSuspendState(0, 0, 0); } }
        Act::Power(flag) if p.confirm == Some(i) => { let _ = std::process::Command::new("shutdown").args([flag, "/t", "0"]).spawn(); close() }
        Act::Power(_) => { p.confirm = Some(i); return }
        _ => {}
    }
    p.confirm = None;
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Panel;
        if msg == WM_DESTROY {
            if let Ok(mut t) = CLOSED_AT.lock() { *t = Some(std::time::Instant::now()) }
            PostQuitMessage(0);
        }
        if ptr.is_null() || msg == WM_DESTROY {
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        let p = &mut *ptr;
        let (x, y) = (i32::from(lp.0 as i16), i32::from((lp.0 >> 16) as i16));
        let hit = |p: &Panel| p.rows.iter().position(|r| x >= r.at.left && x < r.at.right && y >= r.at.top && y < r.at.bottom);
        let slide = |p: &mut Panel, i: usize| { let r = p.rows[i].at; set(p, i, (x - r.left - 8) as f32 / (r.right - r.left - 16) as f32) };
        match msg {
            WM_PAINT => { paint(hwnd, p); return LRESULT(0) }
            WM_ERASEBKGND => return LRESULT(1),
            WM_ACTIVATE if wp.0 & 0xFFFF == 0 => { let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)); }
            WM_DISPLAYCHANGE => { let scale = p.scale; *p = build(); p.scale = scale; place(hwnd, p) }
            WM_LBUTTONDOWN => if let Some(i) = hit(p) { p.focus = i; if p.rows[i].value.is_some() { SetCapture(hwnd); slide(p, i) } else { press(hwnd, p, i) } },
            WM_MOUSEMOVE if wp.0 & 1 != 0 && p.rows.get(p.focus).is_some_and(|r| r.value.is_some()) => slide(p, p.focus),
            WM_MOUSEMOVE => if let Some(i) = hit(p) { if i == p.focus { return LRESULT(0) } p.focus = i },
            WM_LBUTTONUP => { let _ = ReleaseCapture(); }
            WM_KEYDOWN => {
                let (i, n) = (p.focus, p.rows.len());
                match VIRTUAL_KEY(wp.0 as u16) {
                    VK_ESCAPE => { let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)); }
                    VK_DOWN | VK_TAB => p.focus = (i + 1) % n,
                    VK_UP => p.focus = (i + n - 1) % n,
                    VK_LEFT => if let Some(v) = p.rows[i].value { set(p, i, v - 0.05) },
                    VK_RIGHT => if let Some(v) = p.rows[i].value { set(p, i, v + 0.05) },
                    VK_RETURN | VK_SPACE => press(hwnd, p, i),
                    _ => {}
                }
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
        LRESULT(0)
    }
}
