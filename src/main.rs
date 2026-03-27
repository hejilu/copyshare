// 防止在发布模式下出现额外的控制台窗口
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Write as _};
use std::path::PathBuf;
use std::ptr::null;
use std::sync::Mutex;
use std::collections::HashMap;
use std::net::UdpSocket;
use uuid::Uuid;
use rusqlite::{Connection, params};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM, MAX_PATH};
use windows_sys::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData,
    IsClipboardFormatAvailable, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalUnlock, GHND,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, RegisterClassW,
    ShowWindow, MSG, SW_SHOW, WM_CLIPBOARDUPDATE, WM_COMMAND,
    WM_CREATE, WM_DESTROY, WM_SIZE, WNDCLASSW, WS_CHILD, WS_OVERLAPPEDWINDOW,
    WS_VISIBLE, WS_VSCROLL, SendMessageW, MoveWindow, PostQuitMessage,
    LBS_OWNERDRAWFIXED, LBS_NOTIFY, WM_DRAWITEM, GetForegroundWindow, GetWindowThreadProcessId,
    WM_USER, PostMessageW, DestroyIcon, TranslateMessage, SetWindowLongPtrW, CallWindowProcW,
};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ};
use windows_sys::Win32::System::ProcessStatus::GetModuleFileNameExW;
use windows_sys::Win32::UI::Shell::{SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON};
use windows_sys::Win32::Graphics::Gdi::{
    SelectObject, CreateFontW, FW_NORMAL, FW_BOLD,
    SetTextColor, SetBkMode, TRANSPARENT, GetSysColor, COLOR_WINDOW, COLOR_WINDOWTEXT,
    COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, FillRect, HBRUSH, COLOR_GRAYTEXT,
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, SRCCOPY,
    RoundRect, CreatePen, PS_SOLID, CreateSolidBrush,
};

const WM_APP_CLIPBOARD_UPDATE: u32 = WM_USER + 1;
const WM_APP_RELOAD_UI: u32 = WM_USER + 2;
const CF_UNICODETEXT: u32 = 13;
const EM_SETSEL: u32 = 0x00B1;
const GWLP_WNDPROC: i32 = -4;
const ODT_LISTBOX: u32 = 2;
const ODS_SELECTED: u32 = 0x0001;
const DI_NORMAL: u32 = 0x0003;
const LB_SETITEMHEIGHT: u32 = 0x01A1;
const LB_INSERTSTRING: u32 = 0x0181;
const LB_GETCURSEL: u32 = 0x0188;
const LB_GETCOUNT: u32 = 0x018B;
const LB_DELETESTRING: u32 = 0x0182;
const WM_MEASUREITEM: u32 = 0x002C;
const WM_KEYDOWN: u32 = 0x0100;
const VK_CONTROL: u16 = 0x11;
const VK_OEM_PLUS: u16 = 0xBB;
const VK_OEM_MINUS: u16 = 0xBD;
const DT_LEFT: u32 = 0x00000000;
const DT_CENTER: u32 = 0x00000001;
const DT_RIGHT: u32 = 0x00000002;
const DT_VCENTER: u32 = 0x00000004;
const DT_SINGLELINE: u32 = 0x00000020;
const DT_END_ELLIPSIS: u32 = 0x00008000;
const DT_NOPREFIX: u32 = 0x00000800;

#[allow(non_snake_case)]
#[repr(C)]
struct MEASUREITEMSTRUCT { pub CtlType: u32, pub CtlID: u32, pub itemID: u32, pub itemWidth: u32, pub itemHeight: u32, pub itemData: usize }

#[allow(non_snake_case)]
#[repr(C)]
struct DRAWITEMSTRUCT { pub CtlType: u32, pub CtlID: u32, pub itemID: u32, pub itemAction: u32, pub itemState: u32, pub hwndItem: HWND, pub hDC: isize, pub rcItem: windows_sys::Win32::Foundation::RECT, pub itemData: usize }

extern "system" {
    fn DrawIconEx(hdc: isize, x: i32, y: i32, hicon: isize, cx: i32, cy: i32, step: u32, br: isize, flags: u32) -> i32;
    fn SHGetFileInfoW(path: *const u16, attr: u32, psfi: *mut SHFILEINFOW, cb: u32, flags: u32) -> usize;
    fn DrawTextW(hdc: isize, text: *const u16, len: i32, rect: *mut windows_sys::Win32::Foundation::RECT, format: u32) -> i32;
}

#[derive(Serialize, Deserialize, Clone)]
struct ClipboardItem {
    content: String,
    timestamp: String,
    source_app_path: String,
    #[serde(skip)]
    icon_handle: isize,
    #[serde(skip)]
    display_content_u16: Vec<u16>,
    #[serde(skip)]
    display_timestamp_u16: Vec<u16>,
}

#[derive(Serialize, Deserialize, Clone)]
struct SyncMessage {
    source_id: String,
    content: String,
    source_app_path: String,
    timestamp: String,
}

#[derive(Serialize, Deserialize, Clone)]
struct Config { 
    #[serde(default = "def_fs")]
    font_size: i32,
    #[serde(default = "def_limit")]
    history_limit: usize,
    #[serde(default = "def_topmost")]
    is_topmost: bool,
    #[serde(default = "def_x")]
    window_x: i32,
    #[serde(default = "def_y")]
    window_y: i32,
    #[serde(default = "def_w")]
    window_width: i32,
    #[serde(default = "def_h")]
    window_height: i32,
    #[serde(default = "def_sync")]
    is_sync_enabled: bool,
    #[serde(default = "def_instance_id")]
    instance_id: String,
}
fn def_fs() -> i32 { 16 }
fn def_limit() -> usize { 100 }
fn def_topmost() -> bool { false }
fn def_x() -> i32 { windows_sys::Win32::UI::WindowsAndMessaging::CW_USEDEFAULT }
fn def_y() -> i32 { windows_sys::Win32::UI::WindowsAndMessaging::CW_USEDEFAULT }
fn def_w() -> i32 { 400 }
fn def_h() -> i32 { 600 }
fn def_sync() -> bool { true }
fn def_instance_id() -> String { Uuid::new_v4().to_string() }

