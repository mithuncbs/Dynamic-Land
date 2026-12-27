//! Widgets on the desktop: a big clock, the date, how full the memory is.
//! By default only the text shows, see-through, straight on the wallpaper
//! (or on a glass card, if chosen). They stay under every window, can be
//! made larger or fainter, dragged where you want (and left there, or
//! locked), and made click-through. Each is a window of its own, drawn like
//! the taskbar's tips; nothing runs between two ticks of a second.

use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Foundation::Numerics::Vector2;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowRect, HTCAPTION, HWND_BOTTOM, LWA_ALPHA, RegisterClassExW, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetWindowPos, WM_NCHITTEST, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{BOOL, PCWSTR, Result, w};

use crate::config::{Backdrop, Config, DesktopCfg, Rgba, Theme};
use crate::i18n::trf;
use crate::layout::{RectF, RectI};
use crate::log;
use crate::monitors::MonitorInfo;
use crate::render::device::RenderDevice;
use crate::render::island::IslandVisual;
use crate::taskbar::clock;
use crate::taskmgr::panel::{MIB, fmt_mem};
use crate::taskmgr::ram;
use crate::ui::painter::{Align, Painter, TextCache, TextStyle, draw_on};
use crate::window::overlay::set_click_through;

const CLASS: PCWSTR = w!("Dynamic LandDesktopWidget");

/// A widget's width and corner radius (DIP, at 100%), and its gap from the
/// screen's edge and from the next one. Its height is made of the big text's
/// room (`BIG_H`) and the second line's (`LINE_H`), each scaled by its own
/// text size, between a little room above and below.
const WIDTH: f32 = 220.0;
const BIG_H: f32 = 70.0;
const LINE_H: f32 = 26.0;
const PAD_TOP: f32 = 2.0;
const PAD_BOTTOM: f32 = 6.0;
const RADIUS: f32 = 20.0;
const EDGE: f32 = 24.0;
const TOP: f32 = 80.0;
const GAP: f32 = 8.0;
/// Every this many ticks (seconds) the widgets are put back under the
/// windows and a move is saved.
const KEEP_EVERY: u32 = 4;

/// Whether a press on a widget takes hold of it: not when locked, and not
/// when it is click-through anyway. One value for all of them.
static DRAGGABLE: AtomicBool = AtomicBool::new(true);

/// What a widget shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Clock,
    Date,
    Memory,
}

impl Kind {
    /// The name in `positions`.
    fn name(self) -> &'static str {
        match self {
            Kind::Clock => "clock",
            Kind::Date => "date",
            Kind::Memory => "memory",
        }
    }
}

/// The widgets switched on, in the order they are stacked.
pub fn wanted(c: &DesktopCfg) -> Vec<Kind> {
    if !c.enabled {
        return Vec::new();
    }
    [(c.clock, Kind::Clock), (c.date, Kind::Date), (c.memory, Kind::Memory)].into_iter().filter(|(on, _)| *on).map(|(_, k)| k).collect()
}

/// Where `name` was left: from entries like `"clock=1500,90"`.
pub fn parse_pos(entries: &[String], name: &str) -> Option<(i32, i32)> {
    entries.iter().find_map(|e| {
        let (n, xy) = e.split_once('=')?;
        let (x, y) = xy.split_once(',')?;
        (n.trim() == name).then_some(())?;
        Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
    })
}

/// `entries` with `name` at `(x, y)`; the others stay.
pub fn with_pos(entries: &[String], name: &str, x: i32, y: i32) -> Vec<String> {
    let mut out: Vec<String> = entries.iter().filter(|e| e.split_once('=').is_none_or(|(n, _)| n.trim() != name)).cloned().collect();
    out.push(format!("{name}={x},{y}"));
    out
}

/// Where the `index`th widget goes at first: a column down the right edge of
/// `screen`, under the island. `w` and `h` are a widget's size in px.
pub fn first_place(screen: RectI, w: i32, h: i32, scale: f32, index: usize) -> (i32, i32) {
    let px = |v: f32| (v * scale).round() as i32;
    (screen.right - w - px(EDGE), screen.top + px(TOP) + index as i32 * (h + px(GAP)))
}

