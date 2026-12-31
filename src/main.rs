// persian-tts: native Windows UI.
//
// The text box is the Windows EDIT control itself: Uniscribe
// shaping, bidi caret/selection, undo, IME, scrolling and
// clipboard are the operating system's, not a reimplementation.
// Chrome (labels, buttons, combos, waveform) is plain Win32.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::path::PathBuf;

use std::sync::Mutex;

#[cfg(windows)]
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE},
            Gdi::{
                AddFontMemResourceEx, Arc, BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, DeleteDC, SRCCOPY, CreatePen, CreateSolidBrush,
                ClientToScreen, DeleteObject, GetStockObject, NULL_BRUSH, DrawTextW, EndPaint, FillRect, InvalidateRect, LineTo, MoveToEx, Polygon, Rectangle, RoundRect,
                SelectObject, SetBkColor, SetBkMode, SetTextColor, DT_CENTER, DT_LEFT, DT_RIGHT, TRANSPARENT, DT_RTLREADING, DT_SINGLELINE, DT_NOCLIP,
                DT_VCENTER, FONT_CHARSET, FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION,
                FONT_QUALITY, HDC, HFONT, PAINTSTRUCT, PS_SOLID,
            },
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::{DRAWITEMSTRUCT, ODS_DISABLED, ODS_HOTLIGHT, ODS_SELECTED},
            Input::KeyboardAndMouse::{EnableWindow, SetFocus, VK_ESCAPE},
            WindowsAndMessaging::*,
        },
    },
};

const VAZIRMATN: &[u8] = include_bytes!("assets/Vazirmatn-Variable.ttf");

const SAMPLE_TEXT: &str = "سلام! این یک متن آزمایشی، برای سنجش خواندن فارسی است.\r\n\
نیم‌فاصله و عدد ۱۲۳ باید درست دیده شوند.\r\n\
قیمت نهایی ۲۵۰ هزار تومان است و جلسه، ساعت ۱۶:۳۰ شروع می‌شود.";

const ID_MODEL: usize = 101;
const ID_VOICE: usize = 102;
const ID_EDIT: usize = 103;
const ID_GENERATE: usize = 104;
const ID_CLEAR: usize = 105;
const ID_PLAY: usize = 106;
const ID_STOP: usize = 108;
const ID_SAVE: usize = 109;
const ID_STATUS: usize = 110;
const ID_WAVE: usize = 111;
const ID_MODEL_LABEL: usize = 112;
const ID_VOICE_LABEL: usize = 113;
const ID_TEXT_LABEL: usize = 114;
const ID_CLONE: usize = 115;
const ID_OPEN: usize = 116;
const ID_PASTE: usize = 117;
const ID_MODELS: usize = 118;

const WM_GEN_DONE: u32 = WM_APP + 1;

const BG: u32 = 0x001a_1411;
const PANEL: u32 = 0x002b_231f;
const TEXT_COLOR: u32 = 0x00f2_eee8;
const MUTED: u32 = 0x00a8_9d92;
const ACCENT: u32 = 0x0023_a6f5;
const ACCENT_HOVER: u32 = 0x0045_b8ff;
const PANEL_HOVER: u32 = 0x0032_2a26;
const BORDER: u32 = 0x004a_3d34;
const ON_ACCENT: u32 = 0x0014_1008;

struct Ui {
    edit: HWND,
    status: HWND,
    wave: HWND,
    model: HWND,
    voice: HWND,
    generate: HWND,
    model_idx: usize,
    voice_idx: usize,
    peaks: Vec<f32>,
    play_frac: f32,
    last_wav: Option<PathBuf>,
    clone_path: Option<PathBuf>,
    duration_ms: u32,
    paused: bool,
    playing: bool,
    busy: bool,
}

// HWNDs are only touched on the UI thread; generation results
// arrive by PostMessage.
unsafe impl Send for Ui {}
unsafe impl Sync for Ui {}

static UI: Mutex<Option<Ui>> = Mutex::new(None);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn child(
    parent: HWND,
    class: PCWSTR,
    text: &str,
    style: WINDOW_STYLE,
    ex: WINDOW_EX_STYLE,
    id: usize,
    hinst: HINSTANCE,
) -> HWND {
    let t = wide(text);
    CreateWindowExW(
        ex,
        class,
        PCWSTR(t.as_ptr()),
        style | WS_CHILD | WS_VISIBLE,
        0,
        0,
        10,
        10,
        Some(parent),
        Some(HMENU(id as *mut core::ffi::c_void)),
        Some(hinst),
        None,
    )
    .unwrap_or_default()
}

unsafe fn set_font(hwnd: HWND, font: HFONT) {
    SendMessageW(hwnd, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
}

const MODELS: [&str; 2] = ["پوکای مینی", "پوکا"];

fn voices_for(_model: usize) -> &'static [&'static str] {
    &["صدای فارسی", "انگلیسی آمریکایی زن ۱", "انگلیسی آمریکایی زن ۲", "انگلیسی آمریکایی مرد ۱", "انگلیسی آمریکایی مرد ۲", "انگلیسی بریتانیایی زن", "انگلیسی بریتانیایی مرد ۱", "انگلیسی بریتانیایی مرد ۲", "انگلیسی بریتانیایی مرد ۳", "انگلیسی استرالیایی مرد", "انگلیسی بین‌المللی زن", "انگلیسی بین‌المللی مرد"]
}

fn fa_num(v: f64) -> String {
    format!("{v:.1}")
        .chars()
        .map(|c| match c {
            '0'..='9' => char::from_u32('۰' as u32 + c as u32 - '0' as u32).unwrap(),
            '.' => '٫',
            other => other,
        })
        .collect()
}

unsafe fn refresh_pickers(ui: &Ui) {
    set_text(ui.model, &format!("{}  ▾", MODELS[ui.model_idx]));
    set_text(
        ui.voice,
        &format!("{}  ▾", voices_for(ui.model_idx)[ui.voice_idx]),
    );
    let _ = InvalidateRect(Some(ui.model), None, true);
    let _ = InvalidateRect(Some(ui.voice), None, true);
}

static POPUP_CHOICE: Mutex<Option<Option<usize>>> = Mutex::new(None);
static POPUP_SELECTED: Mutex<usize> = Mutex::new(0);
static POPUP_HOVER: Mutex<Option<usize>> = Mutex::new(None);

