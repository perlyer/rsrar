//! Minimal Win32 COM vtables, DLL exports, and direct GUI/pipe dispatcher.

mod classic_menu;
mod explorer_command;

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};

use super::{
    PipeCommandFrame, ShellVerb, build_windows_cmdline, deduplicate_multivolume_paths,
    encode_pipe_frame, ipc_pipe_name,
};

type HRESULT = i32;
const S_OK: HRESULT = 0;
const S_FALSE: HRESULT = 1;
const E_NOINTERFACE: HRESULT = -2_147_467_262_i32;
const E_POINTER: HRESULT = -2_147_467_261_i32;
const E_CLASS_NO_AGGREGATION: HRESULT = -2_147_221_232_i32;
const CLASS_E_CLASSNOTAVAILABLE: HRESULT = -2_147_221_231_i32;
const E_NOTIMPL: HRESULT = -2_147_467_263_i32;
const E_FAIL: HRESULT = -2_147_467_259_i32;

const ECF_HASSUBCOMMANDS: u32 = 0x01;
const ECF_DEFAULT: u32 = 0x00;
const ECS_ENABLED: u32 = 0x00;
const CMF_DEFAULTONLY: u32 = 0x0000_0001;
const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: u32 = 0x0000_0002;
const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x0000_0004;
const SIGDN_FILESYSPATH: u32 = 0x8005_8000;
const MF_STRING: u32 = 0x0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const OPEN_EXISTING: u32 = 3;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const INVALID_HANDLE_VALUE: *mut c_void = -1isize as *mut c_void;

static ACTIVE_OBJECTS: AtomicU32 = AtomicU32::new(0);

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct GUID {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

pub const CLSID_RSRAR_EXPLORER_CMD: GUID = GUID {
    data1: 0x7A9C_4E12,
    data2: 0x5B31,
    data3: 0x4E88,
    data4: [0x92, 0x11, 0x52, 0x53, 0x52, 0x41, 0x52, 0x01],
};
const IID_IUNKNOWN: GUID = GUID {
    data1: 0x0000_0000,
    data2: 0,
    data3: 0,
    data4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46],
};
const IID_ICLASS_FACTORY: GUID = GUID {
    data1: 0x0000_0001,
    data2: 0,
    data3: 0,
    data4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46],
};
const IID_IEXPLORER_COMMAND: GUID = GUID {
    data1: 0xA08C_E4D0,
    data2: 0xFA25,
    data3: 0x44AB,
    data4: [0xB5, 0x7C, 0xC7, 0xB1, 0xC3, 0x23, 0xE0, 0xB9],
};
const IID_IENUM_EXPLORER_COMMAND: GUID = GUID {
    data1: 0xA888_26F8,
    data2: 0x186F,
    data3: 0x4987,
    data4: [0xAA, 0xDE, 0xEA, 0x0C, 0xEF, 0x8F, 0xBF, 0xE8],
};
const IID_ISHELL_EXT_INIT: GUID = GUID {
    data1: 0x0002_14E8,
    data2: 0,
    data3: 0,
    data4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46],
};
const IID_ICONTEXT_MENU: GUID = GUID {
    data1: 0x0002_14E4,
    data2: 0,
    data3: 0,
    data4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46],
};

#[repr(C)]
struct IUnknownVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct IClassFactoryVtbl {
    base: IUnknownVtbl,
    create_instance: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT,
    lock_server: unsafe extern "system" fn(*mut c_void, i32) -> HRESULT,
}

#[repr(C)]
struct IShellItemVtbl {
    base: IUnknownVtbl,
    _bind_to_handler: *const c_void,
    _get_parent: *const c_void,
    get_display_name: unsafe extern "system" fn(*mut c_void, u32, *mut *mut u16) -> HRESULT,
}

#[repr(C)]
struct IShellItemArrayVtbl {
    base: IUnknownVtbl,
    _bind_to_handler: *const c_void,
    _get_property_store: *const c_void,
    _get_property_description_list: *const c_void,
    _get_attributes: *const c_void,
    get_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
    get_item_at: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
struct IExplorerCommandVtbl {
    base: IUnknownVtbl,
    get_title: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut u16) -> HRESULT,
    get_icon: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut u16) -> HRESULT,
    get_tool_tip: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut u16) -> HRESULT,
    get_canonical_name: unsafe extern "system" fn(*mut c_void, *mut GUID) -> HRESULT,
    get_state: unsafe extern "system" fn(*mut c_void, *mut c_void, i32, *mut u32) -> HRESULT,
    invoke: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT,
    get_flags: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
    enum_sub_commands: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