struct AppState {
    history: Vec<ClipboardItem>,
    config: Config,
    storage_path: PathBuf,
    db_path: PathBuf,
    icon_cache: HashMap<String, isize>,
    search_query: String,
    last_content: String,
    db_total_count: usize,
    sync_socket: Option<UdpSocket>,
}

impl AppState {
    fn new() -> Self {
        // Portable mode: 使用程序所在的目录作为基础路径
        let base_path = std::env::current_exe()
            .map(|p| p.parent().unwrap_or(&PathBuf::from(".")).to_path_buf())
            .unwrap_or_else(|_| PathBuf::from("."));
        
        let mut storage_path = base_path.clone();
        storage_path.push("config.json");
        
        let mut db_path = base_path.clone();
        db_path.push("history.db");
        
        let mut state = AppState { 
            history: Vec::new(), 
            config: Config { 
                font_size: 16, 
                history_limit: 100,
                is_topmost: false,
                window_x: windows_sys::Win32::UI::WindowsAndMessaging::CW_USEDEFAULT,
                window_y: windows_sys::Win32::UI::WindowsAndMessaging::CW_USEDEFAULT,
                window_width: 400,
                window_height: 600,
                is_sync_enabled: true,
                instance_id: Uuid::new_v4().to_string(),
            }, 
            storage_path,
            db_path,
            icon_cache: HashMap::new(),
            search_query: String::new(),
            last_content: String::new(),
            db_total_count: 0,
            sync_socket: None,
        };
        state.init_db();
        state.load_config();
        state.load_history();
        state.init_network();
        state
    }

    fn init_network(&mut self) {
        if !self.config.is_sync_enabled { return; }
        
        // 尝试绑定 UDP 端口用于接收广播 (8888 为约定同步端口)
        let addr = "0.0.0.0:8888";
        if let Ok(socket) = UdpSocket::bind(addr) {
            let _ = socket.set_broadcast(true);
            let _ = socket.set_nonblocking(true);
            self.sync_socket = Some(socket);
        }
    }

    fn init_db(&self) {
        if let Ok(conn) = Connection::open(&self.db_path) {
            let _ = conn.execute(
                "CREATE TABLE IF NOT EXISTS history (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    content TEXT NOT NULL,
                    timestamp TEXT NOT NULL,
                    source_app_path TEXT NOT NULL
                )",
                [],
            );
        }
    }

    fn load_config(&mut self) {
        if let Ok(mut file) = File::open(&self.storage_path) {
            let mut content = String::new();
            if file.read_to_string(&mut content).is_ok() {
                if let Ok(config) = serde_json::from_str::<Config>(&content) {
                    self.config = config;
                } else {
                    // 如果解析失败，可能是旧格式，尝试保存当前默认配置以初始化文件
                    self.save_config();
                }
            }
        } else {
            // 如果文件不存在，保存初始配置
            self.save_config();
        }
    }

    fn save_config(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.config) {
            if let Ok(mut file) = File::create(&self.storage_path) {
                let _ = file.write_all(json.as_bytes());
            }
        }
    }

    fn load_history(&mut self) {
        if let Ok(conn) = Connection::open(&self.db_path) {
            let limit = self.config.history_limit;
            
            // 获取数据库中的总条目数
            if let Ok(total) = conn.query_row("SELECT COUNT(*) FROM history", [], |row| row.get::<usize, usize>(0)) {
                self.db_total_count = total;
            }

            // 无论是否在搜索，都获取数据库中最新的一条内容作为去重依据
            if let Ok(last) = conn.query_row("SELECT content FROM history ORDER BY id DESC LIMIT 1", [], |row| row.get::<usize, String>(0)) {
                self.last_content = last;
            }

            let mut items = Vec::new();
            if self.search_query.is_empty() {
                let mut stmt = conn.prepare("SELECT content, timestamp, source_app_path FROM history ORDER BY id DESC LIMIT ?").unwrap();
                let history_iter = stmt.query_map([limit], |row| self.map_row_to_item(row)).unwrap();
                for item in history_iter { if let Ok(i) = item { items.push(i); } }
            } else {
                let mut stmt = conn.prepare("SELECT content, timestamp, source_app_path FROM history WHERE content LIKE ? ORDER BY id DESC LIMIT ?").unwrap();
                let filter = format!("%{}%", self.search_query);
                let history_iter = stmt.query_map(params![filter, limit], |row| self.map_row_to_item(row)).unwrap();
                for item in history_iter { if let Ok(i) = item { items.push(i); } }
            };

            self.history.clear();
            for mut item in items {
                item.icon_handle = self.get_icon(&item.source_app_path);
                self.history.push(item);
            }
        }
    }

    fn map_row_to_item(&self, row: &rusqlite::Row) -> rusqlite::Result<ClipboardItem> {
        let content: String = row.get(0)?;
        let timestamp: String = row.get(1)?;
        let source_app_path: String = row.get(2)?;
        let display_content_u16 = content.replace("\r\n", " ").replace("\n", " ").encode_utf16().collect();
        let display_timestamp_u16 = timestamp.encode_utf16().collect();
        Ok(ClipboardItem {
            content,
            timestamp,
            source_app_path,
            icon_handle: 0,
            display_content_u16,
            display_timestamp_u16,
        })
    }

    fn add_item(&mut self, content: String, source_app: String, is_remote: bool) -> bool {
        let trimmed_content = content.trim();
        if trimmed_content.is_empty() || trimmed_content == self.last_content.trim() { 
            return false; 
        }
        
        let timestamp = chrono::Local::now().format("%H:%M:%S").to_string();
        
        if let Ok(conn) = Connection::open(&self.db_path) {
            if let Ok(_) = conn.execute(
                "INSERT INTO history (content, timestamp, source_app_path) VALUES (?, ?, ?)",
                params![content, timestamp, source_app],
            ) {
                // 如果是本地添加且开启了同步，则广播
                if !is_remote && self.config.is_sync_enabled {
                    self.broadcast_item(&content, &source_app, &timestamp);
                }
                self.load_history();
                return true;
            }
        }
        false
    }

    fn broadcast_item(&self, content: &str, source_app: &str, timestamp: &str) {
        if let Some(socket) = &self.sync_socket {
            let msg = SyncMessage {
                source_id: self.config.instance_id.clone(),
                content: content.to_string(),
                source_app_path: source_app.to_string(),
                timestamp: timestamp.to_string(),
            };
            if let Ok(json) = serde_json::to_string(&msg) {
                let _ = socket.send_to(json.as_bytes(), "255.255.255.255:8888");
            }
        }
    }

    fn clear_history(&mut self) {
        if let Ok(conn) = Connection::open(&self.db_path) {
            let _ = conn.execute("DELETE FROM history", []);
        }
        self.history.clear();
        self.last_content.clear();
        self.db_total_count = 0;
    }

    fn get_icon(&mut self, path: &str) -> isize {
        if path.is_empty() { return 0; }
        if let Some(&h) = self.icon_cache.get(path) { return h; }
        unsafe {
            let mut shfi: SHFILEINFOW = std::mem::zeroed();
            let path_u16: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
            SHGetFileInfoW(path_u16.as_ptr(), 0, &mut shfi, std::mem::size_of::<SHFILEINFOW>() as u32, SHGFI_ICON | SHGFI_SMALLICON);
            if shfi.hIcon != 0 {
                self.icon_cache.insert(path.to_string(), shfi.hIcon);
                shfi.hIcon
            } else { 0 }
        }
    }
}

