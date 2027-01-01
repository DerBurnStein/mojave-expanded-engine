//! The new run's cover over the change of program (module notes of `crate::handoff`): no
//! gap and no visible switch between the two runs [design: a load shows its loading screen
//! from start to end, with no desktop and no black between the two programs].
//!
//! The new run waits for the old run's process to end before it opens its GPU device, so
//! for a few seconds neither run had a window on the screen: the desktop showed where the
//! old window was [design: about 2.5 s of desktop, then 2 s of
//! black before the new loading screen].
//!
//! - **The picture.** Just before it tells the old run to end ([`up_over`], called from
//!   `before_gpu`), the new run copies what the screen shows where the old run's window is
//!   (its loading screen) and puts that picture up in a window of its own at the same place,
//!   over everything. The old window then goes under it, unseen.
//! - **No GPU.** A plain Win32 window on a thread of its own, painted from a GDI copy of
//!   the screen, so the two runs still never have a GPU device each.
//! - **Down.** Once the new run's window is shown, has drawn its own screen for a few
//!   frames and has a picture in it ([`drawn`]), the cover goes ([`down`],
//!   `crate::handoff::lower_cover`): the new screen is there under it, so the picture stops
//!   and the screen goes on, with nothing between.
//! - **What it leaves.** Before it goes, the new run's window is put at the top of the
//!   windows that are not topmost ([`raise`]), where the old window was, so the cover never
//!   goes to show another program.
//! - **Physical pixels.** The cover reads the old window's place and copies the screen in
//!   `before_gpu`, before winit makes the process DPI aware, so the program's manifest
//!   declares per-monitor awareness (`build.rs`) and both are read in physical pixels: a
//!   DPI-unaware process reads them scaled down on a scaled display, and the cover showed
//!   the old picture shrunk (1707x960 over a 2560x1440 screen at 150 %, #6166). The cover's
//!   log line says whether the process was DPI aware. Only a display above 100 % shows the
//!   difference, so it is checked by hand there: a load from a full-screen game logs the
//!   cover at the window's full size, with no shrunken picture.
//! - **The old run's own place.** A load from borderless full screen at 1920x1080 still
//!   logged the cover at 1280x720 at 0,0 (#8040: 1920x1080 read at 150 % [hypothesis: a
//!   build from before #6166's manifest; its log line has no "DPI aware" part]), most of
//!   the screen uncovered, and the load looked like the game closing and opening again.
//!   So the old run gives its window's mode and area itself (`--handoff-window`,
//!   `crate::handoff::OldWindow`: its outer rectangle in a window, its display's in full
//!   screen, in physical pixels from winit), and the cover takes that area over the one
//!   read here; the window read here only says the old window is showing. The screen is
//!   copied and the cover made with the thread per-monitor DPI aware
//!   (`SetThreadDpiAwarenessContext`, where Windows has it), so physical pixels hold
//!   whatever the process's own awareness; the log line names the area's source, and the
//!   window's read size when the two differ.
//! - **It moves.** The picture alone stood still for as long as the new run took to open its
//!   device and to get its world ready, 8 s and once 25 s, and the player took the game for
//!   crashed [design, player report]. So the emblem's wheel in the picture ([`Wheel`], where
//!   `nvf_play::loading_look` draws it) goes on turning as it did, on the cover's own thread
//!   whatever the rest does, and a line under it says what is being done ([`say`]).
//!
//! The cover belongs to the new run's process: if that run dies, the cover goes with it.
//! Elsewhere than Windows there is no cover (the gap shows as before).

use std::sync::atomic::{AtomicIsize, Ordering};

use bevy::math::{IVec2, UVec2};

use super::OldWindow;

/// The cover's window while it is up (0: none).
static COVER: AtomicIsize = AtomicIsize::new(0);

/// What is being done, for the player to read on the cover.
static SAID: std::sync::Mutex<&'static str> = std::sync::Mutex::new("");

/// Put `what` on the cover (now if it is up, else as it comes up).
pub fn say(what: &'static str) {
    *SAID.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = what;
    let h = COVER.load(Ordering::Relaxed);
    if h != 0 {
        imp::say(h);
    }
}

/// The wheel of the loading screen's emblem as the copied picture shows it, to be turned on
/// (`nvf_play::loading_look`: its place, its ring's size, and one turn clockwise in
/// [`Wheel::TURN_SECS`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Wheel {
    /// The square's top left in the picture, and its side, pixels.
    pub at: IVec2,
    pub side: usize,
    /// The square as copied, row by row from the top.
    pixels: Vec<u32>,
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
impl Wheel {
    /// The time of one turn, the emblem's sequence [observed: docs/spec-notes/loading-screens.md §4].
    pub const TURN_SECS: f32 = 5.333;