/// `(x, y)` moved so that the whole widget is on `screen`.
pub fn kept_on(screen: RectI, at: (i32, i32), w: i32, h: i32) -> (i32, i32) {
    (at.0.clamp(screen.left, (screen.right - w).max(screen.left)), at.1.clamp(screen.top, (screen.bottom - h).max(screen.top)))
}

/// A widget's size in DIP when the big text is `clock` times its usual size
/// and the second line `date` times: wide enough for the larger of them.
pub fn size_dip(clock: f32, date: f32) -> (f32, f32) {
    (WIDTH * clock.max(date).max(1.0), PAD_TOP + BIG_H * clock + LINE_H * date + PAD_BOTTOM)
}

/// The theme the widgets are drawn with: without the glass card, nothing is
/// behind the text; with it, the card fades with the opacity too.
fn look(theme: &Theme, glass: bool, opacity: f32) -> Theme {
    if glass {
        let t = theme.tint;
        Theme { tint: Rgba(t.0, t.1, t.2, (f32::from(t.3) * opacity).round() as u8), ..theme.clone() }
    } else {
        Theme { backdrop: Backdrop::Solid, tint: Rgba(0, 0, 0, 0), ..theme.clone() }
    }
}

/// What the widgets show now, read once for all of them.
struct Facts {
    /// "7:41", and its mark ("PM"; empty on a 24-hour clock).
    time: String,
    mark: String,
    /// "Thursday, Dec 17" and the user's long date.
    weekday: String,
    long: String,
    num: u16,
    mem: Option<(u64, u64)>,
}

fn facts() -> Facts {
    let (time, mark) = clock::clock_parts();
    Facts { time, mark, weekday: clock::weekday_date(), long: clock::long_date(), num: unsafe { GetLocalTime() }.wDay, mem: ram::usage() }
}

/// What a widget looks like now, as short text: the same text, the same picture.
fn signature(kind: Kind, f: &Facts) -> String {
    match kind {
        Kind::Clock => format!("{}|{}|{}", f.time, f.mark, f.weekday),
        Kind::Date => format!("{}|{}", f.num, f.long),
        Kind::Memory => f.mem.map(|(used, total)| format!("{}|{total}", used / (32 * MIB))).unwrap_or_default(),
    }
}

fn paint(kind: Kind, p: &mut Painter, theme: &Theme, f: &Facts, st: &Style) {
    let (w, _) = size_dip(st.clock, st.date);
    let centred = |size: f32, weight: u16, color: Rgba| TextStyle { size, weight, color, align: Align::Center, ..TextStyle::default() };
    let big = RectF { x: 4.0, y: PAD_TOP, w: w - 8.0, h: BIG_H * st.clock };
    let line = RectF { x: 4.0, y: PAD_TOP + BIG_H * st.clock, w: w - 8.0, h: LINE_H * st.date };
    let (big_px, line_px) = (60.0 * st.clock, 16.0 * st.date);
    match kind {
        Kind::Clock => {
            p.text(&f.time, big, &centred(big_px, 600, theme.text));
            p.text(&day_line(&f.weekday, &f.mark), line, &centred(line_px, 400, theme.subtext));
        }
        Kind::Date => {
            p.text(&f.num.to_string(), big, &centred(big_px, 600, theme.text));
            p.text(&f.long, line, &centred(line_px * 0.875, 400, theme.subtext));
        }
        Kind::Memory => {
            let (used, total) = f.mem.unwrap_or((0, 1));
            let pct = (used as f32 / total.max(1) as f32 * 100.0).round().clamp(0.0, 100.0) as u32;
            let colour = if pct > 85 { Rgba(0xFF, 0x45, 0x3A, 0xFF) } else { theme.text };
            p.text(&format!("{pct}%"), big, &centred(big_px, 600, colour));
            let free = trf("{} free", &[&fmt_mem(total.saturating_sub(used))]);
            p.text(&format!("{} / {} · {free}", fmt_mem(used), fmt_mem(total)), line, &centred(line_px * 0.8125, 400, theme.subtext));
        }
    }
}