// 清理图标缓存的全局函数
unsafe fn cleanup_icons() {
    let mut state = STATE.lock().unwrap();
    for (_, handle) in state.icon_cache.drain() {
        if handle != 0 { DestroyIcon(handle); }
    }
}

lazy_static::lazy_static! { static ref STATE: Mutex<AppState> = Mutex::new(AppState::new()); }

static mut H_LISTBOX: HWND = 0;
static mut H_BTN_TOPMOST: HWND = 0;
static mut H_BTN_CLEAR: HWND = 0;
static mut H_EDIT_LIMIT: HWND = 0;
static mut H_EDIT_SEARCH: HWND = 0;
static mut H_STATIC_SEARCH: HWND = 0;
static mut H_STATIC_LIMIT: HWND = 0;
static mut H_STATIC_STATUS: HWND = 0;
static mut H_FONT_NORMAL: isize = 0;
static mut H_FONT_BOLD: isize = 0;
static mut CACHED_FONT_SIZE: i32 = 16;

unsafe fn update_fonts(hwnd: HWND) {
    let (font_size, is_topmost, limit, total_count, current_count) = { 
        let state = STATE.lock().unwrap(); 
        CACHED_FONT_SIZE = state.config.font_size;
        (state.config.font_size, state.config.is_topmost, state.config.history_limit, state.db_total_count, state.history.len())
    };
    
    if H_FONT_NORMAL != 0 { DeleteObject(H_FONT_NORMAL); }
    if H_FONT_BOLD != 0 { DeleteObject(H_FONT_BOLD); }
    
    let font_name: Vec<u16> = "Microsoft YaHei\0".encode_utf16().collect();
    H_FONT_NORMAL = CreateFontW(font_size, 0, 0, 0, FW_NORMAL as i32, 0, 0, 0, 0, 0, 0, 0, 0, font_name.as_ptr());
    H_FONT_BOLD = CreateFontW((font_size as f32 * 0.85) as i32, 0, 0, 0, FW_BOLD as i32, 0, 0, 0, 0, 0, 0, 0, 0, font_name.as_ptr());
    
    // 设置子控件字体
    if H_BTN_TOPMOST != 0 { SendMessageW(H_BTN_TOPMOST, windows_sys::Win32::UI::WindowsAndMessaging::WM_SETFONT, H_FONT_NORMAL as usize, 0); }
    if H_STATIC_SEARCH != 0 { SendMessageW(H_STATIC_SEARCH, windows_sys::Win32::UI::WindowsAndMessaging::WM_SETFONT, H_FONT_NORMAL as usize, 0); }
    if H_EDIT_SEARCH != 0 { SendMessageW(H_EDIT_SEARCH, windows_sys::Win32::UI::WindowsAndMessaging::WM_SETFONT, H_FONT_NORMAL as usize, 0); }
    if H_STATIC_LIMIT != 0 { SendMessageW(H_STATIC_LIMIT, windows_sys::Win32::UI::WindowsAndMessaging::WM_SETFONT, H_FONT_NORMAL as usize, 0); }
    if H_EDIT_LIMIT != 0 { SendMessageW(H_EDIT_LIMIT, windows_sys::Win32::UI::WindowsAndMessaging::WM_SETFONT, H_FONT_NORMAL as usize, 0); }
    if H_BTN_CLEAR != 0 { SendMessageW(H_BTN_CLEAR, windows_sys::Win32::UI::WindowsAndMessaging::WM_SETFONT, H_FONT_NORMAL as usize, 0); }
    if H_STATIC_STATUS != 0 { SendMessageW(H_STATIC_STATUS, windows_sys::Win32::UI::WindowsAndMessaging::WM_SETFONT, H_FONT_NORMAL as usize, 0); }
    if H_LISTBOX != 0 { SendMessageW(H_LISTBOX, LB_SETITEMHEIGHT, 0, (font_size as f32 * 5.0) as isize); }

    update_layout(hwnd, is_topmost, limit, total_count, current_count);
}