    /// The wheel in a picture of `size` whose `pixels` go row by row from the top; `None`
    /// when the picture is too small to show one.
    pub fn of(size: UVec2, pixels: &[u32]) -> Option<Wheel> {
        use nvf_play::loading_look::{EMBLEM_CENTRE, EMBLEM_WHEEL};
        let across = size.y as f32 * EMBLEM_WHEEL;
        let side = across.ceil() as usize + 2;
        let at = (EMBLEM_CENTRE * size.as_vec2() - side as f32 / 2.0).round().as_ivec2();
        let inside = at.x >= 0 && at.y >= 0 && at.x as usize + side <= size.x as usize && at.y as usize + side <= size.y as usize;
        if side < 16 || !inside || pixels.len() != size.x as usize * size.y as usize {
            return None;
        }
        let row = |y: usize| (at.y as usize + y) * size.x as usize + at.x as usize;
        Some(Wheel { at, side, pixels: (0..side).flat_map(|y| pixels[row(y)..row(y) + side].iter().copied()).collect() })
    }

    /// The square with the wheel in it turned clockwise by `turn` radians, into `out`; what
    /// lies outside the ring stays as it was.
    pub fn turned(&self, turn: f32, out: &mut Vec<u32>) {
        out.clone_from(&self.pixels);
        let (sin, cos) = turn.sin_cos();
        let mid = (self.side as f32 - 1.0) / 2.0;
        let radius = mid - 0.5;
        for y in 0..self.side {
            let dy = y as f32 - mid;
            for x in 0..self.side {
                let dx = x as f32 - mid;
                // How much of the pixel is the wheel's: its rim fades over a pixel.
                let part = (radius - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
                if part > 0.0 {
                    let from = self.at_point(mid + cos * dx + sin * dy, mid - sin * dx + cos * dy);
                    let i = y * self.side + x;
                    out[i] = mix(self.pixels[i], from, part);
                }
            }
        }
    }

    /// The square's colour at a point between its pixels.
    fn at_point(&self, x: f32, y: f32) -> u32 {
        let last = self.side - 1;
        let (x, y) = (x.clamp(0.0, last as f32), y.clamp(0.0, last as f32));
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(last), (y0 + 1).min(last));
        let p = |x: usize, y: usize| self.pixels[y * self.side + x];
        let (fx, fy) = (x.fract(), y.fract());
        mix(mix(p(x0, y0), p(x1, y0), fx), mix(p(x0, y1), p(x1, y1), fx), fy)
    }
}

/// `part` of the way from colour `a` to `b`, each of their four bytes.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn mix(a: u32, b: u32, part: f32) -> u32 {
    let k = (part * 256.0) as u32;
    let two = |mask_shift: u32| {
        let (a, b) = ((a >> mask_shift) & 0x00FF_00FF, (b >> mask_shift) & 0x00FF_00FF);
        ((a * (256 - k) + b * k) >> 8) & 0x00FF_00FF
    };
    two(0) | (two(8) << 8)
}

/// Whether the cover is up.
pub fn is_up() -> bool {
    COVER.load(Ordering::Relaxed) != 0
}

/// Puts the cover up over the old run's window (process `pid`) and returns once it is on
/// the screen: where it is, or why there is none. `given`: the old window's mode and area
/// as the old run gave them (`--handoff-window`), which the cover takes ([`area`]).
pub fn up_over(pid: u32, given: Option<OldWindow>) -> Result<String, String> {
    imp::up_over(pid, given)
}

/// Where the cover goes, for the old window found showing here at `found` (outer top-left
/// and size, as this process reads it): the area the old run gave (`given`, physical
/// pixels), else the one read. With the reason for the log: the area and where it came
/// from, and the read one when it differs (a read scaled by the display, #8040). None when
/// no old window is showing: there is nothing to cover.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub fn area(given: Option<OldWindow>, found: Option<(IVec2, UVec2)>) -> Option<((IVec2, UVec2), String)> {
    let (fat, fsize) = found?;
    let text = |at: IVec2, size: UVec2| format!("{}x{} at {},{}", size.x, size.y, at.x, at.y);
    Some(match given {
        Some(g) if (g.at, g.size) == (fat, fsize) => ((g.at, g.size), format!("{}, as the old run gave it", g.describe())),
        Some(g) => ((g.at, g.size), format!("{}, as the old run gave it; its window read here as {}", g.describe(), text(fat, fsize))),
        None => ((fat, fsize), format!("{}, as its window read here", text(fat, fsize))),
    })
}