struct IEnumExplorerCommandVtbl {
    base: IUnknownVtbl,
    next: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void, *mut u32) -> HRESULT,
    skip: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
    reset: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    clone_enum: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
struct IShellExtInitVtbl {
    base: IUnknownVtbl,
    initialize:
        unsafe extern "system" fn(*mut c_void, *const c_void, *mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
struct IContextMenuVtbl {
    base: IUnknownVtbl,
    query_context_menu:
        unsafe extern "system" fn(*mut c_void, *mut c_void, u32, u32, u32, u32) -> HRESULT,
    invoke_command: unsafe extern "system" fn(*mut c_void, *const CMINVOKECOMMANDINFO) -> HRESULT,
    get_command_string:
        unsafe extern "system" fn(*mut c_void, usize, u32, *mut u32, *mut i8, u32) -> HRESULT,
}

#[repr(C)]
struct CMINVOKECOMMANDINFO {
    cb_size: u32,
    f_mask: u32,
    hwnd: *mut c_void,
    lp_verb: *const i8,
    lp_parameters: *const i8,
    lp_directory: *const i8,
    n_show: i32,
    dw_hot_key: u32,
    h_icon: *mut c_void,
}

#[repr(C)]
struct PROCESS_INFORMATION {
    h_process: *mut c_void,
    h_thread: *mut c_void,
    dw_process_id: u32,
    dw_thread_id: u32,
}

#[repr(C)]
struct STARTUPINFOW {
    cb: u32,
    reserved: *mut u16,
    desktop: *mut u16,
    title: *mut u16,
    x: u32,
    y: u32,
    x_size: u32,
    y_size: u32,
    x_count: u32,
    y_count: u32,
    fill_attr: u32,
    flags: u32,
    show_window: u16,
    cb_reserved2: u16,
    lp_reserved2: *mut u8,
    std_in: *mut c_void,
    std_out: *mut c_void,
    std_err: *mut c_void,
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoTaskMemAlloc(cb: usize) -> *mut c_void;
    fn CoTaskMemFree(pv: *mut c_void);
}
#[link(name = "user32")]
unsafe extern "system" {
    fn InsertMenuW(hmenu: *mut c_void, pos: u32, flags: u32, id: usize, text: *const u16) -> i32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        sa: *mut c_void,
        disposition: u32,
        flags: u32,
        template: *mut c_void,
    ) -> *mut c_void;
    fn WriteFile(
        file: *mut c_void,
        buf: *const u8,
        len: u32,
        written: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn CloseHandle(h: *mut c_void) -> i32;
    fn GetModuleHandleExW(
        dw_flags: u32,
        lp_module_name: *const u16,
        ph_module: *mut *mut c_void,
    ) -> i32;
    fn GetModuleFileNameW(h_module: *mut c_void, lp_filename: *mut u16, n_size: u32) -> u32;
    fn CreateProcessW(
        app: *const u16,
        cmdline: *mut u16,
        pa: *mut c_void,
        ta: *mut c_void,
        inherit: i32,
        flags: u32,
        env: *mut c_void,
        cwd: *const u16,
        si: *mut STARTUPINFOW,
        pi: *mut PROCESS_INFORMATION,
    ) -> i32;
}

unsafe fn alloc_cotask_utf16(s: &str) -> *mut u16 {
    let units: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = units.len() * 2;
    let ptr = unsafe { CoTaskMemAlloc(bytes) }.cast::<u16>();
    if !ptr.is_null() {
        unsafe { ptr::copy_nonoverlapping(units.as_ptr(), ptr, units.len()) };
    }
    ptr
}

unsafe fn extract_paths_from_item_array(items: *mut c_void) -> Vec<String> {
    if items.is_null() {
        return Vec::new();
    }
    let vtbl = unsafe { *(*(items.cast::<*const IShellItemArrayVtbl>())) };
    let mut count = 0u32;
    if unsafe { (vtbl.get_count)(items, &raw mut count) } < 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count {
        let mut item: *mut c_void = ptr::null_mut();
        if unsafe { (vtbl.get_item_at)(items, i, &raw mut item) } >= 0 && !item.is_null() {
            let ivtbl = unsafe { *(*(item.cast::<*const IShellItemVtbl>())) };
            let mut name_ptr: *mut u16 = ptr::null_mut();
            if unsafe { (ivtbl.get_display_name)(item, SIGDN_FILESYSPATH, &raw mut name_ptr) } >= 0
                && !name_ptr.is_null()
            {
                let mut len = 0usize;
                while unsafe { *name_ptr.add(len) } != 0 {
                    len += 1;
                }
                let slice = unsafe { std::slice::from_raw_parts(name_ptr, len) };
                out.push(String::from_utf16_lossy(slice));
                unsafe { CoTaskMemFree(name_ptr.cast::<c_void>()) };
            }
            unsafe { (ivtbl.base.release)(item) };
        }
    }
    deduplicate_multivolume_paths(&out)
}

pub(super) fn resolve_sibling_gui_exe() -> Option<std::path::PathBuf> {
    let mut hmod: *mut c_void = ptr::null_mut();
    let anchor = resolve_sibling_gui_exe as *const () as *const u16;
    let ok = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            anchor,
            &raw mut hmod,
        )
    };
    if ok == 0 || hmod.is_null() {
        return None;
    }
    for cap in [260usize, 1024, 4096, 32_768] {
        let mut buf = vec![0u16; cap];
        let got = unsafe {
            GetModuleFileNameW(
                hmod,
                buf.as_mut_ptr(),
                u32::try_from(buf.len()).unwrap_or(u32::MAX),
            )
        } as usize;
        if got == 0 {
            return None;
        }
        if got < buf.len() {
            let dll_path = std::path::PathBuf::from(String::from_utf16_lossy(&buf[..got]));
            return dll_path.parent().map(|dir| dir.join("rsrar-gui.exe"));
        }
    }
    None
}

