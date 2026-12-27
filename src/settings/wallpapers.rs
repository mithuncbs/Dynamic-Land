//! Settings' Wallpapers page: a picture for each display, picked from this
//! computer. Windows keeps what each display shows (`IDesktopWallpaper`, see
//! `wallpaper::desk`); this lists the displays, shows what is on them, sets
//! the picture of one, or puts one display's picture on all of them. The
//! file dialog and the changes run on a thread of their own: the window
//! goes on, and its timer looks until the thread is done.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{FOS_FORCEFILESYSTEM, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
use windows::core::{HSTRING, PCWSTR, Result, w};

use super::widgets::{self, INSET, Pointer, WHITE, faint};
use crate::i18n::tr;
use crate::layout::RectF;
use crate::log;
use crate::render::device::RenderDevice;
use crate::render::image::{decode_pixels, upload_pbgra};
use crate::ui::painter::{Painter, TextStyle};
use crate::wallpaper::desk::{self, Display};

/// What a press does here.
#[derive(Clone, Debug, PartialEq)]
pub enum WallHit {
    /// Pick a picture from this computer for the display named so (Windows' name).
    Choose(String),
    /// Put this display's picture on every display.
    ToAll(String),
    /// Read the displays again.
    Again,
}

/// From the row's top to the first display; a display's height and the gap
/// between two; under the last one.
const TOP: f32 = 60.0;
const CARD_H: f32 = 100.0;
const GAP: f32 = 14.0;
const BOTTOM: f32 = 20.0;
/// The preview's height (DIP), and how large its pixels are made (longest side).
const THUMB_H: f32 = 90.0;
const THUMB_PX: u32 = 480;
/// Windows takes a moment to put a picture up.
const SETTLE: Duration = Duration::from_millis(700);
/// What Windows can show as a wallpaper.
const PICTURES: &str = "*.jpg;*.jpeg;*.jfif;*.png;*.bmp;*.dib;*.gif;*.tif;*.tiff;*.webp";
const COULD_NOT: &str = "Windows couldn't set that picture.";

type Pixels = (u32, u32, Vec<u8>);

#[derive(Default)]
struct Shared {
    displays: Vec<Display>,
    /// The pictures on the displays, small, by path.
    pics: HashMap<String, Pixels>,
    /// What went wrong the last time, if anything.
    said: Option<&'static str>,
}

static SHARED: Mutex<Option<Shared>> = Mutex::new(None);
static BUSY: AtomicBool = AtomicBool::new(false);

fn with<R>(f: impl FnOnce(&mut Shared) -> R) -> R {
    let mut guard = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(Shared::default))
}

thread_local! {
    /// The previews as bitmaps, by display: the path they show, and the bitmap.
    /// Made on the window's thread (`sync_bitmaps`) from what the thread read.
    static BITMAPS: RefCell<HashMap<String, (String, ID2D1Bitmap1)>> = RefCell::new(HashMap::new());
}

/// A thread is reading or changing the displays.
pub fn working() -> bool {
    BUSY.load(Ordering::SeqCst)
}

/// Reads the displays and what they show.
fn read() {
    let displays = desk::displays().unwrap_or_default();
    with(|s| s.pics.retain(|path, _| displays.iter().any(|d| &d.path == path)));
    for d in &displays {
        if d.path.is_empty() || with(|s| s.pics.contains_key(&d.path)) {
            continue;
        }
        // A picture that can't be read just has no preview.
        if let Ok(bytes) = std::fs::read(&d.path)
            && let Ok(px) = decode_pixels(&bytes, THUMB_PX)
        {
            with(|s| s.pics.insert(d.path.clone(), px));
        }
    }
    with(|s| s.displays = displays);
}

/// Runs `job` on a thread of its own; it says whether it changed a picture, in
/// which case Windows is given a moment before the displays are read again.
fn run(job: impl FnOnce() -> Result<bool> + Send + 'static) {
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let spawned = std::thread::Builder::new().name("settings-wallpapers".into()).spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let said = match job() {
            Ok(changed) => {
                if changed {
                    std::thread::sleep(SETTLE);
                }
                None
            }
            Err(e) => {
                log::debug(&format!("wallpaper change failed: {e}"));
                Some(COULD_NOT)
            }
        };
        read();
        with(|s| s.said = said);
        BUSY.store(false, Ordering::SeqCst);
    });
    if let Err(e) = spawned {
        BUSY.store(false, Ordering::SeqCst);
        log::debug(&format!("wallpaper thread failed to start: {e}"));
    }
}

/// Reads the displays again.
pub fn look() {
    run(|| Ok(false));
}

/// Asks for a picture in Windows' own dialog and puts it on the display `screen`.
pub fn choose(screen: String) {
    run(move || {
        let Some(path) = pick()? else { return Ok(false) };
        desk::set_one(&screen, &path)?;
        Ok(true)
    });
}

/// Puts the picture of the display `screen` on every display.
pub fn to_all(screen: String) {
    run(move || {
        let path = with(|s| s.displays.iter().find(|d| d.screen == screen).map(|d| d.path.clone())).unwrap_or_default();
        if path.is_empty() {
            return Ok(false);
        }
        desk::set_all(&path)?;
        Ok(true)
    });
}

/// The dialog; None when it was closed without a choice.
fn pick() -> Result<Option<String>> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM)?;
        dialog.SetTitle(&HSTRING::from(tr("Choose a picture")))?;
        let spec = HSTRING::from(PICTURES);
        dialog.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Pictures"), pszSpec: PCWSTR(spec.as_ptr()) }])?;
        // Fails too when it is closed without a choice.
        if dialog.Show(None).is_err() {
            return Ok(None);
        }
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = name.to_string().unwrap_or_default();
        CoTaskMemFree(Some(name.0 as *const _));
        Ok((!path.is_empty()).then_some(path))
    }
}