/// Takes the cover down.
pub fn down() {
    let h = COVER.swap(0, Ordering::Relaxed);
    if h != 0 {
        imp::close(h);
    }
}

/// Whether `window` (this run's) has a picture in it: what Windows holds of its inside,
/// read even under the cover, is not all black. Frames counted were not enough: the window's
/// first picture reached the screen up to 0.8 s after it showed, black where the cover had
/// been [design].
pub fn drawn(window: isize) -> bool {
    imp::drawn(window)
}

/// The new run's window to the top of the windows that are not topmost, without the focus,
/// so it is what the cover leaves on the screen: a run that Windows keeps from the focus
/// showed its window under other programs, and the cover going showed them [design].
pub fn raise(window: isize) {
    imp::raise(window);
}

/// Whether `window` (this run's) is what the cover leaves on the screen: the first shown
/// window under the cover over its place, topmost ones aside (they are over any window).
/// The new main menu's window went under another program once with the cover up, and
/// the cover going showed that program [design: with a Windows
/// prompt in front].
pub fn in_front(window: isize) -> bool {
    let h = COVER.load(Ordering::Relaxed);
    h == 0 || imp::in_front(h, window)
}

/// [`raise`], harder: through the topmost band and back, which Windows does for a window
/// of a program without the focus too [hypothesis: the usual way; checked by the 50 ms
/// captures of a test run].
pub fn raise_hard(window: isize) {
    imp::raise_hard(window);
}