/// The line under the clock: the weekday and date, then AM/PM when there is one.
fn day_line(weekday: &str, mark: &str) -> String {
    if mark.is_empty() { weekday.to_string() } else { format!("{weekday} · {mark}") }
}

fn register_class() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let Ok(instance) = GetModuleHandleW(None) else { return };
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&wc);
    });
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCHITTEST && DRAGGABLE.load(Ordering::Relaxed) {
        // Pressing it anywhere takes hold of the window, so it can be moved.
        return LRESULT(HTCAPTION as isize);
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

/// How the widgets look, from the config.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Style {
    glass: bool,
    /// Their size next to the usual.
    k: f32,
    /// The big text's size and the second line's, next to the usual.
    clock: f32,
    date: f32,
    opacity: f32,
}

impl Style {
    fn of(c: &DesktopCfg) -> Style {
        Style { glass: c.glass, k: c.size_factor(), clock: c.clock_factor(), date: c.date_factor(), opacity: c.opacity_factor() }
    }

    /// Whether a widget made for `self` is the same size as one made for `other`
    /// (the rest can change without making it again).
    fn same_size(&self, other: &Style) -> bool {
        self.k == other.k && self.clock == other.clock && self.date == other.date
    }
}

struct Widget {
    kind: Kind,
    hwnd: HWND,
    visual: IslandVisual,
    /// The monitor's scale it was made for, and the style (its size).
    mon_scale: f32,
    style: Style,
    /// Its place now (px), as last saved or read.
    at: (i32, i32),
    /// What it was last drawn as.
    last: String,
}

impl Widget {
    fn open(dev: &RenderDevice, theme: &Theme, style: Style, kind: Kind, at: (i32, i32), mon: &MonitorInfo) -> Result<Widget> {
        register_class();
        let s = mon.scale * style.k;
        let px = |v: f32| (v * s).round() as i32;
        let (wd, hd) = size_dip(style.clock, style.date);
        let (w, h) = (px(wd), px(hd));
        let at = kept_on(mon.rect, at, w, h);
        // Layered (fully opaque) so that click-through can be switched on and off.
        let ex = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED;
        let hwnd = unsafe { CreateWindowExW(ex, CLASS, w!("Dynamic Land widget"), WS_POPUP, at.0, at.1, w, h, None, None, Some(GetModuleHandleW(None)?.into()), None)? };
        let built = (|| {
            unsafe {
                SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
                let on = BOOL(1);
                let _ = windows::Win32::Graphics::Dwm::DwmSetWindowAttribute(
                    hwnd,
                    windows::Win32::Graphics::Dwm::DWMWA_USE_HOSTBACKDROPBRUSH,
                    (&on as *const BOOL).cast(),
                    size_of::<BOOL>() as u32,
                );
            }
            let mut visual = IslandVisual::new(dev, hwnd)?;
            visual.set_pace(1.0);
            visual.set_theme(&look(theme, style.glass, style.opacity))?;
            visual.resize_content(dev, w as f32, h as f32)?;
            visual.set_shape(Vector2 { x: w as f32, y: h as f32 }, Vector2 { x: 0.0, y: 0.0 }, px(RADIUS) as f32, None, 0.0, false)?;
            visual.set_content_opacity(style.opacity)?;
            visual.pop(Vector2 { x: w as f32 / 2.0, y: h as f32 / 2.0 }, true)?;
            unsafe { SetWindowPos(hwnd, Some(HWND_BOTTOM), at.0, at.1, w, h, SWP_SHOWWINDOW | SWP_NOACTIVATE)? };
            Ok(visual)
        })();
        match built {
            Ok(visual) => Ok(Widget { kind, hwnd, visual, mon_scale: mon.scale, style, at, last: String::new() }),
            Err(e) => {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                Err(e)
            }
        }
    }

    /// Draws it if what it shows has changed (or `force`).
    fn draw(&mut self, dev: &RenderDevice, text: &TextCache, theme: &Theme, f: &Facts, force: bool) {
        let sig = signature(self.kind, f);
        if !force && sig == self.last {
            return;
        }
        let kind = self.kind;
        let style = self.style;
        match draw_on(self.visual.content_surface(), &dev.dwrite, text, theme, self.mon_scale * style.k, |p| paint(kind, p, theme, f, &style)) {
            Ok(()) => self.last = sig,
            Err(e) => log::debug(&format!("desktop widget draw failed: {e}")),
        }
    }

