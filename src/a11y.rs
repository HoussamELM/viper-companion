//! Screen-reader support (Narrator, NVDA, JAWS) for the custom-drawn flyout.
//!
//! The panel is painted by hand, so Windows can't see its controls. We answer
//! WM_GETOBJECT with a small IAccessible object that lists every focusable
//! control (the same list the Tab key walks) as a simple child element.
//! Nothing here is created unless an accessibility client asks for it.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};

use windows_sys::core::{BSTR, GUID, HRESULT};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::System::Com::CoInitializeEx;
use windows_sys::Win32::System::Variant::{VARIANT, VT_DISPATCH, VT_EMPTY, VT_I4};
use windows_sys::Win32::UI::Accessibility::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// What a control is, for the screen reader.
pub struct Item {
    pub name: String,
    pub role: u32,
    pub checked: Option<bool>,
    pub value: Option<String>,
    /// Client coordinates.
    pub rect: (f32, f32, f32, f32),
}

/// Implemented by the app (main.rs).
pub trait Provider {
    fn items(&self) -> Vec<Item>;
    fn focused(&self) -> Option<usize>;
    fn activate(&mut self, i: usize);
    fn focus(&mut self, i: usize);
}

pub const ROLE_BUTTON: u32 = ROLE_SYSTEM_PUSHBUTTON;
pub const ROLE_SWITCH: u32 = 44; // ROLE_SYSTEM_CHECKBUTTON
pub const ROLE_SLIDER: u32 = 51; // ROLE_SYSTEM_SLIDER
pub const ROLE_CHOICE: u32 = 46; // ROLE_SYSTEM_COMBOBOX: arrows change it

const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
const IID_IDISPATCH: GUID = GUID::from_u128(0x00020400_0000_0000_c000_000000000046);
const IID_IACCESSIBLE: GUID = GUID::from_u128(0x618736e0_3c3d_11cf_810c_00aa00389b71);

const S_FALSE: HRESULT = 1;
const STATE_SYSTEM_FOCUSABLE: u32 = 0x0010_0000;
const E_NOTIMPL: HRESULT = 0x80004001u32 as i32;
const E_NOINTERFACE: HRESULT = 0x80004002u32 as i32;
const E_INVALIDARG: HRESULT = 0x80070057u32 as i32;

static mut PROVIDER: Option<*mut dyn Provider> = None;

/// Register the app as the source of accessible items (once, at startup).
pub fn set_provider(p: *mut dyn Provider) {
    unsafe { PROVIDER = Some(p) };
}

fn provider() -> Option<&'static mut dyn Provider> {
    unsafe { PROVIDER.map(|p| &mut *p) }
}

/// Tell screen readers which control has keyboard focus.
pub fn notify_focus(hwnd: HWND, i: usize) {
    unsafe { NotifyWinEvent(EVENT_OBJECT_FOCUS, hwnd, OBJID_CLIENT, i as i32 + 1) };
}

/// Tell screen readers the value or on/off state of a control changed.
pub fn notify_value(hwnd: HWND, i: usize) {
    unsafe {
        NotifyWinEvent(EVENT_OBJECT_VALUECHANGE, hwnd, OBJID_CLIENT, i as i32 + 1);
        NotifyWinEvent(EVENT_OBJECT_STATECHANGE, hwnd, OBJID_CLIENT, i as i32 + 1);
    }
}

/// WM_GETOBJECT handler.
pub fn get_object(hwnd: HWND, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if lp as u32 as i32 != OBJID_CLIENT || provider().is_none() {
        return None;
    }
    unsafe {
        static INIT: std::sync::Once = std::sync::Once::new();
        INIT.call_once(|| {
            CoInitializeEx(std::ptr::null(), 2 /* COINIT_APARTMENTTHREADED */);
        });
        let obj = Box::into_raw(Box::new(Acc { vtbl: &VTBL, refs: AtomicU32::new(1), hwnd }));
        let r = LresultFromObject(&IID_IACCESSIBLE, wp, obj as *mut c_void);
        release(obj as *mut c_void);
        Some(r)
    }
}

// ------------------------------------------------------------------ COM object

#[repr(C)]
struct Acc {
    vtbl: &'static Vtbl,
    refs: AtomicU32,
    hwnd: HWND,
}

type This = *mut c_void;