#[cfg(windows)]
mod imp {
    use std::sync::mpsc;
    use std::time::Duration;

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, DeleteDC, DeleteObject, DrawTextW, EndPaint, GetDC, GetDIBits, GetPixel, InvalidateRect, ReleaseDC, SelectObject, SetBkMode, SetDIBitsToDevice, SetStretchBltMode, SetTextColor, StretchBlt, UpdateWindow, ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DEFAULT_CHARSET, DIB_RGB_COLORS, DT_CENTER,
        DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, FW_SEMIBOLD, HALFTONE, HBITMAP, HDC, HGDIOBJ, PAINTSTRUCT, SRCCOPY, TRANSPARENT,
    };
    use windows_sys::Win32::Storage::Xps::{PrintWindow, PW_CLIENTONLY};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnumWindows, GetClientRect, GetMessageW, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsProcessDPIAware, IsWindowVisible, PostMessageW, PostQuitMessage, RegisterClassW, SetTimer, SetWindowPos, ShowWindow, TranslateMessage, GWL_EXSTYLE, HWND_TOP, HWND_TOPMOST, MSG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, PW_RENDERFULLCONTENT, SW_SHOWNOACTIVATE, WM_APP, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND,
        WM_MOUSEACTIVATE, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };

    use super::{OldWindow, Wheel, COVER, SAID};
    use std::cell::RefCell;
    use std::time::Instant;
    use bevy::math::{IVec2, UVec2};

    /// `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2`, the handle value -4 [documented:
    /// Microsoft Learn, "DPI_AWARENESS_CONTEXT handle"].
    const PER_MONITOR_AWARE_V2: isize = -4;

    /// This thread per-monitor DPI aware while `f` runs, so the screen's and windows'
    /// coordinates are physical pixels whatever the process's awareness [documented:
    /// Microsoft Learn, SetThreadDpiAwarenessContext, Windows 10 1607 and later; looked up
    /// at run time, as winit does, so an older Windows runs `f` as it is].
    /// Also whether the thread was made so.
    fn per_monitor_aware<T>(f: impl FnOnce() -> T) -> (T, bool) {
        use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
        type SetContext = unsafe extern "system" fn(isize) -> isize;
        let user32 = wide("user32.dll");
        // SAFETY: a NUL-terminated wide string; user32 is loaded in this process (its
        // window functions are linked), and GetModuleHandleW takes no reference.
        let module = unsafe { GetModuleHandleW(user32.as_ptr()) };
        // SAFETY: a valid module handle and a NUL-terminated ANSI name.
        let found = if module.is_null() { None } else { unsafe { GetProcAddress(module, c"SetThreadDpiAwarenessContext".as_ptr().cast()) } };
        let Some(found) = found else { return (f(), false) };
        // SAFETY: `DPI_AWARENESS_CONTEXT SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT)`,
        // a handle in and out [documented: Microsoft Learn].
        let set = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, SetContext>(found) };
        // SAFETY: a documented context value; the call changes this thread only.
        let before = unsafe { set(PER_MONITOR_AWARE_V2) };
        let out = f();
        if before != 0 {
            // SAFETY: the context this thread had, given back.
            unsafe { set(before) };
        }
        (out, before != 0)
    }

    /// `MA_NOACTIVATE`: a click on the cover never takes the focus.
    const MA_NOACTIVATE: LRESULT = 3;

    /// The screen's picture the cover paints (an HBITMAP; one cover per run).
    static PICTURE: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

    /// How long the new run waits for the cover to be painted before telling the old run
    /// anyway [engineering choice: it is painted within a few milliseconds].
    const PAINT_WAIT: Duration = Duration::from_millis(500);
    /// After it is painted, time for Windows to put it on the screen (a frame at 30 Hz,
    /// with room) before the old window may go [engineering choice].
    const COMPOSE_WAIT: Duration = Duration::from_millis(50);

    /// Between two pictures of the turning wheel, milliseconds [design: about 30 a second].
    const TURN_TICK_MS: u32 = 33;
    /// The message that says the words changed ([`super::say`]).
    const NEW_WORDS: u32 = WM_APP + 1;
    /// The line's middle and its letters' height, parts of the window's height: between the
    /// wheel's lower rim (0.88) and the edge [design].
    const WORDS_AT: f32 = 0.935;
    const WORDS_HEIGHT: f32 = 0.022;
    /// The interface's amber and the dark behind it, 0x00BBGGRR.
    const AMBER: u32 = 0x0042_B6FF;
    const SHADE: u32 = 0x0000_0000;

    /// The turning wheel, on the cover's own thread.
    struct Turning {
        wheel: Wheel,
        since: Instant,
        drawn: Vec<u32>,
    }

    thread_local! {
        static TURNING: RefCell<Option<Turning>> = const { RefCell::new(None) };
    }

    /// A picture of 32 bits a pixel, its rows from the top.
    fn rows_from_the_top(w: i32, h: i32) -> BITMAPINFO {
        // SAFETY: plain numbers, all zero is a value of it.
        let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
        info.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB, ..info.bmiHeader };
        info
    }

    /// The wheel in the copied picture, `w` by `h`.
    fn wheel_in(picture: HBITMAP, w: i32, h: i32) -> Option<Wheel> {
        let mut pixels = vec![0u32; usize::try_from(w).ok()? * usize::try_from(h).ok()?];
        let mut info = rows_from_the_top(w, h);
        // SAFETY: this process's bitmap, selected into no DC; the buffer holds `h` rows of `w`
        // pixels of four bytes as `info` says; the screen's DC is released here.
        let rows = unsafe {
            let screen = GetDC(std::ptr::null_mut());
            let rows = GetDIBits(screen, picture, 0, h as u32, pixels.as_mut_ptr().cast(), &mut info, DIB_RGB_COLORS);
            ReleaseDC(std::ptr::null_mut(), screen);
            rows
        };
        if rows != h {
            return None;
        }
        Wheel::of(UVec2::new(w as u32, h as u32), &pixels)
    }

    /// The wheel where it is by now.
    fn draw_wheel(dc: HDC) {
        TURNING.with_borrow_mut(|t| {
            let Some(Turning { wheel, since, drawn }) = t else { return };
            wheel.turned(since.elapsed().as_secs_f32() / Wheel::TURN_SECS * std::f32::consts::TAU, drawn);
            let side = wheel.side as i32;
            let info = rows_from_the_top(side, side);
            // SAFETY: `drawn` holds `side` rows of `side` pixels, as `info` says.
            unsafe { SetDIBitsToDevice(dc, wheel.at.x, wheel.at.y, side as u32, side as u32, 0, 0, 0, side as u32, drawn.as_ptr().cast(), &info, DIB_RGB_COLORS) };
        });
    }

    /// The band of the window the words stand in.
    fn words_band(size: UVec2) -> RECT {
        let (mid, half) = (size.y as f32 * WORDS_AT, size.y as f32 * WORDS_HEIGHT);
        RECT { left: 0, top: (mid - half) as i32, right: size.x as i32, bottom: (mid + half) as i32 }
    }

    /// The words, on a picture freshly painted.
    fn draw_words(dc: HDC, size: UVec2) {
        let said = *SAID.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if said.is_empty() {
            return;
        }
        let text: Vec<u16> = said.encode_utf16().collect();
        let face = wide("Segoe UI");
        // SAFETY: the DC of this window's paint; the font is made, used and deleted here, the
        // text's length is given.
        unsafe {
            let font = CreateFontW(-((size.y as f32 * WORDS_HEIGHT) as i32), 0, 0, 0, FW_SEMIBOLD as i32, 0, 0, 0, u32::from(DEFAULT_CHARSET), 0, 0, u32::from(ANTIALIASED_QUALITY), 0, face.as_ptr());
            let old = SelectObject(dc, font as HGDIOBJ);
            SetBkMode(dc, TRANSPARENT as i32);
            let shift = (size.y / 720).max(1) as i32;
            for (colour, by) in [(SHADE, shift), (AMBER, 0)] {
                SetTextColor(dc, colour);
                let mut r = words_band(size);
                (r.left, r.right, r.top, r.bottom) = (r.left + by, r.right + by, r.top + by, r.bottom + by);
                DrawTextW(dc, text.as_ptr(), text.len() as i32, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
            }
            SelectObject(dc, old);
            DeleteObject(font as HGDIOBJ);
        }
    }

    pub fn say(h: isize) {
        // SAFETY: the cover's thread takes the message.
        unsafe { PostMessageW(h as HWND, NEW_WORDS, 0, 0) };
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        match msg {
            WM_MOUSEACTIVATE => MA_NOACTIVATE,
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                // SAFETY: this window's own paint, between BeginPaint and EndPaint; the
                // picture is this process's bitmap, selected into a DC made and deleted here.
                unsafe {
                    let mut ps: PAINTSTRUCT = std::mem::zeroed();
                    let dc = BeginPaint(hwnd, &mut ps);
                    let picture = PICTURE.load(std::sync::atomic::Ordering::Relaxed);
                    if picture != 0 {
                        let mem = CreateCompatibleDC(dc);
                        let old = SelectObject(mem, picture as HGDIOBJ);
                        let mut r: RECT = std::mem::zeroed();
                        GetWindowRect(hwnd, &mut r);
                        BitBlt(dc, 0, 0, r.right - r.left, r.bottom - r.top, mem, 0, 0, SRCCOPY);
                        SelectObject(mem, old);
                        DeleteDC(mem);
                        draw_wheel(dc);
                        draw_words(dc, UVec2::new((r.right - r.left) as u32, (r.bottom - r.top) as u32));
                    }
                    EndPaint(hwnd, &ps);
                }
                0
            }
            WM_TIMER => {
                // SAFETY: this window's DC, released here.
                unsafe {
                    let dc = GetDC(hwnd);
                    if !dc.is_null() {
                        draw_wheel(dc);
                        ReleaseDC(hwnd, dc);
                    }
                }
                0
            }
            NEW_WORDS => {
                // SAFETY: this thread's own window; its paint takes the band from the picture.
                unsafe {
                    let mut r: RECT = std::mem::zeroed();
                    GetWindowRect(hwnd, &mut r);
                    let band = words_band(UVec2::new((r.right - r.left) as u32, (r.bottom - r.top) as u32));
                    InvalidateRect(hwnd, &band, 0);
                }
                0
            }
            WM_CLOSE => {
                // SAFETY: this thread's own window.
                unsafe { DestroyWindow(hwnd) };
                0
            }
            WM_DESTROY => {
                // SAFETY: ends this thread's message loop.
                unsafe { PostQuitMessage(0) };
                0
            }
            // SAFETY: the default handling of this window's other messages.
            _ => unsafe { DefWindowProcW(hwnd, msg, w, l) },
        }
    }

    /// The old run's largest shown window that is not a tool window: its game window.
    fn window_of(pid: u32) -> Option<(HWND, RECT)> {
        struct Find {
            pid: u32,
            best: Option<(HWND, RECT)>,
        }
        unsafe extern "system" fn each(h: HWND, l: LPARAM) -> i32 {
            // SAFETY: `l` is the `Find` below, alive for the whole `EnumWindows` call;
            // the rest only asks about windows.
            unsafe {
                let f = &mut *(l as *mut Find);
                let mut owner = 0u32;
                GetWindowThreadProcessId(h, &mut owner);
                if owner != f.pid || IsWindowVisible(h) == 0 || IsIconic(h) != 0 || GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0 {
                    return 1;
                }
                let mut r: RECT = std::mem::zeroed();
                if GetWindowRect(h, &mut r) == 0 {
                    return 1;
                }
                let area = |r: &RECT| i64::from(r.right - r.left) * i64::from(r.bottom - r.top);
                if f.best.as_ref().is_none_or(|(_, b)| area(&r) > area(b)) {
                    f.best = Some((h, r));
                }
                1
            }
        }
        let mut f = Find { pid, best: None };
        // SAFETY: the callback only reads windows and writes `f`, which outlives the call.
        unsafe { EnumWindows(Some(each), &mut f as *mut Find as LPARAM) };
        f.best.filter(|(_, r)| r.right > r.left && r.bottom > r.top)
    }

    /// A copy of what the screen shows in `r` (an HBITMAP), or none.
    fn copy_screen(r: &RECT) -> Option<HBITMAP> {
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        // SAFETY: the screen's DC, released here; a bitmap and DC of this process, the DC
        // deleted here and the bitmap kept for the cover's paint.
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            if screen.is_null() {
                return None;
            }
            let mem = CreateCompatibleDC(screen);
            let bmp = CreateCompatibleBitmap(screen, w, h);
            let ok = !mem.is_null() && !bmp.is_null() && {
                let old = SelectObject(mem, bmp as HGDIOBJ);
                let ok = BitBlt(mem, 0, 0, w, h, screen, r.left, r.top, SRCCOPY | CAPTUREBLT) != 0;
                SelectObject(mem, old);
                ok
            };
            if !mem.is_null() {
                DeleteDC(mem);
            }
            ReleaseDC(std::ptr::null_mut(), screen);
            if ok {
                Some(bmp)
            } else {
                if !bmp.is_null() {
                    DeleteObject(bmp as HGDIOBJ);
                }
                None
            }
        }
    }

    pub fn up_over(pid: u32, given: Option<OldWindow>) -> Result<String, String> {
        let (covered, thread_aware) = per_monitor_aware(|| {
            let found = window_of(pid).map(|(_, r)| (IVec2::new(r.left, r.top), UVec2::new((r.right - r.left) as u32, (r.bottom - r.top) as u32)));
            let Some(((at, size), source)) = super::area(given, found) else {
                return Err(format!("the old run (process {pid}) has no window showing"));
            };
            let r = RECT { left: at.x, top: at.y, right: at.x + size.x as i32, bottom: at.y + size.y as i32 };
            put_up(r, source)
        });
        covered.map(|at| if thread_aware { format!("{at}, this thread per-monitor aware") } else { at })
    }

    /// Gives the cover's window to the caller, who waits [`PAINT_WAIT`] for it; `false` when
    /// it has given up: no other ever knows of the window, a topmost one.
    pub fn taken(to: &mpsc::SyncSender<Option<isize>>, window: isize) -> bool {
        to.send(Some(window)).is_ok()
    }

    fn put_up(r: RECT, source: String) -> Result<String, String> {
        if super::is_up() {
            return Err("a cover is up already".into());
        }
        let Some(bmp) = copy_screen(&r) else {
            return Err("the screen could not be copied".into());
        };
        PICTURE.store(bmp as isize, std::sync::atomic::Ordering::Relaxed);
        // No room in it: a window is given only to a caller that still waits ([`taken`]).
        let (tx, rx) = mpsc::sync_channel::<Option<isize>>(0);
        let spawned = std::thread::Builder::new().name("handoff cover".into()).spawn(move || { per_monitor_aware(move || {
            let class = wide("NVForeverHandoffCover");
            let picture = PICTURE.load(std::sync::atomic::Ordering::Relaxed) as HBITMAP;
            let wheel = wheel_in(picture, r.right - r.left, r.bottom - r.top);
            TURNING.set(wheel.map(|wheel| Turning { wheel, since: Instant::now(), drawn: Vec::new() }));
            // SAFETY: this thread's own standing: the start keeps every processor busy, and
            // the picture must move all the same; it needs a few thousandths of a second each.
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) };
            let title = wide("NVForever");
            // SAFETY: a window class and a window of this thread, whose messages the loop
            // below dispatches until the window is destroyed; the bitmap is deleted after.
            unsafe {
                let instance = GetModuleHandleW(std::ptr::null());
                let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
                RegisterClassW(&wc);
                let h = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST, class.as_ptr(), title.as_ptr(), WS_POPUP, r.left, r.top, r.right - r.left, r.bottom - r.top, std::ptr::null_mut(), std::ptr::null_mut(), instance, std::ptr::null());
                if h.is_null() {
                    let _ = tx.send(None);
                } else {
                    ShowWindow(h, SW_SHOWNOACTIVATE);
                    UpdateWindow(h);
                    SetTimer(h, 1, TURN_TICK_MS, None);
                    if !taken(&tx, h as isize) {
                        // Nobody would ever take it down: the loop below ends at once.
                        DestroyWindow(h);
                    }
                    let mut msg: MSG = std::mem::zeroed();
                    while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                let picture = PICTURE.swap(0, std::sync::atomic::Ordering::Relaxed);
                if picture != 0 {
                    DeleteObject(picture as HGDIOBJ);
                }
            }
        }); });
        if let Err(e) = spawned {
            return Err(format!("no thread for it: {e}"));
        }
        match rx.recv_timeout(PAINT_WAIT) {
            Ok(Some(h)) => {
                COVER.store(h, std::sync::atomic::Ordering::Relaxed);
                std::thread::sleep(COMPOSE_WAIT);
                // A DPI-unaware process reads the old window's place, and copies the screen,
                // scaled down on a scaled display (#6166): say which, for a report's log.
                // SAFETY: a plain query of this process's state.
                let aware = if unsafe { IsProcessDPIAware() } != 0 { "process DPI aware" } else { "process not DPI aware" };
                Ok(format!("{source}; {aware}"))
            }
            Ok(None) => Err("its window could not be made".into()),
            Err(_) => Err(format!("not painted within {} ms", PAINT_WAIT.as_millis())),
        }
    }

    pub fn close(h: isize) {
        // SAFETY: the cover's thread destroys its own window on this message.
        unsafe { PostMessageW(h as HWND, WM_CLOSE, 0, 0) };
    }

    /// Samples (16 by 16) of the window's inside that must not be black, and the level of
    /// red, green and blue together that counts as lit [engineering choice].
    const SAMPLES: i32 = 16;
    const LIT_SAMPLES: u32 = 8;
    const LIT_LEVEL: u32 = 48;

    pub fn drawn(window: isize) -> bool {
        let hwnd = window as HWND;
        // SAFETY: this run's own window, copied into bitmaps and DCs of this process, all
        // made, read and deleted here.
        unsafe {
            let mut r: RECT = std::mem::zeroed();
            if GetClientRect(hwnd, &mut r) == 0 || r.right <= 0 || r.bottom <= 0 {
                return false;
            }
            let screen = GetDC(std::ptr::null_mut());
            if screen.is_null() {
                return false;
            }
            let full = CreateCompatibleDC(screen);
            let full_bmp = CreateCompatibleBitmap(screen, r.right, r.bottom);
            let small = CreateCompatibleDC(screen);
            let small_bmp = CreateCompatibleBitmap(screen, SAMPLES, SAMPLES);
            let mut lit = 0;
            if !full.is_null() && !full_bmp.is_null() && !small.is_null() && !small_bmp.is_null() {
                let old_full = SelectObject(full, full_bmp as HGDIOBJ);
                let old_small = SelectObject(small, small_bmp as HGDIOBJ);
                if PrintWindow(hwnd, full, PW_CLIENTONLY | PW_RENDERFULLCONTENT) != 0 {
                    SetStretchBltMode(small, HALFTONE);
                    StretchBlt(small, 0, 0, SAMPLES, SAMPLES, full, 0, 0, r.right, r.bottom, SRCCOPY);
                    for y in 0..SAMPLES {
                        for x in 0..SAMPLES {
                            let c = GetPixel(small, x, y);
                            if (c & 0xFF) + ((c >> 8) & 0xFF) + ((c >> 16) & 0xFF) > LIT_LEVEL {
                                lit += 1;
                            }
                        }
                    }
                }
                SelectObject(full, old_full);
                SelectObject(small, old_small);
            }
            for dc in [full, small] {
                if !dc.is_null() {
                    DeleteDC(dc);
                }
            }
            for bmp in [full_bmp, small_bmp] {
                if !bmp.is_null() {
                    DeleteObject(bmp as HGDIOBJ);
                }
            }
            ReleaseDC(std::ptr::null_mut(), screen);
            lit >= LIT_SAMPLES
        }
    }

    pub fn in_front(cover: isize, window: isize) -> bool {
        use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindow, GW_HWNDNEXT};
        // SAFETY: only asks about windows; every handle comes from Windows' own list.
        unsafe {
            let mut c: RECT = std::mem::zeroed();
            if GetWindowRect(cover as HWND, &mut c) == 0 {
                return true;
            }
            let mut w = cover as HWND;
            for _ in 0..4096 {
                w = GetWindow(w, GW_HWNDNEXT);
                if w.is_null() {
                    return false;
                }
                if w as isize == window {
                    return true;
                }
                if IsWindowVisible(w) == 0 || IsIconic(w) != 0 || GetWindowLongPtrW(w, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0 {
                    continue;
                }
                let mut cloaked: u32 = 0;
                if DwmGetWindowAttribute(w, DWMWA_CLOAKED as u32, (&mut cloaked as *mut u32).cast(), 4) == 0 && cloaked != 0 {
                    continue;
                }
                let mut r: RECT = std::mem::zeroed();
                if GetWindowRect(w, &mut r) == 0 || r.right <= c.left || r.left >= c.right || r.bottom <= c.top || r.top >= c.bottom {
                    continue;
                }
                return false;
            }
            false
        }
    }

    pub fn raise_hard(window: isize) {
        use windows_sys::Win32::UI::WindowsAndMessaging::HWND_NOTOPMOST;
        // SAFETY: this run's own window, moved in the stack only, never activated.
        unsafe {
            SetWindowPos(window as HWND, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            SetWindowPos(window as HWND, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }

    pub fn raise(window: isize) {
        // SAFETY: this run's own window, moved in the stack only, never activated.
        unsafe {
            SetWindowPos(window as HWND, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn up_over(_pid: u32, _given: Option<super::OldWindow>) -> Result<String, String> {
        Err("not made on this system".into())
    }
    pub fn close(_h: isize) {}
    pub fn say(_h: isize) {}
    pub fn raise(_window: isize) {}
    pub fn raise_hard(_window: isize) {}
    pub fn in_front(_cover: isize, _window: isize) -> bool {
        true
    }
    pub fn drawn(_window: isize) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn a_cover_that_comes_too_late_for_its_caller_is_not_left_standing() {
        let (tx, rx) = std::sync::mpsc::sync_channel(0);
        let slow = std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(60)); imp::taken(&tx, 7) });
        assert!(rx.recv_timeout(std::time::Duration::from_millis(5)).is_err());
        drop(rx);
        assert!(!slow.join().unwrap(), "given up: the window goes");
        // Done just as the caller gives up: not taken either, as nobody has read it.
        let (tx, rx) = std::sync::mpsc::sync_channel(0);
        let late = std::thread::spawn(move || imp::taken(&tx, 7));
        std::thread::sleep(std::time::Duration::from_millis(30));
        drop(rx);
        assert!(!late.join().unwrap());
        let (tx, rx) = std::sync::mpsc::sync_channel(0);
        let quick = std::thread::spawn(move || imp::taken(&tx, 7));
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)), Ok(Some(7)));
        assert!(quick.join().unwrap());
    }

    const SIZE: UVec2 = UVec2::new(1280, 720);

    /// A dark picture with one bright block on the wheel, right of its middle, and one far
    /// from it.
    fn picture() -> Vec<u32> {
        let mut p = vec![0x0010_1010; (SIZE.x * SIZE.y) as usize];
        for (cx, cy) in [(640 + 40, 572), (100, 100)] {
            for y in cy - 4..cy + 5 {
                for x in cx - 4..cx + 5 {
                    p[(y * SIZE.x + x) as usize] = 0x00FF_FFFF;
                }
            }
        }
        p
    }

    fn bright(w: &Wheel, square: &[u32], dx: i32, dy: i32) -> bool {
        let mid = w.side as i32 / 2;
        square[((mid + dy) * w.side as i32 + mid + dx) as usize] & 0xFF > 0xC0
    }

    #[test]
    fn the_wheel_turns_clockwise_and_what_is_round_it_stays() {
        let p = picture();
        let w = Wheel::of(SIZE, &p).unwrap();
        assert!((124..=128).contains(&w.side), "the ring is 124 px across at 720: {}", w.side);
        let mut out = Vec::new();
        w.turned(0.0, &mut out);
        assert!(bright(&w, &out, 40, 0));
        w.turned(std::f32::consts::FRAC_PI_2, &mut out);
        assert!(bright(&w, &out, 0, 40), "a quarter turn clockwise takes it from the right to the bottom");
        assert!(!bright(&w, &out, 40, 0) && !bright(&w, &out, 0, -40));
        assert_eq!((out[0], out[w.side - 1]), (0x0010_1010, 0x0010_1010), "the corners");
        w.turned(std::f32::consts::TAU, &mut out);
        assert!(bright(&w, &out, 40, 0), "a whole turn");
    }

    #[test]
    fn a_picture_too_small_or_of_another_size_has_no_wheel() {
        assert_eq!(Wheel::of(UVec2::new(64, 48), &vec![0; 64 * 48]), None);
        assert_eq!(Wheel::of(SIZE, &[0; 16]), None);
        assert_eq!(Wheel::of(UVec2::new(100, 720), &vec![0; 72_000]), None, "narrower than the wheel");
    }

    #[test]
    fn colours_mix_byte_by_byte() {
        assert_eq!(mix(0x0000_FF00, 0x00FF_0000, 0.0), 0x0000_FF00);
        assert_eq!(mix(0x0000_FF00, 0x00FF_0000, 1.0), 0x00FF_0000);
        assert_eq!(mix(0x0000_0000, 0x0080_4020, 0.5), 0x0040_2010);
    }
}