    /// Where its window is now.
    fn place_now(&self) -> Option<(i32, i32)> {
        let mut r = RECT::default();
        unsafe { GetWindowRect(self.hwnd, &mut r).ok()? };
        Some((r.left, r.top))
    }
}

impl Drop for Widget {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// The desktop widgets that are up.
#[derive(Default)]
pub struct DeskWidgets {
    shown: Vec<Widget>,
    /// `positions` as the config has them, kept up to date as they are moved.
    positions: Vec<String>,
    locked: bool,
    beat: u32,
}

impl DeskWidgets {
    /// Brings what is up in line with the config: opens what was switched on,
    /// closes what was switched off (or is another size), restyles and draws
    /// them all.
    pub fn sync(&mut self, cfg: &Config, dev: &RenderDevice, text: &TextCache) {
        let want = wanted(&cfg.desktop);
        let style = Style::of(&cfg.desktop);
        self.positions = cfg.desktop.positions.clone();
        self.locked = cfg.desktop.locked;
        DRAGGABLE.store(!cfg.desktop.locked && !cfg.desktop.click_through, Ordering::Relaxed);
        let mons = crate::monitors::enumerate();
        let Some(mon) = mons.iter().find(|m| m.primary).or(mons.first()) else {
            self.shown.clear();
            return;
        };
        let theme = cfg.active_theme();
        self.shown.retain(|w| want.contains(&w.kind) && (w.mon_scale - mon.scale).abs() < f32::EPSILON && w.style.same_size(&style));
        for (i, kind) in want.iter().enumerate() {
            if self.shown.iter().any(|w| w.kind == *kind) {
                continue;
            }
            let s = mon.scale * style.k;
            let (wd, hd) = size_dip(style.clock, style.date);
            let first = first_place(mon.rect, (wd * s).round() as i32, (hd * s).round() as i32, mon.scale, i);
            let at = parse_pos(&self.positions, kind.name()).unwrap_or(first);
            match Widget::open(dev, theme, style, *kind, at, mon) {
                Ok(w) => self.shown.push(w),
                Err(e) => log::debug(&format!("desktop widget failed: {e}")),
            }
        }
        let f = facts();
        let themed = look(theme, style.glass, style.opacity);
        for w in &mut self.shown {
            w.style = style;
            if let Err(e) = w.visual.set_theme(&themed).and_then(|_| w.visual.set_content_opacity(style.opacity)) {
                log::debug(&format!("desktop widget style failed: {e}"));
            }
            set_click_through(w.hwnd, cfg.desktop.click_through);
            w.draw(dev, text, theme, &f, true);
        }
    }

    pub fn is_up(&self) -> bool {
        !self.shown.is_empty()
    }