#[repr(C)]
struct Vtbl {
    query_interface: unsafe extern "system" fn(This, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(This) -> u32,
    release: unsafe extern "system" fn(This) -> u32,
    get_type_info_count: unsafe extern "system" fn(This, *mut u32) -> HRESULT,
    get_type_info: unsafe extern "system" fn(This, u32, u32, *mut *mut c_void) -> HRESULT,
    get_ids_of_names: unsafe extern "system" fn(This, *const GUID, *const *const u16, u32, u32, *mut i32) -> HRESULT,
    invoke: unsafe extern "system" fn(This, i32, *const GUID, u32, u16, *mut c_void, *mut c_void, *mut c_void, *mut u32) -> HRESULT,
    get_acc_parent: unsafe extern "system" fn(This, *mut *mut c_void) -> HRESULT,
    get_acc_child_count: unsafe extern "system" fn(This, *mut i32) -> HRESULT,
    get_acc_child: unsafe extern "system" fn(This, VARIANT, *mut *mut c_void) -> HRESULT,
    get_acc_name: unsafe extern "system" fn(This, VARIANT, *mut BSTR) -> HRESULT,
    get_acc_value: unsafe extern "system" fn(This, VARIANT, *mut BSTR) -> HRESULT,
    get_acc_description: unsafe extern "system" fn(This, VARIANT, *mut BSTR) -> HRESULT,
    get_acc_role: unsafe extern "system" fn(This, VARIANT, *mut VARIANT) -> HRESULT,
    get_acc_state: unsafe extern "system" fn(This, VARIANT, *mut VARIANT) -> HRESULT,
    get_acc_help: unsafe extern "system" fn(This, VARIANT, *mut BSTR) -> HRESULT,
    get_acc_help_topic: unsafe extern "system" fn(This, *mut BSTR, VARIANT, *mut i32) -> HRESULT,
    get_acc_keyboard_shortcut: unsafe extern "system" fn(This, VARIANT, *mut BSTR) -> HRESULT,
    get_acc_focus: unsafe extern "system" fn(This, *mut VARIANT) -> HRESULT,
    get_acc_selection: unsafe extern "system" fn(This, *mut VARIANT) -> HRESULT,
    get_acc_default_action: unsafe extern "system" fn(This, VARIANT, *mut BSTR) -> HRESULT,
    acc_select: unsafe extern "system" fn(This, i32, VARIANT) -> HRESULT,
    acc_location: unsafe extern "system" fn(This, *mut i32, *mut i32, *mut i32, *mut i32, VARIANT) -> HRESULT,
    acc_navigate: unsafe extern "system" fn(This, i32, VARIANT, *mut VARIANT) -> HRESULT,
    acc_hit_test: unsafe extern "system" fn(This, i32, i32, *mut VARIANT) -> HRESULT,
    acc_do_default_action: unsafe extern "system" fn(This, VARIANT) -> HRESULT,
    put_acc_name: unsafe extern "system" fn(This, VARIANT, BSTR) -> HRESULT,
    put_acc_value: unsafe extern "system" fn(This, VARIANT, BSTR) -> HRESULT,
}

static VTBL: Vtbl = Vtbl {
    query_interface,
    add_ref,
    release,
    get_type_info_count,
    get_type_info,
    get_ids_of_names,
    invoke,
    get_acc_parent,
    get_acc_child_count,
    get_acc_child,
    get_acc_name,
    get_acc_value,
    get_acc_description: no_bstr,
    get_acc_role,
    get_acc_state,
    get_acc_help: no_bstr,
    get_acc_help_topic,
    get_acc_keyboard_shortcut: no_bstr,
    get_acc_focus,
    get_acc_selection,
    get_acc_default_action,
    acc_select,
    acc_location,
    acc_navigate,
    acc_hit_test,
    acc_do_default_action,
    put_acc_name,
    put_acc_value: put_acc_name,
};

fn acc<'a>(this: This) -> &'a Acc {
    unsafe { &*(this as *const Acc) }
}

fn same(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

fn bstr(s: &str) -> BSTR {
    let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    unsafe { SysAllocString(w.as_ptr()) }
}

fn var_i4(v: i32) -> VARIANT {
    let mut out: VARIANT = unsafe { std::mem::zeroed() };
    out.Anonymous.Anonymous.vt = VT_I4;
    out.Anonymous.Anonymous.Anonymous.lVal = v;
    out
}

/// Child id from a VARIANT: Some(None) = the panel itself, Some(Some(i)) = item i.
fn child(v: &VARIANT, n: usize) -> Option<Option<usize>> {
    unsafe {
        if v.Anonymous.Anonymous.vt != VT_I4 {
            return None;
        }
        match v.Anonymous.Anonymous.Anonymous.lVal {
            0 => Some(None),
            id if id > 0 && (id as usize) <= n => Some(Some(id as usize - 1)),
            _ => None,
        }
    }
}

fn items() -> Vec<Item> {
    provider().map_or_else(Vec::new, |p| p.items())
}

unsafe extern "system" fn query_interface(this: This, riid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let r = &*riid;
    if same(r, &IID_IUNKNOWN) || same(r, &IID_IDISPATCH) || same(r, &IID_IACCESSIBLE) {
        add_ref(this);
        *out = this;
        0
    } else {
        *out = std::ptr::null_mut();
        E_NOINTERFACE
    }
}

unsafe extern "system" fn add_ref(this: This) -> u32 {
    acc(this).refs.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn release(this: This) -> u32 {
    let n = acc(this).refs.fetch_sub(1, Ordering::Release) - 1;
    if n == 0 {
        drop(Box::from_raw(this as *mut Acc));
    }
    n
}

unsafe extern "system" fn get_type_info_count(_: This, n: *mut u32) -> HRESULT {
    *n = 0;
    0
}
unsafe extern "system" fn get_type_info(_: This, _: u32, _: u32, _: *mut *mut c_void) -> HRESULT {
    E_NOTIMPL
}
unsafe extern "system" fn get_ids_of_names(_: This, _: *const GUID, _: *const *const u16, _: u32, _: u32, _: *mut i32) -> HRESULT {
    E_NOTIMPL
}
unsafe extern "system" fn invoke(_: This, _: i32, _: *const GUID, _: u32, _: u16, _: *mut c_void, _: *mut c_void, _: *mut c_void, _: *mut u32) -> HRESULT {
    E_NOTIMPL
}

unsafe extern "system" fn get_acc_parent(this: This, out: *mut *mut c_void) -> HRESULT {
    // The window's own standard object, so Narrator can walk back up.
    AccessibleObjectFromWindow(acc(this).hwnd, OBJID_WINDOW as u32, &IID_IDISPATCH, out)
}

unsafe extern "system" fn get_acc_child_count(_: This, n: *mut i32) -> HRESULT {
    *n = items().len() as i32;
    0
}

unsafe extern "system" fn get_acc_child(_: This, _: VARIANT, out: *mut *mut c_void) -> HRESULT {
    *out = std::ptr::null_mut();
    S_FALSE // all children are simple elements
}

unsafe extern "system" fn get_acc_name(_: This, v: VARIANT, out: *mut BSTR) -> HRESULT {
    let it = items();
    match child(&v, it.len()) {
        Some(None) => *out = bstr("Viper Companion"),
        Some(Some(i)) => *out = bstr(&it[i].name),
        None => return E_INVALIDARG,
    }
    0
}

unsafe extern "system" fn get_acc_value(_: This, v: VARIANT, out: *mut BSTR) -> HRESULT {
    let it = items();
    *out = std::ptr::null_mut();
    match child(&v, it.len()) {
        Some(Some(i)) => match &it[i].value {
            Some(s) => {
                *out = bstr(s);
                0
            }
            None => S_FALSE,
        },
        Some(None) => S_FALSE,
        None => E_INVALIDARG,
    }
}

unsafe extern "system" fn no_bstr(_: This, _: VARIANT, out: *mut BSTR) -> HRESULT {
    *out = std::ptr::null_mut();
    S_FALSE
}

unsafe extern "system" fn get_acc_help_topic(_: This, out: *mut BSTR, _: VARIANT, _: *mut i32) -> HRESULT {
    *out = std::ptr::null_mut();
    S_FALSE
}

unsafe extern "system" fn get_acc_role(_: This, v: VARIANT, out: *mut VARIANT) -> HRESULT {
    let it = items();
    match child(&v, it.len()) {
        Some(None) => *out = var_i4(ROLE_SYSTEM_CLIENT as i32),
        Some(Some(i)) => *out = var_i4(it[i].role as i32),
        None => return E_INVALIDARG,
    }
    0
}

unsafe extern "system" fn get_acc_state(_: This, v: VARIANT, out: *mut VARIANT) -> HRESULT {
    let it = items();
    let focus = provider().and_then(|p| p.focused());
    let state = match child(&v, it.len()) {
        Some(None) => STATE_SYSTEM_FOCUSABLE,
        Some(Some(i)) => {
            let mut s = STATE_SYSTEM_FOCUSABLE;
            if focus == Some(i) {
                s |= STATE_SYSTEM_FOCUSED;
            }
            if it[i].checked == Some(true) {
                s |= STATE_SYSTEM_CHECKED;
            }
            s
        }
        None => return E_INVALIDARG,
    };
    *out = var_i4(state as i32);
    0
}

unsafe extern "system" fn get_acc_focus(this: This, out: *mut VARIANT) -> HRESULT {
    *out = std::mem::zeroed();
    if GetForegroundWindow() != acc(this).hwnd {
        (*out).Anonymous.Anonymous.vt = VT_EMPTY;
        return S_FALSE;
    }
    *out = var_i4(provider().and_then(|p| p.focused()).map_or(0, |i| i as i32 + 1));
    0
}

unsafe extern "system" fn get_acc_selection(_: This, out: *mut VARIANT) -> HRESULT {
    *out = std::mem::zeroed();
    (*out).Anonymous.Anonymous.vt = VT_EMPTY;
    S_FALSE
}

unsafe extern "system" fn get_acc_default_action(_: This, v: VARIANT, out: *mut BSTR) -> HRESULT {
    let it = items();
    *out = std::ptr::null_mut();
    match child(&v, it.len()) {
        Some(Some(i)) => {
            let a = match it[i].role {
                ROLE_BUTTON => "Press",
                ROLE_SWITCH => "Toggle",
                _ => return S_FALSE,
            };
            *out = bstr(a);
            0
        }
        Some(None) => S_FALSE,
        None => E_INVALIDARG,
    }
}

unsafe extern "system" fn acc_select(_: This, flags: i32, v: VARIANT) -> HRESULT {
    let n = items().len();
    if let Some(Some(i)) = child(&v, n) {
        if flags as u32 & SELFLAG_TAKEFOCUS != 0 {
            if let Some(p) = provider() {
                p.focus(i);
            }
        }
        return 0;
    }
    S_FALSE
}

unsafe extern "system" fn acc_location(this: This, x: *mut i32, y: *mut i32, w: *mut i32, h: *mut i32, v: VARIANT) -> HRESULT {
    let it = items();
    let hwnd = acc(this).hwnd;
    let r = match child(&v, it.len()) {
        Some(Some(i)) => it[i].rect,
        Some(None) => {
            let mut cr: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut cr);
            (0.0, 0.0, cr.right as f32, cr.bottom as f32)
        }
        None => return E_INVALIDARG,
    };
    let mut p = POINT { x: r.0 as i32, y: r.1 as i32 };
    ClientToScreen(hwnd, &mut p);
    *x = p.x;
    *y = p.y;
    *w = r.2 as i32;
    *h = r.3 as i32;
    0
}

unsafe extern "system" fn acc_navigate(_: This, dir: i32, start: VARIANT, out: *mut VARIANT) -> HRESULT {
    let n = items().len();
    *out = std::mem::zeroed();
    let from = child(&start, n);
    let to = match (dir as u32, from) {
        (NAVDIR_FIRSTCHILD, Some(None)) if n > 0 => Some(0),
        (NAVDIR_LASTCHILD, Some(None)) if n > 0 => Some(n - 1),
        (NAVDIR_NEXT | NAVDIR_DOWN | NAVDIR_RIGHT, Some(Some(i))) if i + 1 < n => Some(i + 1),
        (NAVDIR_PREVIOUS | NAVDIR_UP | NAVDIR_LEFT, Some(Some(i))) if i > 0 => Some(i - 1),
        _ => None,
    };
    match to {
        Some(i) => {
            *out = var_i4(i as i32 + 1);
            0
        }
        None => {
            (*out).Anonymous.Anonymous.vt = VT_EMPTY;
            S_FALSE
        }
    }
}

unsafe extern "system" fn acc_hit_test(this: This, sx: i32, sy: i32, out: *mut VARIANT) -> HRESULT {
    let hwnd = acc(this).hwnd;
    let mut origin = POINT { x: 0, y: 0 };
    ClientToScreen(hwnd, &mut origin);
    let (x, y) = ((sx - origin.x) as f32, (sy - origin.y) as f32);
    let mut cr: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut cr);
    *out = std::mem::zeroed();
    if x < 0.0 || y < 0.0 || x >= cr.right as f32 || y >= cr.bottom as f32 {
        (*out).Anonymous.Anonymous.vt = VT_EMPTY;
        return S_FALSE;
    }
    let id = items()
        .iter()
        .position(|it| x >= it.rect.0 && y >= it.rect.1 && x < it.rect.0 + it.rect.2 && y < it.rect.1 + it.rect.3)
        .map_or(0, |i| i as i32 + 1);
    *out = var_i4(id);
    let _ = VT_DISPATCH;
    0
}

unsafe extern "system" fn acc_do_default_action(_: This, v: VARIANT) -> HRESULT {
    let n = items().len();
    match child(&v, n) {
        Some(Some(i)) => {
            if let Some(p) = provider() {
                p.activate(i);
            }
            0
        }
        Some(None) => S_FALSE,
        None => E_INVALIDARG,
    }
}

unsafe extern "system" fn put_acc_name(_: This, _: VARIANT, _: BSTR) -> HRESULT {
    E_NOTIMPL
}