unsafe fn update_layout(hwnd: HWND, is_topmost: bool, limit: usize, total_count: usize, current_count: usize) {
    let s = CACHED_FONT_SIZE as f32 / 16.0;
    let pad = (5.0 * s) as i32;
    let ctrl_h = (26.0 * s) as i32;
    let static_y = (8.0 * s) as i32;
    let tb_h = (36.0 * s) as i32;
    let status_h = (24.0 * s) as i32;

    let mut x = pad;
    let w_topmost = (75.0 * s) as i32;
    if H_BTN_TOPMOST != 0 {
        MoveWindow(H_BTN_TOPMOST, x, pad, w_topmost, ctrl_h, 1);
        let text: Vec<u16> = (if is_topmost { "已置顶\0" } else { "未置顶\0" }).encode_utf16().collect();
        windows_sys::Win32::UI::WindowsAndMessaging::SetWindowTextW(H_BTN_TOPMOST, text.as_ptr());
    }
    x += w_topmost + pad;

    let w_static_search = (40.0 * s) as i32;
    if H_STATIC_SEARCH != 0 { MoveWindow(H_STATIC_SEARCH, x, static_y, w_static_search, ctrl_h, 1); }
    x += w_static_search;

    let w_search = (110.0 * s) as i32;
    if H_EDIT_SEARCH != 0 { MoveWindow(H_EDIT_SEARCH, x, pad, w_search, ctrl_h, 1); }
    x += w_search + pad;

    let w_static_limit = (40.0 * s) as i32;
    if H_STATIC_LIMIT != 0 { MoveWindow(H_STATIC_LIMIT, x, static_y, w_static_limit, ctrl_h, 1); }
    x += w_static_limit;

    let w_limit = (50.0 * s) as i32;
    if H_EDIT_LIMIT != 0 {
        MoveWindow(H_EDIT_LIMIT, x, pad, w_limit, ctrl_h, 1);
        let text: Vec<u16> = format!("{}\0", limit).encode_utf16().collect();
        // 只有在内容不一致时才设置，避免输入时光标跳动
        let mut buffer = [0u16; 16];
        let len = windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW(H_EDIT_LIMIT, buffer.as_mut_ptr(), 16);
        let current_text = String::from_utf16_lossy(&buffer[..len as usize]);
        if current_text != format!("{}", limit) {
            windows_sys::Win32::UI::WindowsAndMessaging::SetWindowTextW(H_EDIT_LIMIT, text.as_ptr());
        }
    }
    x += w_limit + pad;

    let w_clear = (80.0 * s) as i32;
    if H_BTN_CLEAR != 0 { MoveWindow(H_BTN_CLEAR, x, pad, w_clear, ctrl_h, 1); }

    let mut r = std::mem::zeroed();
    windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut r);

    if H_STATIC_STATUS != 0 {
        MoveWindow(H_STATIC_STATUS, pad, r.bottom - status_h, r.right - pad * 2, status_h, 1);
        let status_text = format!("当前显示: {} | 总存储: {}\0", current_count, total_count);
        let text_u16: Vec<u16> = status_text.encode_utf16().collect();
        windows_sys::Win32::UI::WindowsAndMessaging::SetWindowTextW(H_STATIC_STATUS, text_u16.as_ptr());
    }

    if H_LISTBOX != 0 {
        MoveWindow(H_LISTBOX, 0, tb_h, r.right, r.bottom - tb_h - status_h, 1);
        windows_sys::Win32::Graphics::Gdi::InvalidateRect(H_LISTBOX, null(), 0);
    }
}

unsafe fn get_active_app_path() -> String {
    let hwnd = GetForegroundWindow();
    if hwnd == 0 { return String::new(); }
    let mut pid = 0; GetWindowThreadProcessId(hwnd, &mut pid);
    let handle = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid);
    if handle == 0 { return String::new(); }
    let mut buffer = [0u16; MAX_PATH as usize];
    let len = GetModuleFileNameExW(handle, 0, buffer.as_mut_ptr(), MAX_PATH);
    windows_sys::Win32::Foundation::CloseHandle(handle);
    if len > 0 { String::from_utf16_lossy(&buffer[..len as usize]) } else { String::new() }
}

const WS_TABSTOP: u32 = 0x00010000;
const ES_AUTOHSCROLL: u32 = 0x0080;
const ES_NUMBER: u32 = 0x2000;

static mut ORIGINAL_EDIT_PROC: isize = 0;