/// Makes the previews' bitmaps for what the thread has read; on the window's
/// thread, before it draws.
pub fn sync_bitmaps(dev: &RenderDevice) {
    let shown: Vec<(String, String)> = with(|s| s.displays.iter().map(|d| (d.screen.clone(), d.path.clone())).collect());
    BITMAPS.with(|cache| {
        let mut cache = cache.borrow_mut();
        cache.retain(|screen, _| shown.iter().any(|(s, _)| s == screen));
        for (screen, path) in shown {
            if cache.get(&screen).is_some_and(|(p, _)| *p == path) {
                continue;
            }
            let Some((w, h, px)) = with(|s| s.pics.get(&path).cloned()) else { continue };
            if let Ok(bitmap) = upload_pbgra(dev, w, h, &px) {
                cache.insert(screen, (path, bitmap));
            }
        }
    });
}

/// The row's height for `displays` displays.
pub fn height(displays: usize) -> f32 {
    TOP + displays.max(1) as f32 * (CARD_H + GAP) - GAP + BOTTOM
}

/// The file's name, for under the display's size.
fn file_name(path: &str) -> String {
    std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// A display's name: "Display 2", and "Main" when it is the main one.
fn title(i: usize, d: &Display) -> String {
    if d.primary { format!("{} {} · {}", tr("Display"), i + 1, tr("Main")) } else { format!("{} {}", tr("Display"), i + 1) }
}

pub fn draw(p: &mut Painter, ptr: &Pointer, r: RectF, hits: &mut Vec<(RectF, WallHit)>) {
    let (displays, said) = with(|s| (s.displays.clone(), s.said));
    let busy = working();
    let soft = TextStyle { size: 12.0, color: faint(0x9E), ..TextStyle::default() };
    let bold = TextStyle { size: 14.0, weight: 600, color: WHITE, ..TextStyle::default() };
    if displays.is_empty() {
        let words = if busy { tr("Looking at the displays…") } else { tr("Windows didn't list any display.") };
        p.text(words, RectF { x: r.x + INSET, y: r.y + TOP, w: r.w - 2.0 * INSET, h: 20.0 }, &soft);
        if !busy {
            let b = widgets::button(p, ptr, r.x + INSET, r.y + TOP + 28.0, tr("Look again"));
            hits.push((b, WallHit::Again));
        }
        return;
    }
    for (i, d) in displays.iter().enumerate() {
        let y = r.y + TOP + i as f32 * (CARD_H + GAP);
        let aspect = (d.size.0 as f32 / d.size.1.max(1) as f32).clamp(0.5, 3.0);
        let preview = RectF { x: r.x + INSET, y, w: (THUMB_H * aspect).clamp(90.0, 200.0), h: THUMB_H };
        BITMAPS.with(|cache| match cache.borrow().get(&d.screen) {
            Some((path, bitmap)) if *path == d.path => p.image(bitmap, preview, 10.0),
            _ => p.round_rect(preview, 10.0, faint(0x10)),
        });
        let x = preview.x + preview.w + 18.0;
        let w = (r.x + r.w - INSET - x).max(40.0);
        p.text(&title(i, d), RectF { x, y, w, h: 20.0 }, &bold);
        p.text(&format!("{} × {}", d.size.0, d.size.1), RectF { x, y: y + 22.0, w, h: 18.0 }, &soft);
        let name = if d.path.is_empty() { tr("No picture").to_string() } else { file_name(&d.path) };
        p.text(&name, RectF { x, y: y + 40.0, w, h: 18.0 }, &soft);
        if busy {
            p.text(tr("Working…"), RectF { x, y: y + 66.0, w, h: 20.0 }, &soft);
            continue;
        }
        let choose = widgets::button(p, ptr, x, y + 62.0, tr("Choose picture…"));
        hits.push((choose, WallHit::Choose(d.screen.clone())));
        if displays.len() > 1 && !d.path.is_empty() {
            let all = widgets::button(p, ptr, choose.x + choose.w + 8.0, y + 62.0, tr("Use on all displays"));
            hits.push((all, WallHit::ToAll(d.screen.clone())));
        }
    }
    if let Some(key) = said {
        let y = r.y + TOP + displays.len() as f32 * (CARD_H + GAP) - GAP + 2.0;
        p.text(tr(key), RectF { x: r.x + INSET, y, w: r.w - 2.0 * INSET, h: 18.0 }, &TextStyle { color: crate::config::Rgba(0xFF, 0x6B, 0x5E, 0xFF), ..soft });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_row_has_room_for_every_display() {
        assert_eq!(height(0), height(1), "at least one place for a note");
        assert!(height(3) > height(2) && height(2) > height(1));
        assert_eq!(height(2) - height(1), CARD_H + GAP);
    }

    #[test]
    fn displays_are_named_by_their_number_and_the_main_one_says_so() {
        let d = |primary| Display { screen: "x".into(), path: String::new(), at: (0, 0), size: (1920, 1080), primary };
        assert!(title(1, &d(false)).ends_with('2'));
        assert!(title(0, &d(true)).contains('1') && title(0, &d(true)).contains('·'));
    }

    #[test]
    fn only_the_files_name_is_shown() {
        assert_eq!(file_name(r"C:\Users\me\Pictures\sky.jpg"), "sky.jpg");
        assert_eq!(file_name(""), "");
    }
}