    /// Once a second: what changed is drawn again; now and then the widgets
    /// go back under the windows and a move is saved.
    pub fn tick(&mut self, dev: &RenderDevice, text: &TextCache, theme: &Theme) {
        let f = facts();
        for w in &mut self.shown {
            w.draw(dev, text, theme, &f, false);
        }
        self.beat = self.beat.wrapping_add(1);
        if self.beat % KEEP_EVERY != 0 || unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } < 0 {
            return;
        }
        let mut moved = false;
        for w in &mut self.shown {
            unsafe {
                let _ = SetWindowPos(w.hwnd, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            if self.locked {
                continue;
            }
            if let Some(now) = w.place_now().filter(|now| *now != w.at) {
                w.at = now;
                self.positions = with_pos(&self.positions, w.kind.name(), now.0, now.1);
                moved = true;
            }
        }
        if moved && let Err(e) = crate::settings::edit::save_key("desktop", "positions", &crate::settings::edit::toml_array(&self.positions)) {
            log::debug(&format!("desktop widget positions not saved: {e}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on() -> DesktopCfg {
        DesktopCfg { enabled: true, ..DesktopCfg::default() }
    }

    #[test]
    fn nothing_is_up_until_the_widgets_are_switched_on() {
        assert!(wanted(&DesktopCfg::default()).is_empty());
        assert_eq!(wanted(&on()), [Kind::Clock, Kind::Date, Kind::Memory]);
        assert_eq!(wanted(&DesktopCfg { date: false, ..on() }), [Kind::Clock, Kind::Memory]);
    }

    #[test]
    fn a_widgets_place_is_read_from_and_written_to_the_list() {
        let list = vec!["clock=1500,90".to_string(), "memory=10,20".to_string()];
        assert_eq!(parse_pos(&list, "clock"), Some((1500, 90)));
        assert_eq!(parse_pos(&list, "date"), None);
        assert_eq!(parse_pos(&["clock=x,1".to_string()], "clock"), None, "not numbers");
        let moved = with_pos(&list, "clock", -5, 7);
        assert_eq!(parse_pos(&moved, "clock"), Some((-5, 7)));
        assert_eq!(parse_pos(&moved, "memory"), Some((10, 20)), "the others stay");
        assert_eq!(moved.len(), 2);
    }

    #[test]
    fn the_clock_and_the_date_line_have_their_own_room() {
        assert_eq!(size_dip(1.0, 1.0), (220.0, 104.0), "the usual size");
        let (w, h) = size_dip(1.5, 1.0);
        assert_eq!(h, 2.0 + 105.0 + 26.0 + 6.0, "a larger clock makes it taller");
        assert_eq!(w, 330.0, "and wide enough for it");
        let (w2, h2) = size_dip(1.0, 2.0);
        assert_eq!((w2, h2), (440.0, 2.0 + 70.0 + 52.0 + 6.0), "the same for a larger date line");
        assert!(size_dip(0.5, 0.5).0 >= 220.0, "never narrower than usual");
        assert!(size_dip(0.5, 0.5).1 < 104.0, "but shorter when both are small");
    }

    #[test]
    fn the_first_places_stack_down_the_right_edge() {
        let screen = RectI { left: 0, top: 0, right: 1920, bottom: 1080 };
        let (a, b) = (first_place(screen, 220, 104, 1.0, 0), first_place(screen, 220, 104, 1.0, 1));
        assert_eq!(a, (1920 - 220 - 24, 80));
        assert_eq!(b, (a.0, 80 + 104 + 8));
    }

    #[test]
    fn a_widget_is_never_left_off_the_screen() {
        let screen = RectI { left: 0, top: 0, right: 1920, bottom: 1080 };
        assert_eq!(kept_on(screen, (5000, -40), 220, 104), (1920 - 220, 0));
        assert_eq!(kept_on(screen, (100, 200), 220, 104), (100, 200));
    }

    #[test]
    fn without_the_card_nothing_is_behind_the_text() {
        let t = Theme::default();
        let bare = look(&t, false, 0.5);
        assert_eq!((bare.backdrop, bare.tint.3), (Backdrop::Solid, 0));
        assert_eq!(bare.text, t.text, "the text keeps its colours");
        let glass = look(&t, true, 0.5);
        assert_eq!(glass.backdrop, t.backdrop);
        assert_eq!(glass.tint.3, (f32::from(t.tint.3) * 0.5).round() as u8, "the card fades with the opacity");
    }

    #[test]
    fn the_line_under_the_clock_has_the_mark_only_when_there_is_one() {
        assert_eq!(day_line("Thursday, Dec 17", "PM"), "Thursday, Dec 17 · PM");
        assert_eq!(day_line("Thursday, Dec 17", ""), "Thursday, Dec 17");
    }

    #[test]
    fn a_picture_is_drawn_again_only_when_it_would_change() {
        let f = |t: &str| Facts { time: t.into(), mark: "PM".into(), weekday: "Thu".into(), long: "Thursday".into(), num: 17, mem: Some((3000 * MIB, 8000 * MIB)) };
        assert_eq!(signature(Kind::Clock, &f("8:45")), signature(Kind::Clock, &f("8:45")));
        assert_ne!(signature(Kind::Clock, &f("8:45")), signature(Kind::Clock, &f("8:46")));
        assert_eq!(signature(Kind::Date, &f("8:45")), signature(Kind::Date, &f("9:00")), "the date doesn't change with the time");
    }
}