unsafe extern "system" fn edit_subclass_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_KEYDOWN {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        if wparam == 'A' as usize && (GetAsyncKeyState(VK_CONTROL as i32) as u16 & 0x8000 != 0) {
            SendMessageW(hwnd, EM_SETSEL, 0, -1);
            return 0;
        }
    }
    CallWindowProcW(std::mem::transmute(ORIGINAL_EDIT_PROC), hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MEASUREITEM => { let mi = &mut *(lparam as *mut MEASUREITEMSTRUCT); mi.itemHeight = (CACHED_FONT_SIZE as f32 * 5.0) as u32; 1 }
        WM_CREATE => {
            let inst = GetModuleHandleW(null());
            let cls_lb: Vec<u16> = "LISTBOX\0".encode_utf16().collect();
            let cls_btn: Vec<u16> = "BUTTON\0".encode_utf16().collect();
            let cls_edit: Vec<u16> = "EDIT\0".encode_utf16().collect();
            let cls_static: Vec<u16> = "STATIC\0".encode_utf16().collect();
            
            // 创建工具栏控件
            H_BTN_TOPMOST = CreateWindowExW(0, cls_btn.as_ptr(), null(), WS_CHILD | WS_VISIBLE | WS_TABSTOP, 0, 0, 0, 0, hwnd, 101, inst, null());
            
            let t_search: Vec<u16> = "搜索:\0".encode_utf16().collect();
            H_STATIC_SEARCH = CreateWindowExW(0, cls_static.as_ptr(), t_search.as_ptr(), WS_CHILD | WS_VISIBLE, 0, 0, 0, 0, hwnd, 0, inst, null());
            
            H_EDIT_SEARCH = CreateWindowExW(0x00000200, cls_edit.as_ptr(), null(), WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL | WS_TABSTOP, 0, 0, 0, 0, hwnd, 105, inst, null());
            
            let t_limit: Vec<u16> = "上限:\0".encode_utf16().collect();
            H_STATIC_LIMIT = CreateWindowExW(0, cls_static.as_ptr(), t_limit.as_ptr(), WS_CHILD | WS_VISIBLE, 0, 0, 0, 0, hwnd, 0, inst, null());
            
            H_EDIT_LIMIT = CreateWindowExW(0x00000200, cls_edit.as_ptr(), null(), WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL | ES_NUMBER | WS_TABSTOP, 0, 0, 0, 0, hwnd, 103, inst, null());
            
            // 子类化 Edit 控件以支持 Ctrl+A
            ORIGINAL_EDIT_PROC = SetWindowLongPtrW(H_EDIT_SEARCH, GWLP_WNDPROC, edit_subclass_proc as *const () as isize);
            SetWindowLongPtrW(H_EDIT_LIMIT, GWLP_WNDPROC, edit_subclass_proc as *const () as isize);
            
            let t_clear: Vec<u16> = "清空\0".encode_utf16().collect();
            H_BTN_CLEAR = CreateWindowExW(0, cls_btn.as_ptr(), t_clear.as_ptr(), WS_CHILD | WS_VISIBLE | WS_TABSTOP, 0, 0, 0, 0, hwnd, 104, inst, null());
            
            H_STATIC_STATUS = CreateWindowExW(0, cls_static.as_ptr(), null(), WS_CHILD | WS_VISIBLE, 0, 0, 0, 0, hwnd, 0, inst, null());
            
            H_LISTBOX = CreateWindowExW(0, cls_lb.as_ptr(), null(), WS_CHILD | WS_VISIBLE | WS_VSCROLL | LBS_OWNERDRAWFIXED as u32 | LBS_NOTIFY as u32, 0, 0, 0, 0, hwnd, 1, inst, null());
            
            update_fonts(hwnd);
            
            // 初始化置顶状态
            let is_topmost = { STATE.lock().unwrap().config.is_topmost };
            windows_sys::Win32::UI::WindowsAndMessaging::SetWindowPos(hwnd, if is_topmost { -1 } else { -2 }, 0, 0, 0, 0, 0x0002 | 0x0001);

            let count = { STATE.lock().unwrap().history.len() };
            for _ in 0..count { SendMessageW(H_LISTBOX, windows_sys::Win32::UI::WindowsAndMessaging::LB_ADDSTRING, 0, 0); }
            start_monitor_thread(hwnd);
            start_network_thread(hwnd);
            0
        }
        WM_APP_RELOAD_UI => {
            SendMessageW(H_LISTBOX, windows_sys::Win32::UI::WindowsAndMessaging::LB_RESETCONTENT, 0, 0);
            let count = { STATE.lock().unwrap().history.len() };
            for _ in 0..count { SendMessageW(H_LISTBOX, windows_sys::Win32::UI::WindowsAndMessaging::LB_ADDSTRING, 0, 0); }
            windows_sys::Win32::Graphics::Gdi::InvalidateRect(H_LISTBOX, null(), 0);
            let (is_topmost, limit, total, current) = {
                let state = STATE.lock().unwrap();
                (state.config.is_topmost, state.config.history_limit, state.db_total_count, state.history.len())
            };
            update_layout(hwnd, is_topmost, limit, total, current);
            0
        }
        WM_APP_CLIPBOARD_UPDATE => {
            // 确保 ListBox 的条目数量与 history 一致
            let history_count = { STATE.lock().unwrap().history.len() };
            let lb_count = SendMessageW(H_LISTBOX, LB_GETCOUNT, 0, 0) as usize;
            
            if history_count > lb_count {
                // 通常是新增了一个条目
                for _ in 0..(history_count - lb_count) {
                    SendMessageW(H_LISTBOX, LB_INSERTSTRING, 0, 0);
                }
            } else if history_count < lb_count {
                // 异常情况，同步一下
                for _ in 0..(lb_count - history_count) {
                    SendMessageW(H_LISTBOX, LB_DELETESTRING, (lb_count - 1) as usize, 0);
                }
            }
            
            // 限制条目数量
            let limit = { STATE.lock().unwrap().config.history_limit };
            let current_count = SendMessageW(H_LISTBOX, LB_GETCOUNT, 0, 0) as usize;
            if current_count > limit {
                for i in (limit..current_count).rev() {
                    SendMessageW(H_LISTBOX, LB_DELETESTRING, i, 0);
                }
            }
            
            windows_sys::Win32::Graphics::Gdi::InvalidateRect(H_LISTBOX, null(), 0);
            let (is_topmost, limit, total, current) = {
                let state = STATE.lock().unwrap();
                (state.config.is_topmost, state.config.history_limit, state.db_total_count, state.history.len())
            };
            update_layout(hwnd, is_topmost, limit, total, current);
            0
        }
        WM_KEYDOWN => {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
            if GetAsyncKeyState(VK_CONTROL as i32) as u16 & 0x8000 != 0 {
                let mut changed = false;
                {
                    let mut state = STATE.lock().unwrap();
                    if wparam as u16 == VK_OEM_PLUS { state.config.font_size = (state.config.font_size + 2).min(72); changed = true; }
                    else if wparam as u16 == VK_OEM_MINUS { state.config.font_size = (state.config.font_size - 2).max(8); changed = true; }
                    if changed { state.save_config(); }
                }
                if changed {
                    update_fonts(hwnd);
                    let mut r = std::mem::zeroed(); windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut r);
                    let nw = (400.0 * (CACHED_FONT_SIZE as f32 / 16.0)).max(300.0) as i32;
                    windows_sys::Win32::UI::WindowsAndMessaging::SetWindowPos(hwnd, 0, 0, 0, nw, r.bottom - r.top, 0x0002 | 0x0004);
                    return 0; // 只有处理了 Ctrl+ 快捷键才返回 0
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DRAWITEM => {
            let di = &*(lparam as *const DRAWITEMSTRUCT);
            if di.CtlType == ODT_LISTBOX && di.itemID != 0xFFFFFFFF {
                let state = STATE.lock().unwrap();
                if (di.itemID as usize) < state.history.len() {
                    let item = state.history[di.itemID as usize].clone();
                    drop(state);

                    let width = di.rcItem.right - di.rcItem.left;
                    let height = di.rcItem.bottom - di.rcItem.top;
                    if width <= 0 || height <= 0 { return 0; }

                    let hdc = di.hDC;
                    let mem_dc = CreateCompatibleDC(hdc);
                    let mem_bmp = CreateCompatibleBitmap(hdc, width, height);
                    let _old_bmp = SelectObject(mem_dc, mem_bmp);
                    
                    let is_sel = (di.itemState & ODS_SELECTED) != 0;
                    let s = CACHED_FONT_SIZE as f32 / 16.0;
                    
                    // 1. 绘制窗口背景 (Listbox 背景色)
                    let bg_brush = CreateSolidBrush(GetSysColor(COLOR_WINDOW));
                    let full_rect = windows_sys::Win32::Foundation::RECT { left: 0, top: 0, right: width, bottom: height };
                    FillRect(mem_dc, &full_rect, bg_brush);
                    DeleteObject(bg_brush);

                    // 2. 计算卡片区域 (四周留出边距)
                    let card_margin_v = (6.0 * s) as i32;
                    let card_margin_h = (8.0 * s) as i32;
                    let card_rect = windows_sys::Win32::Foundation::RECT { 
                        left: card_margin_h, 
                        top: card_margin_v, 
                        right: width - card_margin_h, 
                        bottom: height - card_margin_v 
                    };

                    // 3. 绘制圆角卡片背景
                    let card_bg_color = if is_sel { GetSysColor(COLOR_HIGHLIGHT) } else { GetSysColor(COLOR_WINDOW) };
                    let card_brush = CreateSolidBrush(card_bg_color);
                    let card_pen = CreatePen(PS_SOLID as i32, 1, if is_sel { GetSysColor(COLOR_HIGHLIGHT) } else { 0x00D0D0D0 }); 
                    
                    let old_pen = SelectObject(mem_dc, card_pen);
                    let old_brush_obj = SelectObject(mem_dc, card_brush);
                    
                    let corner_size = (12.0 * s) as i32;
                    RoundRect(mem_dc, card_rect.left, card_rect.top, card_rect.right, card_rect.bottom, corner_size, corner_size);
                    
                    SelectObject(mem_dc, old_brush_obj);
                    SelectObject(mem_dc, old_pen);
                    DeleteObject(card_brush);
                    DeleteObject(card_pen);

                    // 4. 计算内部垂直与水平居中坐标
                    let time_font = if H_FONT_BOLD != 0 { H_FONT_BOLD } else { H_FONT_NORMAL };
                    let content_font = if H_FONT_NORMAL != 0 { H_FONT_NORMAL } else { time_font };

                    let inner_margin_h = (12.0 * s) as i32;
                    let icon_size = (24.0 * s) as i32;
                    let card_height = card_rect.bottom - card_rect.top;
                    
                    // 文字边距：左侧扣除图标宽度，右侧相应留白以保证视觉中心对称
                    let text_margin = inner_margin_h + icon_size + (10.0 * s) as i32;
                    
                    // 5. 绘制图标 (图标垂直居中)
                    if item.icon_handle != 0 {
                        let icon_y = card_rect.top + (card_height - icon_size) / 2;
                        DrawIconEx(mem_dc, card_rect.left + inner_margin_h, icon_y, item.icon_handle, icon_size, icon_size, 0, 0, DI_NORMAL);
                    }

                    // 6. 绘制文本
                    SetBkMode(mem_dc, TRANSPARENT as i32);
                    
                    // 绘制时间 (依旧在右上角)
                    let old_font = SelectObject(mem_dc, time_font);
                    SetTextColor(mem_dc, GetSysColor(if is_sel { COLOR_HIGHLIGHTTEXT } else { COLOR_GRAYTEXT }));
                    let mut t_r = card_rect; 
                    t_r.top += (4.0 * s) as i32; 
                    t_r.right -= inner_margin_h; 
                    DrawTextW(mem_dc, item.display_timestamp_u16.as_ptr(), item.display_timestamp_u16.len() as i32, &mut t_r, DT_RIGHT | DT_SINGLELINE | DT_NOPREFIX);

                    // 绘制内容 (垂直方向高度居中，水平方向左对齐)
                    SelectObject(mem_dc, content_font);
                    SetTextColor(mem_dc, GetSysColor(if is_sel { COLOR_HIGHLIGHTTEXT } else { COLOR_WINDOWTEXT }));
                    let mut c_r = card_rect; 
                    c_r.left += text_margin; 
                    c_r.right -= inner_margin_h; 
                    // 使用 DT_VCENTER 让 Windows 自动在 card_rect 高度内垂直居中
                    DrawTextW(mem_dc, item.display_content_u16.as_ptr(), item.display_content_u16.len() as i32, &mut c_r, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);

                    // 7. 贴图到目标 DC
                    BitBlt(hdc, di.rcItem.left, di.rcItem.top, width, height, mem_dc, 0, 0, SRCCOPY);

                    // 8. 资源清理
                    SelectObject(mem_dc, old_font);
                    let _old_bmp = SelectObject(mem_dc, mem_bmp);
                    DeleteObject(mem_bmp);
                    DeleteDC(mem_dc);
                }
            }
            0
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as u16;
            let code = (wparam >> 16) as u16;
            
            if id == 101 && code == 0 { // 置顶按钮点击
                let is_topmost = {
                    let mut state = STATE.lock().unwrap();
                    state.config.is_topmost = !state.config.is_topmost;
                    state.save_config();
                    state.config.is_topmost
                };
                windows_sys::Win32::UI::WindowsAndMessaging::SetWindowPos(hwnd, if is_topmost { -1 } else { -2 }, 0, 0, 0, 0, 0x0002 | 0x0001);
                update_fonts(hwnd);
            } else if id == 105 && code == 0x0300 { // EN_CHANGE (搜索框内容改变)
                let mut buffer = [0u16; 256];
                let len = windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW(H_EDIT_SEARCH, buffer.as_mut_ptr(), 256);
                let query = if len > 0 { String::from_utf16_lossy(&buffer[..len as usize]) } else { String::new() };
                {
                    let mut state = STATE.lock().unwrap();
                    state.search_query = query;
                    state.load_history();
                }
                PostMessageW(hwnd, WM_APP_RELOAD_UI, 0, 0);
            } else if id == 103 && code == 0x0300 { // EN_CHANGE (编辑框内容改变)
                let mut buffer = [0u16; 16];
                let len = windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW(H_EDIT_LIMIT, buffer.as_mut_ptr(), 16);
                if len > 0 {
                    let text = String::from_utf16_lossy(&buffer[..len as usize]);
                    if let Ok(limit) = text.parse::<usize>() {
                        {
                            let mut state = STATE.lock().unwrap();
                            state.config.history_limit = limit;
                            state.save_config();
                            state.load_history();
                        }
                        PostMessageW(hwnd, WM_APP_RELOAD_UI, 0, 0);
                    }
                }
            } else if id == 104 && code == 0 { // 清空按钮点击
                {
                    let mut state = STATE.lock().unwrap();
                    state.clear_history();
                }
                PostMessageW(hwnd, WM_APP_RELOAD_UI, 0, 0);
            } else if id == 1 && code == 2 { // LBN_DBLCLK
                let idx = SendMessageW(H_LISTBOX, LB_GETCURSEL, 0, 0) as usize;
                let c = { 
                    let state = STATE.lock().unwrap();
                    state.history.get(idx).map(|i| i.content.clone()) 
                };
                if let Some(txt) = c {
                    // 暂时禁用 ListBox 自动重绘，防止双击触发的后续操作导致 UI 状态异常
                    SendMessageW(H_LISTBOX, windows_sys::Win32::UI::WindowsAndMessaging::WM_SETREDRAW, 0, 0);
                    
                    if OpenClipboard(hwnd) != 0 { 
                        EmptyClipboard(); 
                        let u16s: Vec<u16> = txt.encode_utf16().chain(std::iter::once(0)).collect(); 
                        let h = GlobalAlloc(GHND, u16s.len() * 2); 
                        if !h.is_null() {
                            let p = GlobalLock(h); 
                            std::ptr::copy_nonoverlapping(u16s.as_ptr(), p as *mut u16, u16s.len()); 
                            GlobalUnlock(h); 
                            SetClipboardData(CF_UNICODETEXT, h as isize); 
                        }
                        CloseClipboard(); 
                    }
                    
                    // 恢复重绘并重新强制同步
                    SendMessageW(H_LISTBOX, windows_sys::Win32::UI::WindowsAndMessaging::WM_SETREDRAW, 1, 0);
                    PostMessageW(hwnd, WM_APP_RELOAD_UI, 0, 0);
                }
            }
            0
        }
        WM_SIZE => { 
            let width = (lparam & 0xFFFF) as i32;
            let height = ((lparam >> 16) & 0xFFFF) as i32;
            let s = CACHED_FONT_SIZE as f32 / 16.0;
            let tb_h = (36.0 * s) as i32;
            let status_h = (24.0 * s) as i32;
            let pad = (5.0 * s) as i32;
            
            MoveWindow(H_LISTBOX, 0, tb_h, width, height - tb_h - status_h, 1); 
            if H_STATIC_STATUS != 0 {
                MoveWindow(H_STATIC_STATUS, pad, height - status_h, width - pad * 2, status_h, 1);
            }
            0 
        }
        WM_DESTROY => { 
            let mut r = std::mem::zeroed();
            windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut r);
            {
                let mut state = STATE.lock().unwrap();
                state.config.window_x = r.left;
                state.config.window_y = r.top;
                state.config.window_width = r.right - r.left;
                state.config.window_height = r.bottom - r.top;
                state.save_config();
            }
            cleanup_icons(); 
            PostQuitMessage(0); 
            0 
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn start_monitor_thread(main_hwnd: HWND) {
    std::thread::spawn(move || unsafe {
        let inst = GetModuleHandleW(null());
        let cls: Vec<u16> = "MonitorCls\0".encode_utf16().collect();
        let wc = WNDCLASSW { style: 0, lpfnWndProc: Some(monitor_proc), cbClsExtra: 0, cbWndExtra: 0, hInstance: inst, hIcon: 0, hCursor: 0, hbrBackground: 0, lpszMenuName: null(), lpszClassName: cls.as_ptr() };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(0, cls.as_ptr(), null(), 0, 0, 0, 0, 0, 0, 0, inst, null());
        AddClipboardFormatListener(hwnd);
        windows_sys::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(hwnd, windows_sys::Win32::UI::WindowsAndMessaging::GWLP_USERDATA, main_hwnd as isize);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
}

unsafe extern "system" fn monitor_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_CLIPBOARDUPDATE {
        let main_hwnd = windows_sys::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(hwnd, windows_sys::Win32::UI::WindowsAndMessaging::GWLP_USERDATA) as HWND;
        
        // 尝试打开剪贴板，带重试机制以避开 UI 线程锁定
        let mut opened = false;
        for _ in 0..5 {
            if OpenClipboard(hwnd) != 0 { opened = true; break; }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        if opened {
            if IsClipboardFormatAvailable(CF_UNICODETEXT) != 0 {
                let h = GetClipboardData(CF_UNICODETEXT);
                if h != 0 {
                    let p = GlobalLock(h as *mut _);
                    if !p.is_null() {
                        let mut len = 0; 
                        while *(p as *const u16).offset(len) != 0 { len += 1; }
                        let txt = String::from_utf16_lossy(std::slice::from_raw_parts(p as *const u16, len as usize));
                        GlobalUnlock(h as *mut _);
                        
                        if !txt.trim().is_empty() {
                            let app = get_active_app_path();
                            let added = { 
                                let mut state = STATE.lock().unwrap();
                                state.add_item(txt, app, false)
                            };
                            // 只有真正添加了新内容才发送消息通知 UI 更新
                            if added {
                                PostMessageW(main_hwnd, WM_APP_CLIPBOARD_UPDATE, 0, 0);
                            }
                        }
                    }
                }
            }
            CloseClipboard();
        }
        return 0;
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn start_network_thread(main_hwnd: HWND) {
    std::thread::spawn(move || {
        let mut buffer = [0u8; 65535];
        loop {
            let result = {
                let state = STATE.lock().unwrap();
                state.sync_socket.as_ref().map(|s| s.try_clone())
            };

            if let Some(Ok(socket)) = result {
                // 将 socket 设置为阻塞模式以在线程中高效等待
                let _ = socket.set_nonblocking(false);
                if let Ok((len, _addr)) = socket.recv_from(&mut buffer) {
                    if let Ok(msg) = serde_json::from_slice::<SyncMessage>(&buffer[..len]) {
                        let my_id = { STATE.lock().unwrap().config.instance_id.clone() };
                        // 只处理来自其他实例的消息
                        if msg.source_id != my_id {
                            let added = {
                                let mut state = STATE.lock().unwrap();
                                state.add_item(msg.content, msg.source_app_path, true)
                            };
                            if added {
                                unsafe { PostMessageW(main_hwnd, WM_APP_CLIPBOARD_UPDATE, 0, 0); }
                            }
                        }
                    }
                }
            } else {
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        }
    });
}

fn main() {
    drop(STATE.lock().unwrap());
    unsafe {
        let inst = GetModuleHandleW(null());
        let cls: Vec<u16> = "NativeClipHistoryCardClass\0".encode_utf16().collect();
        let wc = WNDCLASSW { style: 0, lpfnWndProc: Some(window_proc), cbClsExtra: 0, cbWndExtra: 0, hInstance: inst, hIcon: 0, hCursor: 0, hbrBackground: (COLOR_WINDOW + 1) as HBRUSH, lpszMenuName: null(), lpszClassName: cls.as_ptr() };
        RegisterClassW(&wc);
        
        let config = { STATE.lock().unwrap().config.clone() };
        let title: Vec<u16> = "copyshare (双击复制)\0".encode_utf16().collect();
        let hwnd = CreateWindowExW(0, cls.as_ptr(), title.as_ptr(), WS_OVERLAPPEDWINDOW, config.window_x, config.window_y, config.window_width, config.window_height, 0, 0, inst, null());
        
        ShowWindow(hwnd, SW_SHOW);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