unsafe extern "system" fn popup_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            SetTimer(Some(hwnd), 7, 30, None);
            LRESULT(0)
        }
        WM_TIMER => {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let under = WindowFromPoint(pt);
            let id = GetDlgCtrlID(under);
            let hover = if id >= 201 { Some(id as usize) } else { None };
            let mut cur = POPUP_HOVER.lock().unwrap();
            if *cur != hover {
                let old = *cur;
                *cur = hover;
                drop(cur);
                for changed in [old, hover].into_iter().flatten() {
                    if let Ok(child) = GetDlgItem(Some(hwnd), changed as i32) {
                        let _ = InvalidateRect(Some(child), None, false);
                    }
                }
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xffff;
            if (201..=260).contains(&id) {
                *POPUP_CHOICE.lock().unwrap() = Some(Some(id - 201));
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DRAWITEM => {
            let item = &*(lparam.0 as *const DRAWITEMSTRUCT);
            draw_button(item);
            LRESULT(1)
        }
        WM_ACTIVATE => {
            if wparam.0 & 0xffff == WA_INACTIVE as usize {
                if POPUP_CHOICE.lock().unwrap().is_none() {
                    *POPUP_CHOICE.lock().unwrap() = Some(None);
                }
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 == VK_ESCAPE.0 as usize => {
            *POPUP_CHOICE.lock().unwrap() = Some(None);
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => {
            let hdc = HDC(wparam.0 as *mut core::ffi::c_void);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            rounded_panel(hdc, &rc, PANEL);
            LRESULT(1)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn pick_from_menu(hwnd: HWND, anchor: HWND, items: &[&str], selected: usize) -> Option<usize> {
    *POPUP_SELECTED.lock().unwrap() = selected;
    *POPUP_HOVER.lock().unwrap() = None;
    let hinst: HINSTANCE = GetModuleHandleW(None).unwrap().into();
    let class_name = w!("PersianTtsPopup");
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(popup_proc),
        hInstance: hinst,
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        lpszClassName: class_name,
        ..Default::default()
    };
    RegisterClassExW(&wc);
    let mut rc = RECT::default();
    let _ = GetWindowRect(anchor, &mut rc);
    let width = (rc.right - rc.left).max(220);
    let item_h = sc(40);
    let height = items.len() as i32 * item_h + 12;
    *POPUP_CHOICE.lock().unwrap() = None;
    let popup = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
        class_name,
        PCWSTR::null(),
        WS_POPUP | WS_VISIBLE,
        rc.right - width,
        rc.bottom + 6,
        width,
        height,
        Some(hwnd),
        None,
        Some(hinst),
        None,
    )
    .ok()?;
    let font_name = wide("Vazirmatn");
    let font = CreateFontW(
        -sc(18), 0, 0, 0, 500, 0, 0, 0, FONT_CHARSET(0), FONT_OUTPUT_PRECISION(0),
        FONT_CLIP_PRECISION(0), FONT_QUALITY(5), 0,
        PCWSTR(font_name.as_ptr()),
    );
    for (i, item) in items.iter().enumerate() {
        let b = child(
            popup,
            w!("BUTTON"),
            item,
            WINDOW_STYLE(BS_OWNERDRAW as u32),
            WS_EX_RTLREADING | WS_EX_RIGHT,
            201 + i,
            hinst,
        );
        let _ = MoveWindow(b, 6, 6 + i as i32 * item_h, width - 12, item_h - 4, true);
        set_font(b, font);
    }
    let _ = SetForegroundWindow(popup);
    let mut msg = MSG::default();
    while POPUP_CHOICE.lock().unwrap().is_none() {
        if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
            break;
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    POPUP_CHOICE.lock().unwrap().take().flatten()
}

unsafe fn set_text(hwnd: HWND, text: &str) {
    let t = wide(text);
    let _ = SetWindowTextW(hwnd, PCWSTR(t.as_ptr()));
}

unsafe fn get_text(hwnd: HWND) -> String {
    let len = GetWindowTextLengthW(hwnd);
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len as usize + 1];
    let got = GetWindowTextW(hwnd, &mut buf);
    String::from_utf16_lossy(&buf[..got.max(0) as usize])
}


unsafe fn update_edit_direction(edit: HWND) {
    // Direction follows the text: mostly Latin -> LTR,
    // mostly Arabic script -> RTL.
    let text = get_text(edit);
    let mut latin = 0usize;
    let mut arabic = 0usize;
    for c in text.chars() {
        match c {
            'a'..='z' | 'A'..='Z' => latin += 1,
            '\u{0600}'..='\u{06FF}' | '\u{FB50}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}' => {
                arabic += 1
            }
            _ => {}
        }
    }
    if latin == 0 && arabic == 0 {
        return;
    }
    let rtl = arabic >= latin;
    let cur = GetWindowLongPtrW(edit, GWL_EXSTYLE);
    let flags = (WS_EX_RTLREADING | WS_EX_RIGHT | WS_EX_LEFTSCROLLBAR).0 as isize;
    let next = if rtl { cur | flags } else { cur & !flags };
    if next != cur {
        SetWindowLongPtrW(edit, GWL_EXSTYLE, next);
        let _ = InvalidateRect(Some(edit), None, true);
    }
}

unsafe fn layout(hwnd: HWND) {
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let (w, h) = (rc.right, rc.bottom);
    let pad = sc(20);
    let gap = sc(12);
    let top_h = sc(38);
    let wave_h = sc(86);
    let btn_h = sc(42);
    let status_h = sc(24);
    // Narrow windows get two button rows instead of clipped labels.
    let btn_rows = if w < sc(900) { 2 } else { 1 };
    let btn_area = btn_rows * btn_h + (btn_rows - 1) * gap;
    let edit_h = (h - pad * 2 - sc(64) - top_h - gap - 22 - gap - wave_h - gap - btn_area - gap - status_h)
        .max(80);

    let ui = UI.lock().unwrap();
    let Some(ui) = ui.as_ref() else { return };
    let place = |id: usize, x: i32, y: i32, cw: i32, ch: i32| {
        if let Ok(c) = GetDlgItem(Some(hwnd), id as i32) {
            let _ = MoveWindow(c, x, y, cw, ch, true);
        }
    };
    place(ID_MODELS, pad, sc(18), sc(104), sc(36));
    // RTL row: model at the right, then voice.
    let group_w = ((w - pad * 2 - gap) / 2).max(160);
    let picker_w = group_w - sc(56);
    let y = pad + sc(64);
    place(ID_MODEL_LABEL, w - pad - sc(48), y + sc(4), sc(48), sc(30));
    place(ID_MODEL, w - pad - sc(56) - picker_w, y, picker_w, top_h);
    place(ID_VOICE_LABEL, pad + picker_w + sc(8), y + sc(4), sc(48), sc(30));
    place(ID_VOICE, pad, y, picker_w, top_h);

    let mut y = pad + sc(64) + top_h + gap;
    place(ID_TEXT_LABEL, w - pad - sc(80), y - sc(4), sc(80), sc(30));
    place(ID_PASTE, pad, y - sc(6), sc(40), sc(32));
    place(ID_OPEN, pad + sc(48), y - sc(6), sc(40), sc(32));
    place(ID_CLEAR, pad + sc(96), y - sc(6), sc(40), sc(32));
    y += 22 + gap;
    let _ = MoveWindow(ui.edit, pad + 14, y + 10, w - pad * 2 - 28, edit_h - 20, true);
    y += edit_h + gap;
    let _ = MoveWindow(ui.wave, pad, y, w - pad * 2, wave_h, true);
    y += wave_h + gap;
    // Buttons right-aligned: generate first at the right.
    let buttons = [
        (ID_GENERATE, 150),
        (ID_PLAY, 58),
        (ID_STOP, 58),
        (ID_SAVE, 130),
        (ID_CLONE, 130),
    ];
    // Scale button widths to the window so the row never
    // runs off the left edge.
    let available = (w - pad * 2).max(200);
    let per_row = if btn_rows == 2 { 5 } else { buttons.len() };
    for (row, chunk) in buttons.chunks(per_row).enumerate() {
        let total: i32 = chunk.iter().map(|(_, bw)| bw).sum::<i32>()
            + gap * (chunk.len() as i32 - 1);
        let mut x = w - pad;
        for (id, bw) in chunk {
            let scaled = bw * available / total.max(1);
            x -= scaled;
            place(*id, x, y + row as i32 * (btn_h + gap), scaled, btn_h);
            x -= gap;
        }
    }
    y += btn_area + gap;
    let _ = MoveWindow(ui.status, pad, y, w - pad * 2, status_h, true);
}


const WM_DL_PROGRESS: u32 = WM_APP + 2;
const MINI_FILES: &[(&str, u64)] = &[
    ("assets/LICENSES.md", 1729),
    ("assets/READINGS-LICENSES.txt", 2691),
    ("assets/en_gb.json.gz", 1425942),
    ("assets/en_pos.bin.gz", 1217674),
    ("assets/en_us.json.gz", 1347651),
    ("config.json", 1687),
    ("frontend-pin.json", 22034),
    ("model.safetensors", 151480484),
    ("tokenizer-v5.json", 961201),
    ("voices/ATTRIBUTION.md", 7961),
    ("voices/presets/en-au-m.safetensors", 8608),
    ("voices/presets/en-gb-f.safetensors", 8608),
    ("voices/presets/en-gb-m.safetensors", 8608),
    ("voices/presets/en-gb-m2.safetensors", 8608),
    ("voices/presets/en-gb-m3.safetensors", 6296),
    ("voices/presets/en-intl-f.safetensors", 8608),
    ("voices/presets/en-intl-m.safetensors", 8616),
    ("voices/presets/en-us-f.safetensors", 8608),
    ("voices/presets/en-us-f2.safetensors", 8616),
    ("voices/presets/en-us-m.safetensors", 7112),
    ("voices/presets/en-us-m2.safetensors", 8616),
    ("voices/presets/fa.safetensors", 8568),
    ("voices/voices.json", 19620)
];
const POKKA_FILES: &[(&str, u64)] = &[
    ("assets/LICENSES.md", 1729),
    ("assets/READINGS-LICENSES.txt", 2691),
    ("assets/en_gb.json.gz", 1425942),
    ("assets/en_pos.bin.gz", 1217674),
    ("assets/en_us.json.gz", 1347651),
    ("config.json", 1683),
    ("frontend-pin.json", 22034),
    ("model.safetensors", 486576568),
    ("tokenizer-v5.json", 961201),
    ("voices/ATTRIBUTION.md", 7961),
    ("voices/presets/en-au-m.safetensors", 8608),
    ("voices/presets/en-gb-f.safetensors", 8608),
    ("voices/presets/en-gb-m.safetensors", 8608),
    ("voices/presets/en-gb-m2.safetensors", 8608),
    ("voices/presets/en-gb-m3.safetensors", 6296),
    ("voices/presets/en-intl-f.safetensors", 8608),
    ("voices/presets/en-intl-m.safetensors", 8616),
    ("voices/presets/en-us-f.safetensors", 8608),
    ("voices/presets/en-us-f2.safetensors", 8616),
    ("voices/presets/en-us-m.safetensors", 7112),
    ("voices/presets/en-us-m2.safetensors", 8616),
    ("voices/presets/fa.safetensors", 8568),
    ("voices/voices.json", 25971)
];

// First run with only the exe: download the chosen model into the
// models folder with the curl.exe built into Windows. Large files
// come in 16 parallel range parts (a single connection is capped
// far below line speed), each part resumable, then joined.
static DL_CANCEL: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn curl_cmd() -> std::process::Command {
    let mut cmd = std::process::Command::new("curl.exe");
    cmd.stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

fn download_model(hwnd_raw: isize, model: usize) -> Result<(), String> {
    let (pack, remote, files) = if model == 0 {
        ("pokka-mini-q8", "pokka-mini-q8", MINI_FILES)
    } else {
        ("pokka-q8", "pokka-q8", POKKA_FILES)
    };
    DL_CANCEL.store(false, std::sync::atomic::Ordering::SeqCst);
    let dest = models_dir().join(pack);
    std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    let total: u64 = files.iter().map(|(_, s)| *s).sum();
    let report = |dest: &std::path::Path| {
        let done: u64 = files.iter().map(|(rel, size)| {
            let whole = std::fs::metadata(dest.join(rel))
                .map(|m| m.len().min(*size)).unwrap_or(0);
            if whole == *size {
                return whole;
            }
            let parts: u64 = (0..16)
                .map(|i| {
                    // Count both the saved part and the tail still
                    // downloading, or progress jumps at the end.
                    let saved = std::fs::metadata(dest.join(format!("{rel}.part{i}")))
                        .map(|m| m.len()).unwrap_or(0);
                    let tail = std::fs::metadata(dest.join(format!("{rel}.part{i}.tmp")))
                        .map(|m| m.len()).unwrap_or(0);
                    saved + tail
                })
                .sum();
            whole.max(parts.min(*size))
        }).sum();
        let pct = (done * 100 / total.max(1)) as usize;
        unsafe {
            let _ = PostMessageW(
                Some(HWND(hwnd_raw as *mut core::ffi::c_void)),
                WM_DL_PROGRESS, WPARAM(pct), LPARAM(0),
            );
        }
    };
    for (rel, size) in files {
        let path = dest.join(rel);
        if std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) == *size {
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let url = format!("https://huggingface.co/bgub/pokka/resolve/main/{remote}/{rel}");
        if *size <= 8 * 1024 * 1024 {
            let mut child = curl_cmd()
                .args(["-L", "--fail", "-C", "-", "-o"])
                .arg(&path).arg(&url)
                .spawn().map_err(|e| format!("curl: {e}"))?;
            loop {
                if DL_CANCEL.load(std::sync::atomic::Ordering::SeqCst) {
                    let _ = child.kill();
                    return Err("دانلود لغو شد.".into());
                }
                report(&dest);
                match child.try_wait() {
                    Ok(Some(st)) if st.success() => break,
                    Ok(Some(_)) => return Err("دانلود مدل کامل نشد؛ اینترنت را بررسی کن و دوباره بزن.".into()),
                    Ok(None) => std::thread::sleep(std::time::Duration::from_millis(300)),
                    Err(e) => return Err(e.to_string()),
                }
            }
            continue;
        }
        // 16 parallel range parts.
        let parts = 16u64;
        let chunk = size.div_ceil(parts);
        let mut children = Vec::new();
        for i in 0..parts {
            let start = i * chunk;
            if start >= *size {
                break;
            }
            let end = ((i + 1) * chunk).min(*size) - 1;
            let part = dest.join(format!("{rel}.part{i}"));
            let have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
            let want = end - start + 1;
            if have == want {
                continue;
            }
            if have > want {
                let _ = std::fs::remove_file(&part);
            }
            let have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
            let range = format!("{}-{}", start + have, end);
            let child = curl_cmd()
                .args(["-L", "--fail", "-r", &range, "-o"])
                .arg(format!("{}.tmp", part.display()))
                .arg(&url)
                .spawn().map_err(|e| format!("curl: {e}"))?;
            children.push((child, part, want));
        }
        // Wait for all parts together so cancel kills every connection.
        loop {
            if DL_CANCEL.load(std::sync::atomic::Ordering::SeqCst) {
                for (child, _, _) in children.iter_mut() {
                    let _ = child.kill();
                }
                return Err("دانلود لغو شد.".into());
            }
            report(&dest);
            let mut all_done = true;
            for (child, _, _) in children.iter_mut() {
                match child.try_wait() {
                    Ok(Some(st)) if st.success() => {}
                    Ok(Some(_)) => {
                        return Err("دانلود مدل کامل نشد؛ اینترنت را بررسی کن و دوباره بزن.".into())
                    }
                    Ok(None) => all_done = false,
                    Err(e) => return Err(e.to_string()),
                }
            }
            if all_done {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        for (_, part, want) in &children {
            let tmp = format!("{}.tmp", part.display());
            let tail = std::fs::read(&tmp).map_err(|e| e.to_string())?;
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new()
                .create(true).append(true).open(part)
                .map_err(|e| e.to_string())?;
            f.write_all(&tail).map_err(|e| e.to_string())?;
            drop(f);
            let _ = std::fs::remove_file(&tmp);
            if std::fs::metadata(part).map(|m| m.len()).unwrap_or(0) != *want {
                return Err("دانلود مدل کامل نشد؛ دوباره بزن تا از همان جا ادامه دهد.".into());
            }
        }
        // Join parts into the final file.
        {
            use std::io::Write;
            let mut out = std::fs::File::create(&path).map_err(|e| e.to_string())?;
            for i in 0..parts {
                let part = dest.join(format!("{rel}.part{i}"));
                if !part.exists() {
                    break;
                }
                let bytes = std::fs::read(&part).map_err(|e| e.to_string())?;
                out.write_all(&bytes).map_err(|e| e.to_string())?;
            }
        }
        if std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) != *size {
            return Err("دانلود مدل کامل نشد؛ دوباره بزن تا از همان جا ادامه دهد.".into());
        }
        for i in 0..parts {
            let _ = std::fs::remove_file(dest.join(format!("{rel}.part{i}")));
        }
        report(&dest);
    }
    Ok(())
}

const WM_DL_DONE: u32 = WM_APP + 3;
static MODELS_BUSY: Mutex<bool> = Mutex::new(false);
static MODELS_PCT: Mutex<Option<usize>> = Mutex::new(None);
static MODELS_MSG: Mutex<String> = Mutex::new(String::new());
static MODELS_HWND: Mutex<isize> = Mutex::new(0);
static MAIN_POS: Mutex<(i32, i32)> = Mutex::new((0, 0));

fn model_installed(model: usize) -> bool {
    find_bundle(if model == 0 { "pokka-mini-q8" } else { "pokka-q8" }).is_some()
}
fn model_mb(model: usize) -> u64 {
    let files = if model == 0 { MINI_FILES } else { POKKA_FILES };
    files.iter().map(|(_, s)| *s).sum::<u64>() / 1_048_576
}

unsafe fn paint_models(hwnd: HWND, hdc: HDC) {
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let brush = CreateSolidBrush(COLORREF(BG));
    FillRect(hdc, &rc, brush);
    let _ = DeleteObject(brush.into());
    let name = wide("Vazirmatn");
    let font = |size: i32, weight: i32| {
        CreateFontW(
            -sc(size), 0, 0, 0, weight, 0, 0, 0, FONT_CHARSET(0),
            FONT_OUTPUT_PRECISION(0), FONT_CLIP_PRECISION(0), FONT_QUALITY(5), 0,
            PCWSTR(name.as_ptr()),
        )
    };
    let draw = |text: &str, mut r: RECT, size: i32, weight: i32, color: u32| {
        let f = font(size, weight);
        let old = SelectObject(hdc, f.into());
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, COLORREF(color));
        let mut t = wide(text);
        let n = t.len() - 1;
        DrawTextW(hdc, &mut t[..n], &mut r, DT_RIGHT | DT_RTLREADING | DT_VCENTER | DT_SINGLELINE | DT_NOCLIP);
        SelectObject(hdc, old);
        let _ = DeleteObject(f.into());
    };
    draw("مدل‌ها", RECT { left: sc(28), top: sc(14), right: rc.right - sc(28), bottom: sc(56) }, 26, 800, TEXT_COLOR);
    let raw_path = models_dir().display().to_string();
    let models_dir = raw_path.trim_start_matches('\\').trim_start_matches('?').trim_start_matches('\\').to_string();
    // A path is Latin: left-aligned, left-to-right.
    {
        let f = font(14, 500);
        let old = SelectObject(hdc, f.into());
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, COLORREF(MUTED));
        let mut t = wide(&models_dir);
        let n = t.len() - 1;
        let mut r = RECT { left: sc(28), top: sc(52), right: rc.right - sc(28), bottom: sc(80) };
        DrawTextW(hdc, &mut t[..n], &mut r, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
        SelectObject(hdc, old);
        let _ = DeleteObject(f.into());
    }
    let descs = [
        "سریع روی پردازنده · فارسی و انگلیسی · کلون صدا",
        "کامل‌تر و کندتر · فارسی و انگلیسی · کلون صدا",
    ];
    for i in 0..2 {
        let top = sc(96) + i as i32 * sc(118);
        let card = RECT { left: sc(24), top, right: rc.right - sc(24), bottom: top + sc(102) };
        rounded_panel(hdc, &card, PANEL);
        draw(MODELS[i], RECT { left: sc(210), top: top + sc(12), right: card.right - sc(24), bottom: top + sc(48) }, 22, 700, TEXT_COLOR);
        draw(descs[i], RECT { left: sc(210), top: top + sc(46), right: card.right - sc(24), bottom: top + sc(72) }, 16, 500, MUTED);
        let installed = model_installed(i);
        let status = format!(
            "{} · {} مگابایت",
            if installed { "● نصب شده" } else { "○ نصب نشده" },
            fa_num(model_mb(i) as f64).replace("٫۰", "")
        );
        draw(&status, RECT { left: sc(210), top: top + sc(70), right: card.right - sc(24), bottom: top + sc(96) }, 16, 600,
             if installed { 0x00bf_d42d } else { ACCENT });
    }
    // Manual-download guide.
    let guide = RECT { left: sc(24), top: sc(340), right: rc.right - sc(24), bottom: sc(518) };
    rounded_panel(hdc, &guide, PANEL);
    draw("راهنمای دانلود دستی", RECT { left: sc(48), top: sc(350), right: guide.right - sc(24), bottom: sc(380) }, 17, 700, TEXT_COLOR);
    let lines = [
        "• از صفحه‌ی هاگینگ‌فیس، پوشه‌ی مدل را بگیرید.",
        "• محتویاتش را داخل پوشه‌ی هم‌نام در پوشه‌ی مدل‌ها بگذارید.",
        "• فایل اصلی مدل باید مستقیم داخل همان پوشه باشد، نه زیرپوشه.",
    ];
    for (i, line) in lines.iter().enumerate() {
        let top = sc(386) + i as i32 * sc(30);
        draw(line, RECT { left: sc(48), top, right: guide.right - sc(24), bottom: top + sc(28) }, 15, 500, MUTED);
    }
    {
        let f = font(14, 600);
        let old = SelectObject(hdc, f.into());
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, COLORREF(ACCENT));
        let mut t = wide("pokka-mini-q8        pokka-q8");
        let n = t.len() - 1;
        let mut r = RECT { left: sc(48), top: sc(480), right: guide.right - sc(24), bottom: sc(510) };
        DrawTextW(hdc, &mut t[..n], &mut r, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
        SelectObject(hdc, old);
        let _ = DeleteObject(f.into());
    }
    if let Some(pct) = *MODELS_PCT.lock().unwrap() {
        let bar = RECT { left: sc(24), top: sc(552), right: rc.right - sc(24), bottom: sc(560) };
        rounded_panel(hdc, &bar, PANEL_HOVER);
        let fill = RECT {
            left: bar.right - (bar.right - bar.left) * pct as i32 / 100,
            top: bar.top, right: bar.right, bottom: bar.bottom,
        };
        rounded_panel(hdc, &fill, ACCENT);
        draw(&format!("در حال دانلود… {}٪", fa_num(pct as f64).replace("٫۰", "")),
             RECT { left: sc(24), top: sc(522), right: rc.right - sc(48), bottom: sc(552) }, 16, 600, ACCENT);
    } else {
        let msg = MODELS_MSG.lock().unwrap().clone();
        if !msg.is_empty() {
            draw(&msg, RECT { left: sc(24), top: sc(522), right: rc.right - sc(48), bottom: sc(552) }, 16, 600, MUTED);
        }
    }
}

unsafe extern "system" fn models_proc(
    hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = wparam.0 & 0xffff;
            if id == 301 || id == 302 {
                let model = id - 301;
                if *MODELS_BUSY.lock().unwrap() {
                    DL_CANCEL.store(true, std::sync::atomic::Ordering::SeqCst);
                } else {
                    *MODELS_BUSY.lock().unwrap() = true;
                    *MODELS_PCT.lock().unwrap() = Some(0);
                    for b in [301, 302] {
                        if let Ok(c) = GetDlgItem(Some(hwnd), b) {
                            if b as usize == id {
                                set_text(c, "لغو دانلود");
                            } else {
                                let _ = EnableWindow(c, false);
                            }
                        }
                    }
                    let _ = InvalidateRect(Some(hwnd), None, false);
                    let raw = hwnd.0 as isize;
                    std::thread::spawn(move || {
                        let ok = download_model(raw, model).is_ok();
                        unsafe {
                            let _ = PostMessageW(
                                Some(HWND(raw as *mut core::ffi::c_void)),
                                WM_DL_DONE, WPARAM(ok as usize), LPARAM(model as isize),
                            );
                        }
                    });
                }
            } else if id == 303 {
                let _ = DestroyWindow(hwnd);
            } else if id == 305 {
                let _ = std::process::Command::new("cmd.exe")
                    .args(["/C", "start", "", "https://huggingface.co/bgub/pokka"])
                    .spawn();
            } else if id == 304 {
                let models = models_dir();
                let _ = std::fs::create_dir_all(&models);
                let _ = std::process::Command::new("explorer.exe")
                    .arg(&models)
                    .spawn();
            }
            LRESULT(0)
        }
        WM_DL_PROGRESS => {
            let old = *MODELS_PCT.lock().unwrap();
            *MODELS_PCT.lock().unwrap() = Some(wparam.0);
            if old != Some(wparam.0) {
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let strip = RECT { left: 0, top: sc(518), right: rc.right, bottom: sc(564) };
                let _ = InvalidateRect(Some(hwnd), Some(&strip), false);
            }
            LRESULT(0)
        }
        WM_DL_DONE => {
            *MODELS_BUSY.lock().unwrap() = false;
            *MODELS_PCT.lock().unwrap() = None;
            *MODELS_MSG.lock().unwrap() = if wparam.0 == 1 {
                "دانلود کامل شد؛ مدل آماده‌ی استفاده است.".into()
            } else {
                "دانلود کامل نشد؛ اینترنت را بررسی کن و دوباره بزن.".into()
            };
            for b in [301, 302] {
                if let Ok(c) = GetDlgItem(Some(hwnd), b) {
                    let _ = EnableWindow(c, true);
                    set_text(c, if model_installed((b - 301) as usize) { "بررسی فایل‌ها" } else { "دانلود" });
                }
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_DRAWITEM => {
            let item = &*(lparam.0 as *const DRAWITEMSTRUCT);
            draw_button(item);
            LRESULT(1)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            paint_models(hwnd, hdc);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_DESTROY => {
            *MODELS_HWND.lock().unwrap() = 0;
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn show_models(owner: HWND) {
    let hinst: HINSTANCE = GetModuleHandleW(None).unwrap().into();
    let class_name = w!("PersianTtsModels");
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(models_proc),
        hInstance: hinst,
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        lpszClassName: class_name,
        ..Default::default()
    };
    RegisterClassExW(&wc);
    // Match the monitor the main window is actually on, not the
    // system DPI from sign-in; a mismatch bitmap-scales text.
    #[link(name = "user32")]
    extern "system" {
        fn GetDpiForWindow(hwnd: HWND) -> u32;
    }
    let dpi = GetDpiForWindow(owner);
    if dpi > 0 {
        SCALE.store(dpi * 100 / 96, std::sync::atomic::Ordering::Relaxed);
    }
    write_models_readme(&models_dir());
    let existing = *MODELS_HWND.lock().unwrap();
    if existing != 0 && IsWindow(Some(HWND(existing as *mut core::ffi::c_void))).as_bool() {
        let _ = SetForegroundWindow(HWND(existing as *mut core::ffi::c_void));
        return;
    }
    *MODELS_MSG.lock().unwrap() = String::new();
    *MODELS_PCT.lock().unwrap() = None;
    let mut orc = RECT::default();
    let _ = GetWindowRect(owner, &mut orc);
    let (w, h) = (sc(620), sc(622));
    let x = (orc.left + orc.right) / 2 - w / 2;
    let y = (orc.top + orc.bottom) / 2 - h / 2;
    let Ok(win) = CreateWindowExW(
        WS_EX_TOOLWINDOW,
        class_name,
        PCWSTR::null(),
        WS_POPUP | WS_VISIBLE | WS_BORDER,
        x, y, w, h,
        Some(owner),
        None,
        Some(hinst),
        None,
    ) else { return };
    let font_name = wide("Vazirmatn");
    let font = CreateFontW(
        -sc(18), 0, 0, 0, 600, 0, 0, 0, FONT_CHARSET(0), FONT_OUTPUT_PRECISION(0),
        FONT_CLIP_PRECISION(0), FONT_QUALITY(5), 0,
        PCWSTR(font_name.as_ptr()),
    );
    let rtl = WS_EX_RTLREADING | WS_EX_RIGHT;
    for i in 0..2 {
        let top = sc(96) + i as i32 * sc(118);
        let label = if model_installed(i) { "بررسی فایل‌ها" } else { "دانلود" };
        let dl = child(
            win, w!("BUTTON"), label,
            WINDOW_STYLE(BS_OWNERDRAW as u32) | WS_TABSTOP, rtl, 301 + i, hinst,
        );
        let _ = MoveWindow(dl, sc(48), top + sc(28), sc(140), sc(46), true);
        set_font(dl, font);
    }
    let close = child(
        win, w!("BUTTON"), "بستن",
        WINDOW_STYLE(BS_OWNERDRAW as u32) | WS_TABSTOP, rtl, 303, hinst,
    );
    let _ = MoveWindow(close, sc(24), sc(562), sc(120), sc(42), true);
    set_font(close, font);
    let folder = child(
        win, w!("BUTTON"), "پوشه‌ی مدل‌ها",
        WINDOW_STYLE(BS_OWNERDRAW as u32) | WS_TABSTOP, rtl, 304, hinst,
    );
    let _ = MoveWindow(folder, sc(156), sc(562), sc(160), sc(42), true);
    set_font(folder, font);
    let hf = child(
        win, w!("BUTTON"), "صفحه‌ی هاگینگ‌فیس",
        WINDOW_STYLE(BS_OWNERDRAW as u32) | WS_TABSTOP, rtl, 305, hinst,
    );
    let _ = MoveWindow(hf, sc(328), sc(562), sc(190), sc(42), true);
    set_font(hf, font);
    *MODELS_HWND.lock().unwrap() = win.0 as isize;
    let _ = SetForegroundWindow(win);
}


unsafe fn start_generate(hwnd: HWND) {
    let (text, model, voice_idx, clone_path) = {
        let mut ui = UI.lock().unwrap();
        let Some(ui) = ui.as_mut() else { return };
        if ui.busy {
            return;
        }
        let model = ui.model_idx;
        let text = get_text(ui.edit);
        if text.trim().is_empty() {
            set_text(ui.status, "متن خالی است.");
            return;
        }
        ui.busy = true;
        mci("close tts");
        ui.playing = false;
        ui.paused = false;
        let _ = EnableWindow(ui.generate, false);
        set_text(ui.status, "در حال ساخت گفتار…");
        (text, model, ui.voice_idx, ui.clone_path.clone())
    };
    let hwnd_raw = hwnd.0 as isize;
    std::thread::spawn(move || {
        let pack = if model == 0 { "pokka-mini-q8" } else { "pokka-q8" };
        let result = if find_bundle(pack).is_none() {
            download_model(hwnd_raw, model)
                .and_then(|_| run_pokka(&text, model, voice_idx, clone_path.as_deref()))
        } else {
            run_pokka(&text, model, voice_idx, clone_path.as_deref())
        };
        let boxed = Box::into_raw(Box::new(result));
        let _ = PostMessageW(
            Some(HWND(hwnd_raw as *mut core::ffi::c_void)),
            WM_GEN_DONE,
            WPARAM(0),
            LPARAM(boxed as isize),
        );
    });
}


unsafe fn rounded_panel(hdc: HDC, rc: &RECT, color: u32) {
    let brush = CreateSolidBrush(COLORREF(color));
    let pen = CreatePen(PS_SOLID, 1, COLORREF(BORDER));
    let old_brush = SelectObject(hdc, brush.into());
    let old_pen = SelectObject(hdc, pen.into());
    let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, 24, 24);
    SelectObject(hdc, old_brush);
    SelectObject(hdc, old_pen);
    let _ = DeleteObject(brush.into());
    let _ = DeleteObject(pen.into());
}


unsafe fn paint_header(hdc: HDC, rc: &RECT) {
    // Amber-to-teal gradient band across the top.
    let band_h = sc(72);
    let steps = 48;
    for i in 0..steps {
        let t = i as f32 / steps as f32;
        let r = (245.0 + (45.0 - 245.0) * t) as u32;
        let g = (166.0 + (212.0 - 166.0) * t) as u32;
        let b = (35.0 + (191.0 - 35.0) * t) as u32;
        let x0 = rc.right * i / steps;
        let x1 = rc.right * (i + 1) / steps + 1;
        let brush = CreateSolidBrush(COLORREF((b << 16) | (g << 8) | r));
        let strip = RECT { left: x0, top: 0, right: x1, bottom: band_h };
        FillRect(hdc, &strip, brush);
        let _ = DeleteObject(brush.into());
    }
    // Sound-bars logo at the right.
    let logo_brush = CreateSolidBrush(COLORREF(ON_ACCENT));
    let heights = [14, 26, 38, 26, 14];
    for (i, h) in heights.iter().enumerate() {
        let x = rc.right - sc(28) - i as i32 * sc(11);
        let bar = RECT {
            left: x - sc(6),
            top: band_h / 2 - sc(*h) / 2,
            right: x,
            bottom: band_h / 2 + sc(*h) / 2,
        };
        let old_b = SelectObject(hdc, logo_brush.into());
        let pen = CreatePen(PS_SOLID, 1, COLORREF(ON_ACCENT));
        let old_p = SelectObject(hdc, pen.into());
        let _ = RoundRect(hdc, bar.left, bar.top, bar.right, bar.bottom, 6, 6);
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(pen.into());
    }
    let _ = DeleteObject(logo_brush.into());
    // Title and subtitle, right-aligned before the logo.
    let name = wide("Vazirmatn");
    let title_font = CreateFontW(
        -sc(26), 0, 0, 0, 800, 0, 0, 0, FONT_CHARSET(0), FONT_OUTPUT_PRECISION(0),
        FONT_CLIP_PRECISION(0), FONT_QUALITY(5), 0, PCWSTR(name.as_ptr()),
    );
    let sub_font = CreateFontW(
        -sc(16), 0, 0, 0, 500, 0, 0, 0, FONT_CHARSET(0), FONT_OUTPUT_PRECISION(0),
        FONT_CLIP_PRECISION(0), FONT_QUALITY(5), 0, PCWSTR(name.as_ptr()),
    );
    SetBkMode(hdc, TRANSPARENT);
    SetTextColor(hdc, COLORREF(ON_ACCENT));
    let old = SelectObject(hdc, title_font.into());
    let mut t = wide("گفتار");
    let tlen = t.len() - 1;
    let mut trc = RECT { left: sc(20), top: sc(6), right: rc.right - sc(104), bottom: sc(42) };
    DrawTextW(hdc, &mut t[..tlen], &mut trc, DT_RIGHT | DT_SINGLELINE);
    SelectObject(hdc, sub_font.into());
    let mut t = wide("تبدیل متن به صدا، روی رایانه‌ی شما");
    let tlen = t.len() - 1;
    let mut trc = RECT { left: sc(20), top: sc(42), right: rc.right - sc(104), bottom: sc(66) };
    DrawTextW(hdc, &mut t[..tlen], &mut trc, DT_RIGHT | DT_SINGLELINE);
    SelectObject(hdc, old);
    let _ = DeleteObject(title_font.into());
    let _ = DeleteObject(sub_font.into());
}

unsafe fn paint_panels(hwnd: HWND, hdc: HDC) {
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let brush = CreateSolidBrush(COLORREF(BG));
    FillRect(hdc, &rc, brush);
    let _ = DeleteObject(brush.into());
    paint_header(hdc, &rc);
    // Panel behind the edit control.
    let ui = UI.lock().unwrap();
    if let Some(ui) = ui.as_ref() {
        let mut erc = RECT::default();
        let _ = GetWindowRect(ui.edit, &mut erc);
        let mut origin = windows::Win32::Foundation::POINT { x: 0, y: 0 };
        let _ = ClientToScreen(hwnd, &mut origin);
        let panel = RECT {
            left: erc.left - origin.x - 14,
            top: erc.top - origin.y - 10,
            right: erc.right - origin.x + 14,
            bottom: erc.bottom - origin.y + 10,
        };
        rounded_panel(hdc, &panel, PANEL);
    }
}


unsafe fn draw_icon(hdc: HDC, panel: &RECT, id: usize, disabled: bool) {
    let color = if disabled { MUTED } else { TEXT_COLOR };
    let brush = CreateSolidBrush(COLORREF(color));
    let pen = CreatePen(PS_SOLID, 2, COLORREF(color));
    let old_brush = SelectObject(hdc, brush.into());
    let old_pen = SelectObject(hdc, pen.into());
    if matches!(id, ID_OPEN | ID_PASTE | ID_CLEAR | ID_CLONE) {
        SelectObject(hdc, GetStockObject(NULL_BRUSH));
    }
    let cx = if matches!(id, ID_SAVE | ID_CLONE) {
        panel.right - 20
    } else {
        (panel.left + panel.right) / 2
    };
    let cy = (panel.top + panel.bottom) / 2;
    match id {
        ID_PLAY => {
            let playing = {
                let ui = UI.lock().unwrap();
                ui.as_ref().map(|u| u.playing && !u.paused).unwrap_or(false)
            };
            if playing {
                for dx in [-7, 3] {
                    let r = RECT { left: cx + dx, top: cy - 8, right: cx + dx + 4, bottom: cy + 8 };
                    FillRect(hdc, &r, brush);
                }
            } else {
                let pts = [
                    POINT { x: cx - 6, y: cy - 9 },
                    POINT { x: cx - 6, y: cy + 9 },
                    POINT { x: cx + 9, y: cy },
                ];
                let _ = Polygon(hdc, &pts);
            }
        }
        ID_STOP => {
            let r = RECT { left: cx - 7, top: cy - 7, right: cx + 7, bottom: cy + 7 };
            FillRect(hdc, &r, brush);
        }
        ID_CLONE => {
            // Microphone: capsule, arc, stem.
            let _ = RoundRect(hdc, cx - 4, cy - 10, cx + 4, cy + 2, 8, 8);
            let _ = Arc(hdc, cx - 8, cy - 6, cx + 8, cy + 8, cx - 8, cy + 1, cx + 8, cy + 1);
            let _ = MoveToEx(hdc, cx, cy + 8, None);
            let _ = LineTo(hdc, cx, cy + 11);
        }
        ID_OPEN => {
            // Folder outline with tab.
            let _ = MoveToEx(hdc, cx - 9, cy - 6, None);
            let _ = LineTo(hdc, cx - 3, cy - 6);
            let _ = LineTo(hdc, cx - 1, cy - 3);
            let _ = LineTo(hdc, cx + 9, cy - 3);
            let _ = LineTo(hdc, cx + 9, cy + 7);
            let _ = LineTo(hdc, cx - 9, cy + 7);
            let _ = LineTo(hdc, cx - 9, cy - 6);
        }
        ID_PASTE => {
            // Two overlapping sheets.
            let _ = Rectangle(hdc, cx - 9, cy - 9, cx + 3, cy + 5);
            let _ = Rectangle(hdc, cx - 3, cy - 5, cx + 9, cy + 9);
        }
        ID_CLEAR => {
            // Trash can.
            let _ = MoveToEx(hdc, cx - 8, cy - 6, None);
            let _ = LineTo(hdc, cx + 8, cy - 6);
            let _ = MoveToEx(hdc, cx - 3, cy - 9, None);
            let _ = LineTo(hdc, cx + 3, cy - 9);
            let _ = MoveToEx(hdc, cx - 6, cy - 6, None);
            let _ = LineTo(hdc, cx - 5, cy + 9);
            let _ = LineTo(hdc, cx + 5, cy + 9);
            let _ = LineTo(hdc, cx + 6, cy - 6);
            let _ = MoveToEx(hdc, cx, cy - 2, None);
            let _ = LineTo(hdc, cx, cy + 5);
        }
        _ => {
            // Save: down arrow into a tray.
            let _ = MoveToEx(hdc, cx, cy - 9, None);
            let _ = LineTo(hdc, cx, cy + 3);
            let _ = MoveToEx(hdc, cx - 5, cy - 2, None);
            let _ = LineTo(hdc, cx, cy + 3);
            let _ = LineTo(hdc, cx + 5, cy - 2);
            let _ = MoveToEx(hdc, cx - 8, cy + 6, None);
            let _ = LineTo(hdc, cx - 8, cy + 10);
            let _ = LineTo(hdc, cx + 8, cy + 10);
            let _ = LineTo(hdc, cx + 8, cy + 6);
        }
    }
    SelectObject(hdc, old_brush);
    SelectObject(hdc, old_pen);
    let _ = DeleteObject(brush.into());
    let _ = DeleteObject(pen.into());
}

unsafe fn draw_button(item: &DRAWITEMSTRUCT) {
    let id = item.CtlID as usize;
    if (201..=260).contains(&id) {
        // Dropdown item: flat, right-aligned, amber check on the
        // current choice, warm tint on hover.
        let hover = *POPUP_HOVER.lock().unwrap() == Some(id);
        let selected = id - 201 == *POPUP_SELECTED.lock().unwrap();
        let hdc = item.hDC;
        let rc = item.rcItem;
        let fill = if hover { PANEL_HOVER } else { PANEL };
        let bg_brush = CreateSolidBrush(COLORREF(PANEL));
        FillRect(hdc, &rc, bg_brush);
        let _ = DeleteObject(bg_brush.into());
        if hover || selected {
            rounded_panel(hdc, &rc, fill);
        }
        if selected {
            // Amber dot at the right edge.
            let brush = CreateSolidBrush(COLORREF(ACCENT));
            let pen = CreatePen(PS_SOLID, 1, COLORREF(ACCENT));
            let ob = SelectObject(hdc, brush.into());
            let op = SelectObject(hdc, pen.into());
            let cy = (rc.top + rc.bottom) / 2;
            let _ = RoundRect(hdc, rc.right - sc(22), cy - sc(4), rc.right - sc(14), cy + sc(4), 8, 8);
            SelectObject(hdc, ob);
            SelectObject(hdc, op);
            let _ = DeleteObject(brush.into());
            let _ = DeleteObject(pen.into());
        }
        let text = get_text(item.hwndItem);
        let mut t = wide(&text);
        let tlen = t.len() - 1;
        SetBkColor(hdc, COLORREF(fill));
        SetTextColor(hdc, COLORREF(if selected { ACCENT } else { TEXT_COLOR }));
        let mut text_rc = rc;
        text_rc.right -= sc(34);
        text_rc.left += sc(12);
        DrawTextW(hdc, &mut t[..tlen], &mut text_rc,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
        return;
    }
    let pressed = item.itemState.0 & ODS_SELECTED.0 != 0;
    let hover = item.itemState.0 & ODS_HOTLIGHT.0 != 0;
    let disabled = item.itemState.0 & ODS_DISABLED.0 != 0;
    let primary = id == ID_GENERATE || id == 301 || id == 302;
    let fill = if disabled {
        PANEL
    } else if primary {
        if pressed { 0x0018_8fd8 } else if hover { ACCENT_HOVER } else { ACCENT }
    } else if pressed {
        0x004a_3d34
    } else if hover {
        PANEL_HOVER
    } else {
        PANEL
    };
    let hdc = item.hDC;
    let rc = item.rcItem;
    let bg_brush = CreateSolidBrush(COLORREF(if id == ID_MODELS { ACCENT } else { BG }));
    FillRect(hdc, &rc, bg_brush);
    let _ = DeleteObject(bg_brush.into());
    let inset = if pressed { 2 } else { 0 };
    let panel = RECT {
        left: rc.left + inset,
        top: rc.top + inset,
        right: rc.right - inset,
        bottom: rc.bottom - inset,
    };
    rounded_panel(hdc, &panel, fill);
    if matches!(id, ID_PLAY | ID_STOP | ID_SAVE | ID_CLONE | ID_OPEN | ID_PASTE | ID_CLEAR) {
        draw_icon(hdc, &panel, id, disabled);
        if !matches!(id, ID_SAVE | ID_CLONE) {
            return;
        }
    }
    let text = get_text(item.hwndItem);
    let mut t = wide(&text);
    let tlen = t.len() - 1;
    SetBkColor(hdc, COLORREF(fill));
    SetTextColor(
        hdc,
        COLORREF(if disabled { MUTED } else if primary { ON_ACCENT } else { TEXT_COLOR }),
    );
    let mut text_rc = panel;
    if matches!(id, ID_SAVE | ID_CLONE) {
        text_rc.right -= 26;
    }
    DrawTextW(
        hdc,
        &mut t[..tlen],
        &mut text_rc,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_RTLREADING,
    );
}

unsafe extern "system" fn wave_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_LBUTTONDOWN {
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let x = (lparam.0 & 0xffff) as i32;
        let duration = {
            let ui = UI.lock().unwrap();
            ui.as_ref().map(|u| u.duration_ms).unwrap_or(0)
        };
        if duration > 0 && rc.right > 0 {
            let pos = (x.max(0) as u64 * duration as u64 / rc.right as u64) as u32;
            mci(&format!("seek tts to {pos}"));
            mci("play tts");
            let mut ui = UI.lock().unwrap();
            if let Some(ui) = ui.as_mut() {
                ui.paused = false;
                ui.playing = true;
            }
            if let Ok(parent) = GetParent(hwnd) {
                refresh_play_icon(parent);
            }
        }
        return LRESULT(0);
    }
    if msg == WM_PAINT {
        let mut ps = PAINTSTRUCT::default();
        let screen = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let hdc = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, rc.right, rc.bottom);
        let old_bmp = SelectObject(hdc, bmp.into());
        let bg_brush = CreateSolidBrush(COLORREF(BG));
        FillRect(hdc, &rc, bg_brush);
        let _ = DeleteObject(bg_brush.into());
        rounded_panel(hdc, &rc, PANEL);
        let (peaks, play_frac) = {
            let ui = UI.lock().unwrap();
            ui.as_ref().map(|u| (u.peaks.clone(), u.play_frac)).unwrap_or_default()
        };
        if peaks.is_empty() {
            let name = wide("Vazirmatn");
            let font = CreateFontW(
                -sc(18), 0, 0, 0, 500, 0, 0, 0, FONT_CHARSET(0),
                FONT_OUTPUT_PRECISION(0), FONT_CLIP_PRECISION(0),
                FONT_QUALITY(5), 0, PCWSTR(name.as_ptr()),
            );
            let old_font = SelectObject(hdc, font.into());
            SetBkColor(hdc, COLORREF(PANEL));
            SetTextColor(hdc, COLORREF(MUTED));
            let mut t = wide("موج صدا پس از ساخت گفتار اینجا دیده می‌شود");
            let tlen = t.len() - 1;
            DrawTextW(
                hdc,
                &mut t[..tlen],
                &mut rc,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_RTLREADING,
            );
            SelectObject(hdc, old_font);
            let _ = DeleteObject(font.into());
        } else {
            let mid = rc.bottom / 2;
            let bw = (rc.right as f32 / peaks.len() as f32).max(1.0);
            for (i, peak) in peaks.iter().enumerate() {
                let t = i as f32 / peaks.len() as f32;
                let r = (245.0 + (45.0 - 245.0) * t) as u32;
                let g = (166.0 + (212.0 - 166.0) * t) as u32;
                let b = (35.0 + (191.0 - 35.0) * t) as u32;
                let dim = if t > play_frac { 0.35 } else { 1.0 };
                let pen = CreatePen(PS_SOLID, 3, COLORREF((((b as f32 * dim) as u32) << 16) | (((g as f32 * dim) as u32) << 8) | ((r as f32 * dim) as u32)));
                let old = SelectObject(hdc, pen.into());
                let x = (i as f32 * bw) as i32;
                let half = ((peak * rc.bottom as f32 * 0.46) as i32).max(2);
                let _ = MoveToEx(hdc, x, mid - half, None);
                let _ = LineTo(hdc, x, mid + half);
                SelectObject(hdc, old);
                let _ = DeleteObject(pen.into());
            }
            let x = (play_frac * rc.right as f32) as i32;
            let pen = CreatePen(PS_SOLID, 2, COLORREF(TEXT_COLOR));
            let old = SelectObject(hdc, pen.into());
            let _ = MoveToEx(hdc, x, 6, None);
            let _ = LineTo(hdc, x, rc.bottom - 6);
            SelectObject(hdc, old);
            let _ = DeleteObject(pen.into());
        }
        let _ = BitBlt(screen, 0, 0, rc.right, rc.bottom, Some(hdc), 0, 0, SRCCOPY);
        SelectObject(hdc, old_bmp);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(hdc);
        let _ = EndPaint(hwnd, &ps);
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_GETMINMAXINFO => {
            // Below this the Persian labels cannot fit; the
            // window simply refuses to shrink further.
            let info = &mut *(lparam.0 as *mut MINMAXINFO);
            info.ptMinTrackSize.x = sc(780);
            info.ptMinTrackSize.y = sc(600);
            LRESULT(0)
        }
        WM_MOVE => {
            let x = (lparam.0 & 0xffff) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xffff) as i16 as i32;
            let (ox, oy) = *MAIN_POS.lock().unwrap();
            *MAIN_POS.lock().unwrap() = (x, y);
            let models = *MODELS_HWND.lock().unwrap();
            if models != 0 && (ox, oy) != (0, 0) {
                let mhwnd = HWND(models as *mut core::ffi::c_void);
                let mut mrc = RECT::default();
                if GetWindowRect(mhwnd, &mut mrc).is_ok() {
                    let _ = SetWindowPos(
                        mhwnd, None,
                        mrc.left + (x - ox), mrc.top + (y - oy), 0, 0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
            LRESULT(0)
        }
        WM_SIZE => {
            layout(hwnd);
            // Full repaint: without it, resizing smears panels
            // and status text across the new area.
            let _ = InvalidateRect(Some(hwnd), None, true);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xffff;
            match id {
                ID_GENERATE => start_generate(hwnd),
                ID_CLEAR => {
                    let ui = UI.lock().unwrap();
                    if let Some(ui) = ui.as_ref() {
                        set_text(ui.edit, "");
                        let _ = SetFocus(Some(ui.edit));
                    }
                }
                ID_PLAY => {
                    let mut ui = UI.lock().unwrap();
                    if let Some(ui) = ui.as_mut() {
                        if ui.last_wav.is_none() {
                            set_text(ui.status, "هنوز صدایی ساخته نشده است.");
                        } else if ui.playing && !ui.paused {
                            ui.paused = true;
                            mci("pause tts");
                            set_text(ui.status, "مکث شد.");
                        } else if ui.paused {
                            ui.paused = false;
                        ui.playing = true;
                            mci("resume tts");
                            set_text(ui.status, "پخش ادامه دارد.");
                        } else if let Some(wav) = ui.last_wav.clone() {
                            play_wav(&wav);
                            ui.playing = true;
                            ui.paused = false;
                        ui.playing = true;
                        }
                        if let Ok(b) = GetDlgItem(Some(hwnd), ID_PLAY as i32) {
                            let _ = InvalidateRect(Some(b), None, true);
                        }
                    }
                }
                ID_STOP => {
                    stop_playback();
                    let mut ui = UI.lock().unwrap();
                    if let Some(ui) = ui.as_mut() {
                        ui.playing = false;
                        ui.paused = false;
                    }
                    if let Ok(b) = GetDlgItem(Some(hwnd), ID_PLAY as i32) {
                        let _ = InvalidateRect(Some(b), None, true);
                    }
                }
                ID_CLONE => {
                    if let Some(path) = pick_wav_file(hwnd) {
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let mut ui = UI.lock().unwrap();
                        if let Some(ui) = ui.as_mut() {
                            ui.clone_path = Some(path);
                            set_text(
                                ui.status,
                                &format!("صدای مرجع کلون انتخاب شد: {name}"),
                            );
                        }
                    }
                }
                ID_SAVE => {
                    let wav = {
                        let ui = UI.lock().unwrap();
                        ui.as_ref().and_then(|u| u.last_wav.clone())
                    };
                    match wav {
                        Some(wav) => {
                            if let Some(dest) = save_wav_dialog(hwnd) {
                                let ok = if dest.extension().is_some_and(|e| e.eq_ignore_ascii_case("opus")) {
                                    save_opus(&wav, &dest)
                                } else {
                                    std::fs::copy(&wav, &dest).is_ok()
                                };
                                let ui = UI.lock().unwrap();
                                if let Some(ui) = ui.as_ref() {
                                    set_text(
                                        ui.status,
                                        if ok { "صدا ذخیره شد." } else { "ذخیره نشد." },
                                    );
                                }
                            }
                        }
                        None => {
                            let ui = UI.lock().unwrap();
                            if let Some(ui) = ui.as_ref() {
                                set_text(ui.status, "هنوز صدایی ساخته نشده است.");
                            }
                        }
                    }
                }
                ID_OPEN => {
                    if let Some(path) = pick_text_file(hwnd) {
                        if let Ok(text) = std::fs::read_to_string(&path) {
                            let ui = UI.lock().unwrap();
                            if let Some(ui) = ui.as_ref() {
                                set_text(ui.edit, &text.replace('\n', "\r\n"));
                            }
                        }
                    }
                }
                ID_PASTE => {
                    let ui = UI.lock().unwrap();
                    if let Some(ui) = ui.as_ref() {
                        SendMessageW(ui.edit, WM_PASTE, None, None);
                        let _ = SetFocus(Some(ui.edit));
                    }
                }
                ID_MODELS => show_models(hwnd),
                ID_MODEL => {
                    let (anchor, selected) = {
                        let ui = UI.lock().unwrap();
                        match ui.as_ref() {
                            Some(u) => (Some(u.model), u.model_idx),
                            None => (None, 0),
                        }
                    };
                    if let Some(anchor) = anchor {
                        if let Some(idx) = pick_from_menu(hwnd, anchor, &MODELS, selected) {
                            let mut ui = UI.lock().unwrap();
                            if let Some(ui) = ui.as_mut() {
                                ui.model_idx = idx;
                                ui.voice_idx = 0;
                                refresh_pickers(ui);
                                set_text(ui.status, &format!("آماده است. مدل {} وصل است.", MODELS[idx]));
                            }
                        }
                    }
                }
                ID_VOICE => {
                    let (anchor, items, selected) = {
                        let ui = UI.lock().unwrap();
                        match ui.as_ref() {
                            Some(u) => (Some(u.voice), voices_for(u.model_idx), u.voice_idx),
                            None => (None, &[][..], 0),
                        }
                    };
                    if let Some(anchor) = anchor {
                        if let Some(idx) = pick_from_menu(hwnd, anchor, items, selected) {
                            let mut ui = UI.lock().unwrap();
                            if let Some(ui) = ui.as_mut() {
                                ui.voice_idx = idx;
                                refresh_pickers(ui);
                            }
                        }
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_TIMER => {
            {
                let ui = UI.lock().unwrap();
                if let Some(ui) = ui.as_ref() {
                    update_edit_direction(ui.edit);
                }
            }
            // Natural end of playback flips the icon back.
            let mode = mci_query("status tts mode");
            {
                let pos: f32 = mci_query("status tts position").parse().unwrap_or(0.0);
                let mut ui = UI.lock().unwrap();
                if let Some(ui) = ui.as_mut() {
                    if ui.duration_ms > 0 {
                        ui.play_frac = (pos / ui.duration_ms as f32).clamp(0.0, 1.0);
                        let _ = InvalidateRect(Some(ui.wave), None, false);
                    }
                }
            }
            let mut ui = UI.lock().unwrap();
            if let Some(ui) = ui.as_mut() {
                if ui.playing && !ui.paused && mode != "playing" {
                    ui.playing = false;
                    refresh_play_icon(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_DL_PROGRESS => {
            let ui = UI.lock().unwrap();
            if let Some(ui) = ui.as_ref() {
                set_text(ui.status, &format!("در حال دانلود مدل… {}٪", fa_num(wparam.0 as f64).replace("٫۰","")));
            }
            LRESULT(0)
        }
        WM_GEN_DONE => {
            let result = *Box::from_raw(lparam.0 as *mut Result<GenResult, String>);
            let mut ui = UI.lock().unwrap();
            if let Some(ui) = ui.as_mut() {
                ui.busy = false;
                let _ = EnableWindow(ui.generate, true);
                match result {
                    Ok(gen) => {
                        ui.peaks = gen.peaks.clone();
                        ui.last_wav = Some(gen.wav.clone());
                        ui.duration_ms = (gen.audio_s * 1000.0) as u32;
                        ui.paused = false;
                        ui.playing = true;
                        set_text(
                            ui.status,
                            &format!(
                                "بارگذاری مدل {} ثانیه · ساخت {} ثانیه · صدا {} ثانیه · {} برابر زمان واقعی",
                                fa_num(gen.load_s), fa_num(gen.gen_s),
                                fa_num(gen.audio_s), fa_num(gen.realtime_x)
                            ),
                        );
                        let _ = InvalidateRect(Some(ui.wave), None, true);
                        play_wav(&gen.wav);
                        refresh_play_icon(hwnd);
                    }
                    Err(e) => set_text(ui.status, &format!("خطا: {e}")),
                }
            }
            LRESULT(0)
        }
        WM_CTLCOLORSTATIC => {
            let hdc = HDC(wparam.0 as *mut core::ffi::c_void);
            SetBkColor(hdc, COLORREF(BG));
            SetTextColor(hdc, COLORREF(MUTED));
            static BG_BRUSH: std::sync::OnceLock<isize> = std::sync::OnceLock::new();
            LRESULT(*BG_BRUSH.get_or_init(|| CreateSolidBrush(COLORREF(BG)).0 as isize))
        }
        WM_CTLCOLOREDIT => {
            let hdc = HDC(wparam.0 as *mut core::ffi::c_void);
            SetBkColor(hdc, COLORREF(PANEL));
            SetTextColor(hdc, COLORREF(TEXT_COLOR));
            static PANEL_BRUSH: std::sync::OnceLock<isize> = std::sync::OnceLock::new();
            LRESULT(*PANEL_BRUSH.get_or_init(|| CreateSolidBrush(COLORREF(PANEL)).0 as isize))
        }
        WM_DRAWITEM => {
            let item = &*(lparam.0 as *const DRAWITEMSTRUCT);
            draw_button(item);
            LRESULT(1)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            paint_panels(hwnd, hdc);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_ERASEBKGND => {
            let hdc = HDC(wparam.0 as *mut core::ffi::c_void);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let brush = CreateSolidBrush(COLORREF(BG));
            FillRect(hdc, &rc, brush);
            let _ = DeleteObject(brush.into());
            LRESULT(1)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(windows)]
static SCALE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(100);

fn sc(v: i32) -> i32 {
    v * SCALE.load(std::sync::atomic::Ordering::Relaxed) as i32 / 100
}

fn main() {
    unsafe {
        // Per-monitor DPI awareness: without it Windows bitmap-
        // scales the whole window and every text looks blurred.
        #[link(name = "user32")]
        extern "system" {
            fn SetProcessDpiAwarenessContext(ctx: isize) -> i32;
            fn GetDpiForSystem() -> u32;
        }
        SetProcessDpiAwarenessContext(-4);
        let dpi = GetDpiForSystem();
        if dpi > 0 {
            SCALE.store(dpi * 100 / 96, std::sync::atomic::Ordering::Relaxed);
        }
        // Private Vazirmatn for this process only.
        let mut fonts: u32 = 0;
        AddFontMemResourceEx(
            VAZIRMATN.as_ptr() as *const core::ffi::c_void,
            VAZIRMATN.len() as u32,
            None,
            &mut fonts,
        );
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap().into();
        let class_name = w!("PersianTtsMain");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: LoadIconW(Some(hinst), PCWSTR(1 as *const u16)).unwrap_or_default(),
            hIconSm: LoadIconW(Some(hinst), PCWSTR(1 as *const u16)).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let wave_class = w!("PersianTtsWave");
        let wc2 = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wave_proc),
            hInstance: hinst,
            lpszClassName: wave_class,
            ..Default::default()
        };
        RegisterClassExW(&wc2);

        let title = wide("تبدیل متن به گفتار فارسی");
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class_name,
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            sc(980),
            sc(720),
            None,
            None,
            Some(hinst),
            None,
        )
        .unwrap();

        let dark: i32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const i32 as *const core::ffi::c_void,
            4,
        );

        let font_name = wide("Vazirmatn");
        let font = CreateFontW(
            -sc(20), 0, 0, 0, 400, 0, 0, 0, FONT_CHARSET(0), FONT_OUTPUT_PRECISION(0),
            FONT_CLIP_PRECISION(0), FONT_QUALITY(5), 0,
            PCWSTR(font_name.as_ptr()),
        );
        let small = CreateFontW(
            -sc(18), 0, 0, 0, 500, 0, 0, 0, FONT_CHARSET(0), FONT_OUTPUT_PRECISION(0),
            FONT_CLIP_PRECISION(0), FONT_QUALITY(5), 0,
            PCWSTR(font_name.as_ptr()),
        );

        let rtl = WS_EX_RTLREADING | WS_EX_RIGHT | WS_EX_LEFTSCROLLBAR;
        let label_style = WINDOW_STYLE(0x0000_0002); // SS_RIGHT
        let model_label = child(hwnd, w!("STATIC"), "مدل", label_style, rtl, ID_MODEL_LABEL, hinst);
        let voice_label = child(hwnd, w!("STATIC"), "صدا", label_style, rtl, ID_VOICE_LABEL, hinst);
        let text_label = child(hwnd, w!("STATIC"), "متن", label_style, rtl, ID_TEXT_LABEL, hinst);
        let picker_style = WINDOW_STYLE(BS_OWNERDRAW as u32) | WS_TABSTOP;
        let model = child(hwnd, w!("BUTTON"), "", picker_style, rtl, ID_MODEL, hinst);
        let voice = child(hwnd, w!("BUTTON"), "", picker_style, rtl, ID_VOICE, hinst);

        let edit_style = WINDOW_STYLE(
            (ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32,
        ) | WS_VSCROLL | WS_TABSTOP;
        let edit = child(hwnd, w!("EDIT"), SAMPLE_TEXT, edit_style, rtl, ID_EDIT, hinst);

        let wave = child(
            hwnd,
            wave_class,
            "",
            WINDOW_STYLE(0),
            WINDOW_EX_STYLE::default(),
            ID_WAVE,
            hinst,
        );

        let btn = |text: &str, id: usize| {
            child(
                hwnd,
                w!("BUTTON"),
                text,
                WINDOW_STYLE(BS_OWNERDRAW as u32) | WS_TABSTOP,
                rtl,
                id,
                hinst,
            )
        };
        let generate = btn("ساخت گفتار", ID_GENERATE);
        btn("پاک کردن متن", ID_CLEAR);
        btn("پخش", ID_PLAY);
        btn("توقف", ID_STOP);
        btn("ذخیره‌ی صدا", ID_SAVE);
        btn("کلون صدا", ID_CLONE);
        btn("باز کردن متن", ID_OPEN);
        btn("چسباندن", ID_PASTE);
        btn("مدل‌ها", ID_MODELS);

        let status = child(
            hwnd,
            w!("STATIC"),
            "آماده است. مدل پوکا وصل است.",
            label_style,
            rtl,
            ID_STATUS,
            hinst,
        );

        for c in [model_label, voice_label, text_label, model, voice, status] {
            set_font(c, small);
        }
        set_font(edit, font);
        {
            #[link(name = "uxtheme")]
            extern "system" {
                fn SetWindowTheme(hwnd: HWND, sub_app: PCWSTR, sub_id: PCWSTR) -> i32;
            }
            let theme = wide("DarkMode_Explorer");
            SetWindowTheme(edit, PCWSTR(theme.as_ptr()), PCWSTR::null());
        }
        for id in [ID_GENERATE, ID_CLEAR, ID_PLAY, ID_STOP, ID_SAVE, ID_CLONE, ID_OPEN, ID_PASTE, ID_MODELS] {
            if let Ok(c) = GetDlgItem(Some(hwnd), id as i32) {
                set_font(c, small);
            }
        }

        *UI.lock().unwrap() = Some(Ui {
            edit,
            status,
            wave,
            model,
            voice,
            generate,
            model_idx: 1, // full Pokka is the default
            voice_idx: 0,
            peaks: Vec::new(),
        play_frac: 0.0,
            last_wav: None,
            clone_path: None,
            duration_ms: 0,
            paused: false,
            playing: false,
            busy: false,
        });
        {
            let ui = UI.lock().unwrap();
            if let Some(ui) = ui.as_ref() {
                refresh_pickers(ui);
            }
        }
        layout(hwnd);
        SetTimer(Some(hwnd), 1, 30, None);
        let _ = SetFocus(Some(edit));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("persian-tts is a Windows app");
}
struct GenResult {
    wav: PathBuf,
    peaks: Vec<f32>,
    load_s: f64,
    gen_s: f64,
    audio_s: f64,
    realtime_x: f64,
}

fn compute_peaks(audio: &[f32], count: usize) -> Vec<f32> {
    if audio.is_empty() {
        return Vec::new();
    }
    let bucket = (audio.len() / count).max(1);
    audio
        .chunks(bucket)
        .map(|chunk| chunk.iter().fold(0.0f32, |m, s| m.max(s.abs())))
        .collect()
}

fn mci(command: &str) {
    #[cfg(windows)]
    {
        #[link(name = "winmm")]
        extern "system" {
            fn mciSendStringW(
                command: *const u16,
                ret: *mut u16,
                ret_len: u32,
                hwnd: *mut core::ffi::c_void,
            ) -> u32;
        }
        let wide = wide(command);
        unsafe {
            mciSendStringW(wide.as_ptr(), std::ptr::null_mut(), 0, std::ptr::null_mut())
        };
    }
    #[cfg(not(windows))]
    {
        let _ = command;
    }
}


unsafe fn refresh_play_icon(hwnd: HWND) {
    if let Ok(b) = GetDlgItem(Some(hwnd), ID_PLAY as i32) {
        let _ = InvalidateRect(Some(b), None, true);
    }
}

fn mci_query(command: &str) -> String {
    #[cfg(windows)]
    {
        #[link(name = "winmm")]
        extern "system" {
            fn mciSendStringW(
                command: *const u16,
                ret: *mut u16,
                ret_len: u32,
                hwnd: *mut core::ffi::c_void,
            ) -> u32;
        }
        let wide = wide(command);
        let mut buf = [0u16; 64];
        unsafe {
            mciSendStringW(wide.as_ptr(), buf.as_mut_ptr(), 64, std::ptr::null_mut());
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(64);
        String::from_utf16_lossy(&buf[..end])
    }
    #[cfg(not(windows))]
    {
        let _ = command;
        String::new()
    }
}

fn play_wav(wav: &PathBuf) {
    mci("close tts");
    mci(&format!(
        "open \"{}\" type waveaudio alias tts",
        wav.display()
    ));
    mci("set tts time format milliseconds");
    mci("play tts from 0");
}

fn stop_playback() {
    mci("stop tts");
    mci("seek tts to 0");
}

// The one models folder: where an installed model already is,
// otherwise beside the exe. Download, status and the folder
// button all use this, so they can never disagree.
fn write_models_readme(dir: &std::path::Path) {
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::remove_file(dir.join("README.txt"));
    let html = r#"<!DOCTYPE html>
<html lang="fa" dir="rtl"><head><meta charset="utf-8">
<title>راهنمای مدل‌ها</title>
<style>
body{margin:0;background:#11161d;color:#eef2f5;font-family:Vazirmatn,Tahoma,sans-serif;line-height:2}
main{max-width:760px;margin:40px auto;padding:0 24px}
h1{font-size:34px;margin:0}
.sub{color:#9fb0bd;margin-bottom:28px}
.card{background:#1a222c;border:1px solid #2b3745;border-radius:18px;padding:20px 24px;margin:16px 0}
.name{font-size:22px;font-weight:700}
.folder{direction:ltr;text-align:left;color:#f5b83d;font-weight:700}
a{color:#2dd4bf}
li{margin:6px 0}
code{direction:ltr;unicode-bidi:isolate;color:#f5b83d}
</style></head><body><main>
<h1>راهنمای مدل‌ها</h1>
<div class="sub">تبدیل متن به صدا، روی رایانه‌ی شما</div>
<div class="card"><div class="name">پوکای مینی</div>
<div>مدل سریع روی پردازنده؛ فارسی و انگلیسی؛ کلون صدا</div>
<div class="folder">pokka-mini-q8</div>
<a href="https://huggingface.co/bgub/pokka/tree/main/pokka-mini-q8">صفحه‌ی دانلود در هاگینگ‌فیس</a></div>
<div class="card"><div class="name">پوکا</div>
<div>مدل کامل‌تر و کندتر؛ فارسی و انگلیسی؛ کلون صدا</div>
<div class="folder">pokka-q8</div>
<a href="https://huggingface.co/bgub/pokka/tree/main/pokka-q8">صفحه‌ی دانلود در هاگینگ‌فیس</a></div>
<div class="card"><div class="name">دانلود دستی</div>
<ol>
<li>از صفحه‌ی هاگینگ‌فیس، پوشه‌ی مدل را بگیرید.</li>
<li>همان پوشه را داخل پوشه‌ی مدل‌ها بگذارید.</li>
<li>فایل اصلی مدل باید مستقیم داخل همان پوشه باشد، نه در زیرپوشه.</li>
</ol>
<div>فایل‌های لازم هر مدل:</div>
<ul>
<li><code>model.safetensors</code></li>
<li><code>config.json</code></li>
<li><code>tokenizer-v5.json</code></li>
<li><code>assets</code></li>
<li><code>voices</code></li>
</ul></div>
</main></body></html>"#;
    let _ = std::fs::write(dir.join("راهنمای-مدل‌ها.html"), html);
}

fn models_dir() -> PathBuf {
    if let Some(bundle) = find_bundle("pokka-mini-q8").or_else(|| find_bundle("pokka-q8")) {
        if let Some(parent) = bundle.parent() {
            let parent = parent.to_path_buf();
            return std::fs::canonicalize(&parent).unwrap_or(parent);
        }
    }
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("models")))
        .unwrap_or_else(|| PathBuf::from("models"))
}

fn find_bundle(pack: &str) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("models").join(pack));
            candidates.push(
                dir.join("..")
                    .join("..")
                    .join("models")
                    .join(pack),
            );
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("models").join(pack));
    }
    candidates
        .into_iter()
        .find(|bundle| bundle.join("model.safetensors").exists())
}

struct Engine {
    runtime: pokka_core::Runtime,
    frontend: pokka_core::PokkaFrontend,
}

static ENGINE: std::sync::Mutex<Option<(usize, Engine)>> = std::sync::Mutex::new(None);

fn write_wav(path: &PathBuf, samples: &[f32]) -> Result<(), String> {
    let mut bytes = Vec::with_capacity(44 + samples.len() * 2);
    let data_len = (samples.len() * 2) as u32;
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
    bytes.extend_from_slice(&1u16.to_le_bytes()); // mono
    bytes.extend_from_slice(&24_000u32.to_le_bytes());
    bytes.extend_from_slice(&48_000u32.to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * 32767.0) as i16;
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    std::fs::write(path, bytes).map_err(|e| e.to_string())
}

fn split_short_head(chunk: &str) -> Option<(String, String)> {
    let pos = chunk.find(['!', '؟', '.'])?;
    let (head, rest) = chunk.split_at(pos + chunk[pos..].chars().next().unwrap().len_utf8());
    if head.split_whitespace().count() <= 3 && !rest.trim().is_empty() {
        Some((head.trim().to_string(), rest.trim().to_string()))
    } else {
        None
    }
}

fn trim_after_first_pause(samples: &[f32]) -> &[f32] {
    let frame = 240; // 10 ms at 24 kHz
    let mut speech_started = false;
    let mut silent_frames = 0usize;
    for (i, window) in samples.chunks(frame).enumerate() {
        let loud = window.iter().any(|s| s.abs() > 0.02);
        if loud {
            speech_started = true;
            silent_frames = 0;
        } else if speech_started {
            silent_frames += 1;
            if silent_frames >= 30 {
                let end = ((i + 1) * frame).min(samples.len());
                return &samples[..end];
            }
        }
    }
    samples
}


fn resample(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || samples.is_empty() {
        return samples.iter().take(30 * to as usize).copied().collect();
    }
    let count = ((samples.len() as f64 * to as f64 / from as f64) as usize)
        .min(30 * to as usize);
    (0..count)
        .map(|i| {
            let pos = i as f64 * from as f64 / to as f64;
            let index = pos.floor() as usize;
            let frac = (pos - index as f64) as f32;
            let a = samples[index.min(samples.len() - 1)];
            let b = samples[(index + 1).min(samples.len() - 1)];
            a + (b - a) * frac
        })
        .collect()
}

#[cfg(windows)]
unsafe fn pick_file(hwnd: HWND, filter_text: &str, save: bool) -> Option<PathBuf> {
    #[repr(C)]
    struct OpenFileName {
        struct_size: u32,
        owner: HWND,
        instance: usize,
        filter: *const u16,
        custom_filter: *mut u16,
        max_custom_filter: u32,
        filter_index: u32,
        file: *mut u16,
        max_file: u32,
        file_title: *mut u16,
        max_file_title: u32,
        initial_dir: *const u16,
        title: *const u16,
        flags: u32,
        file_offset: u16,
        file_extension: u16,
        def_ext: *const u16,
        cust_data: usize,
        hook: usize,
        template_name: *const u16,
        reserved: *mut core::ffi::c_void,
        reserved_int: u32,
        flags_ex: u32,
    }
    #[link(name = "comdlg32")]
    extern "system" {
        fn GetOpenFileNameW(ofn: *mut OpenFileName) -> i32;
        fn GetSaveFileNameW(ofn: *mut OpenFileName) -> i32;
    }
    let filter: Vec<u16> = filter_text.encode_utf16().collect();
    let title = wide("صدای مرجع کلون");
    let mut file = vec![0u16; 1024];
    let mut ofn = OpenFileName {
        struct_size: std::mem::size_of::<OpenFileName>() as u32,
        owner: hwnd,
        instance: 0,
        filter: filter.as_ptr(),
        custom_filter: std::ptr::null_mut(),
        max_custom_filter: 0,
        filter_index: 1,
        file: file.as_mut_ptr(),
        max_file: file.len() as u32,
        file_title: std::ptr::null_mut(),
        max_file_title: 0,
        initial_dir: std::ptr::null(),
        title: title.as_ptr(),
        flags: 0x0000_1800, // OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST
        file_offset: 0,
        file_extension: 0,
        def_ext: std::ptr::null(),
        cust_data: 0,
        hook: 0,
        template_name: std::ptr::null(),
        reserved: std::ptr::null_mut(),
        reserved_int: 0,
        flags_ex: 0,
    };
    let ok = if save {
        GetSaveFileNameW(&mut ofn)
    } else {
        GetOpenFileNameW(&mut ofn)
    };
    if ok == 0 {
        return None;
    }
    let len = file.iter().position(|c| *c == 0).unwrap_or(0);
    Some(PathBuf::from(String::from_utf16_lossy(&file[..len])))
}


#[cfg(windows)]
unsafe fn pick_wav_file(hwnd: HWND) -> Option<PathBuf> {
    pick_file(hwnd, "WAV\0*.wav\0All files\0*.*\0\0", false)
}
#[cfg(windows)]
unsafe fn pick_text_file(hwnd: HWND) -> Option<PathBuf> {
    pick_file(hwnd, "Text\0*.txt\0All files\0*.*\0\0", false)
}
#[cfg(windows)]
unsafe fn save_wav_dialog(hwnd: HWND) -> Option<PathBuf> {
    pick_file(hwnd, "Opus\0*.opus\0WAV\0*.wav\0\0", true).map(|mut p| {
        if p.extension().is_none() {
            p.set_extension("opus");
        }
        p
    })
}


fn save_opus(wav: &PathBuf, dest: &PathBuf) -> bool {
    let Ok((samples, rate)) = read_wav(wav) else { return false };
    let Ok(mut encoder) = opus_pure::OpusEncoder::new(rate as i32, 1, opus_pure::Application::Audio) else {
        return false;
    };
    encoder.bitrate_bps = 48_000;
    let Ok(file) = std::fs::File::create(dest) else { return false };
    encoder.encode_ogg(&samples, std::io::BufWriter::new(file)).is_ok()
}

fn read_wav(path: &PathBuf) -> Result<(Vec<f32>, u32), String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" {
        return Err("فایل صدای مدل خوانده نشد".to_string());
    }
    let channels = u16::from_le_bytes([bytes[22], bytes[23]]) as usize;
    let sample_rate = u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]);
    let bits = u16::from_le_bytes([bytes[34], bytes[35]]);
    let mut offset = 12;
    while offset + 8 <= bytes.len() {
        let size = u32::from_le_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]) as usize;
        if &bytes[offset..offset + 4] == b"data" {
            let data = &bytes[offset + 8..(offset + 8 + size).min(bytes.len())];
            let mut samples = Vec::new();
            match bits {
                16 => {
                    for frame in data.chunks_exact(2 * channels.max(1)) {
                        samples.push(
                            i16::from_le_bytes([frame[0], frame[1]]) as f32 / 32768.0,
                        );
                    }
                }
                32 => {
                    for frame in data.chunks_exact(4 * channels.max(1)) {
                        samples.push(f32::from_le_bytes([
                            frame[0], frame[1], frame[2], frame[3],
                        ]));
                    }
                }
                _ => return Err("قالب صدای مدل پشتیبانی نمی‌شود".to_string()),
            }
            return Ok((samples, sample_rate));
        }
        offset += 8 + size + (size % 2);
    }
    Err("فایل صدای مدل خوانده نشد".to_string())
}

fn run_pokka(text: &str, model: usize, voice_idx: usize, clone_path: Option<&std::path::Path>) -> Result<GenResult, String> {
    let pack = if model == 1 { "pokka-q8" } else { "pokka-mini-q8" };
    let bundle = find_bundle(pack)
        .ok_or_else(|| "فایل‌های مدل پیدا نشد؛ اسکریپت قدم دهم را اجرا کن".to_string())?;
    let mut guard = ENGINE.lock().map_err(|_| "موتور قفل شده است".to_string())?;
    let mut load_s = 0.0;
    if guard.as_ref().map(|(m, _)| *m) != Some(model) {
        // pokka-core sizes its pool from RAYON_NUM_THREADS; on a
        // 6-core/12-thread CPU the default 8 workers oversubscribe
        // SMT siblings. Six workers match the physical cores.
        if std::env::var_os("RAYON_NUM_THREADS").is_none() {
            std::env::set_var("RAYON_NUM_THREADS", "6");
        }
        let started = std::time::Instant::now();
        let runtime = pokka_core::Runtime::new(&bundle, true, "cpu")?;
        let frontend = pokka_core::PokkaFrontend::from_bundle_dir(&bundle)?;
        load_s = started.elapsed().as_secs_f64();
        *guard = Some((model, Engine { runtime, frontend }));
    }
    let engine = &guard.as_ref().unwrap().1;
    let (lang, voice_id) = match voice_idx {
        1 => ("en", "en-us-f"),
        2 => ("en", "en-us-f2"),
        3 => ("en", "en-us-m"),
        4 => ("en", "en-us-m2"),
        5 => ("en", "en-gb-f"),
        6 => ("en", "en-gb-m"),
        7 => ("en", "en-gb-m2"),
        8 => ("en", "en-gb-m3"),
        9 => ("en", "en-au-m"),
        10 => ("en", "en-intl-f"),
        11 => ("en", "en-intl-m"),
        _ => ("fa", "fa"),
    };
    let voice: Vec<f32> = match clone_path {
        Some(path) => {
            let (samples, rate) = read_wav(&path.to_path_buf())?;
            let reference = resample(&samples, rate, 24_000);
            // Official path: VAD-pack the reference to 10 s of
            // speech before encoding; raw silence makes the
            // clone jump and swallow the opening.
            let packed = pokka_core::audio::vad_pack_voice(&reference, 10 * 24_000);
            engine.runtime.encode_voice(&packed)?
        }
        None => {
            let (_, voice) = engine.runtime.resolve_voice(voice_id, None)?;
            voice.to_vec()
        }
    };
    // Raw text goes to the model; its own frontend chunks it.
    let chunks = engine.frontend.split_text_for_tts(text, lang, None, 280);
    if chunks.is_empty() {
        return Err("متن خالی است".to_string());
    }
    let started = std::time::Instant::now();
    let mut audio: Vec<f32> = vec![0.0; (0.4 * 24_000.0) as usize];
    let mut pieces: Vec<String> = Vec::new();
    for (i, (chunk, _)) in chunks.iter().enumerate() {
        if i == 0 {
            if let Some((head, rest)) = split_short_head(chunk) {
                pieces.push(head);
                if !rest.is_empty() {
                    pieces.push(rest);
                }
                continue;
            }
        }
        pieces.push(chunk.clone());
    }
    for chunk in &pieces {
        let ids = engine.frontend.encode(lang, chunk, None);
        let mut params = pokka_core::GenParams::default();
        params.max_steps = pokka_core::audio::default_chunk_max_steps(ids.len());
        // Silence-stop only for very short chunks: on a normal
        // sentence a 0.6 s pause mid-reading ended generation
        // and the rest of the sentence was never spoken.
        let short = chunk.split_whitespace().count() <= 3;
        let (samples, _) = engine.runtime.synthesize(
            &ids,
            &voice,
            &params,
            if short {
                Some((0.6 * 24_000.0) as usize)
            } else {
                None
            },
        )?;
        if chunk.split_whitespace().count() <= 3 {
            audio.extend_from_slice(trim_after_first_pause(&samples));
        } else {
            audio.extend_from_slice(&samples);
        }
    }
    let gen_s = started.elapsed().as_secs_f64();
    let audio_s = audio.len() as f64 / 24_000.0;
    // Temp audio lives in the system temp folder, not the model pack.
    let work = std::env::temp_dir().join("persian-tts");
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    // Only the latest generation is kept; earlier temp files go.
    // (Save copies the current one wherever the user chooses.)
    if let Ok(entries) = std::fs::read_dir(&work) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with("last-") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let wav_path = work.join(format!("last-{stamp}.wav"));
    write_wav(&wav_path, &audio)?;
    let peaks = compute_peaks(&audio, 480);
    Ok(GenResult {
        wav: wav_path,
        peaks,
        load_s,
        gen_s,
        audio_s,
        realtime_x: if gen_s > 0.0 { audio_s / gen_s } else { 0.0 },
    })
}