fn dispatch_verb_to_gui(verb: ShellVerb, paths: &[String]) {
    if paths.is_empty() {
        return;
    }
    let sid = std::env::var("USERNAME").unwrap_or_else(|_| "default".to_owned());
    let pipe_path = ipc_pipe_name(&sid);
    let pipe_w: Vec<u16> = pipe_path.encode_utf16().chain(std::iter::once(0)).collect();
    let frame = encode_pipe_frame(&PipeCommandFrame {
        verb: verb.canonical_name().to_owned(),
        paths: paths.to_vec(),
    });
    let handle = unsafe {
        CreateFileW(
            pipe_w.as_ptr(),
            GENERIC_WRITE,
            0,
            ptr::null_mut(),
            OPEN_EXISTING,
            0,
            ptr::null_mut(),
        )
    };
    if handle != INVALID_HANDLE_VALUE {
        let mut written = 0u32;
        let ok = unsafe {
            WriteFile(
                handle,
                frame.as_ptr(),
                u32::try_from(frame.len()).unwrap_or(0),
                &raw mut written,
                ptr::null_mut(),
            )
        };
        unsafe { CloseHandle(handle) };
        if ok != 0 {
            return;
        }
    }
    // Fallback: direct `CreateProcessW` targeting the sibling `rsrar-gui.exe` by full path.
    let Some(gui_path) = resolve_sibling_gui_exe() else {
        return;
    };
    let gui_str = gui_path.to_string_lossy().into_owned();
    let app_w: Vec<u16> = gui_str.encode_utf16().chain(std::iter::once(0)).collect();
    let mut cmdline_parts = vec![gui_str];
    cmdline_parts.extend(verb.build_gui_launch_args(paths));
    let cmdline = build_windows_cmdline(&cmdline_parts);
    let mut cmd_w: Vec<u16> = cmdline.encode_utf16().chain(std::iter::once(0)).collect();
    let mut si = STARTUPINFOW {
        cb: u32::try_from(std::mem::size_of::<STARTUPINFOW>()).unwrap_or(0),
        reserved: ptr::null_mut(),
        desktop: ptr::null_mut(),
        title: ptr::null_mut(),
        x: 0,
        y: 0,
        x_size: 0,
        y_size: 0,
        x_count: 0,
        y_count: 0,
        fill_attr: 0,
        flags: 0,
        show_window: 0,
        cb_reserved2: 0,
        lp_reserved2: ptr::null_mut(),
        std_in: ptr::null_mut(),
        std_out: ptr::null_mut(),
        std_err: ptr::null_mut(),
    };
    let mut pi = PROCESS_INFORMATION {
        h_process: ptr::null_mut(),
        h_thread: ptr::null_mut(),
        dw_process_id: 0,
        dw_thread_id: 0,
    };
    if unsafe {
        CreateProcessW(
            app_w.as_ptr(),
            cmd_w.as_mut_ptr(),
            ptr::null_mut(),
            ptr::null_mut(),
            0,
            CREATE_NO_WINDOW,
            ptr::null_mut(),
            ptr::null(),
            &raw mut si,
            &raw mut pi,
        )
    } != 0
    {
        unsafe {
            CloseHandle(pi.h_thread);
            CloseHandle(pi.h_process);
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if ACTIVE_OBJECTS.load(Ordering::Acquire) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}
