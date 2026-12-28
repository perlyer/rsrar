//! Classic `IShellExtInit`, `IContextMenu`, and `IClassFactory` COM implementations.

use super::explorer_command::{EXPLORER_CMD_VTBL, RsrarExplorerCommand};
use super::*;

#[repr(C)]
struct RsrarClassicContextMenu {
    init_vtbl: *const IShellExtInitVtbl,
    menu_vtbl: *const IContextMenuVtbl,
    refs: AtomicU32,
    paths: Vec<String>,
}

static SHELL_EXT_INIT_VTBL: IShellExtInitVtbl = IShellExtInitVtbl {
    base: IUnknownVtbl {
        query_interface: cm_qi,
        add_ref: cm_add_ref,
        release: cm_release,
    },
    initialize: cm_init,
};
static CONTEXT_MENU_VTBL: IContextMenuVtbl = IContextMenuVtbl {
    base: IUnknownVtbl {
        query_interface: cm_menu_qi,
        add_ref: cm_menu_add_ref,
        release: cm_menu_release,
    },
    query_context_menu: cm_query_menu,
    invoke_command: cm_invoke,
    get_command_string: cm_get_str,
};

unsafe extern "system" fn cm_qi(
    this: *mut c_void,
    riid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if this.is_null() || riid.is_null() || out.is_null() {
        return E_POINTER;
    }
    let id = unsafe { *riid };
    if id == IID_IUNKNOWN || id == IID_ISHELL_EXT_INIT {
        unsafe { *out = this };
        unsafe { cm_add_ref(this) };
        S_OK
    } else if id == IID_ICONTEXT_MENU {
        let menu_ptr = unsafe { this.cast::<u8>().add(std::mem::size_of::<*const c_void>()) };
        unsafe { *out = menu_ptr.cast::<c_void>() };
        unsafe { cm_add_ref(this) };
        S_OK
    } else {
        unsafe { *out = ptr::null_mut() };
        E_NOINTERFACE
    }
}
unsafe extern "system" fn cm_menu_qi(
    this: *mut c_void,
    riid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if this.is_null() || riid.is_null() || out.is_null() {
        return E_POINTER;
    }
    let base = unsafe {
        this.cast::<u8>()
            .sub(std::mem::size_of::<*const c_void>())
            .cast::<c_void>()
    };
    unsafe { cm_qi(base, riid, out) }
}
unsafe extern "system" fn cm_add_ref(this: *mut c_void) -> u32 {
    unsafe {
        (*this.cast::<RsrarClassicContextMenu>())
            .refs
            .fetch_add(1, Ordering::AcqRel)
            + 1
    }
}
unsafe extern "system" fn cm_menu_add_ref(this: *mut c_void) -> u32 {
    let base = unsafe {
        this.cast::<u8>()
            .sub(std::mem::size_of::<*const c_void>())
            .cast::<c_void>()
    };
    unsafe { cm_add_ref(base) }
}
unsafe extern "system" fn cm_release(this: *mut c_void) -> u32 {
    let prev = unsafe {
        (*this.cast::<RsrarClassicContextMenu>())
            .refs
            .fetch_sub(1, Ordering::AcqRel)
    };
    if prev == 1 {
        unsafe { drop(Box::from_raw(this.cast::<RsrarClassicContextMenu>())) };
        ACTIVE_OBJECTS.fetch_sub(1, Ordering::AcqRel);
    }
    prev - 1
}
unsafe extern "system" fn cm_menu_release(this: *mut c_void) -> u32 {
    let base = unsafe {
        this.cast::<u8>()
            .sub(std::mem::size_of::<*const c_void>())
            .cast::<c_void>()
    };
    unsafe { cm_release(base) }
}
#[repr(C)]
#[derive(Clone, Copy)]
struct FORMATETC {
    cf_format: u16,
    ptd: *mut c_void,
    dw_aspect: u32,
    lindex: i32,
    tymed: u32,
}

#[repr(C)]
struct STGMEDIUM {
    tymed: u32,
    data: *mut c_void,
    punk_for_release: *mut c_void,
}

#[repr(C)]
struct IDataObjectGetVtbl {
    _base: IUnknownVtbl,
    get_data: unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut STGMEDIUM) -> HRESULT,
}

const CF_HDROP: u16 = 15;
const DVASPECT_CONTENT: u32 = 1;
const TYMED_HGLOBAL: u32 = 1;

#[link(name = "shell32")]
unsafe extern "system" {
    fn DragQueryFileW(hdrop: *mut c_void, i_file: u32, lpsz_file: *mut u16, cch: u32) -> u32;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn ReleaseStgMedium(pmedium: *mut STGMEDIUM);
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalLock(hmem: *mut c_void) -> *mut c_void;
    fn GlobalUnlock(hmem: *mut c_void) -> i32;
}

unsafe extern "system" fn cm_init(
    this: *mut c_void,
    _folder: *const c_void,
    data_obj: *mut c_void,
    _hkey: *mut c_void,
) -> HRESULT {
    if data_obj.is_null() {
        return E_FAIL;
    }
    let fmt = FORMATETC {
        cf_format: CF_HDROP,
        ptd: ptr::null_mut(),
        dw_aspect: DVASPECT_CONTENT,
        lindex: -1,
        tymed: TYMED_HGLOBAL,
    };
    let mut med = STGMEDIUM {
        tymed: 0,
        data: ptr::null_mut(),
        punk_for_release: ptr::null_mut(),
    };
    let vtbl = unsafe { *(*(data_obj.cast::<*const IDataObjectGetVtbl>())) };
    if unsafe { (vtbl.get_data)(data_obj, &raw const fmt, &raw mut med) } < 0 || med.data.is_null()
    {
        return E_FAIL;
    }
    let mut paths = Vec::new();
    let hdrop = unsafe { GlobalLock(med.data) };
    if !hdrop.is_null() {
        let count = unsafe { DragQueryFileW(hdrop, u32::MAX, ptr::null_mut(), 0) };
        for i in 0..count {
            let len = unsafe { DragQueryFileW(hdrop, i, ptr::null_mut(), 0) };
            if len == 0 {
                continue;
            }
            let mut buf = vec![0u16; (len as usize) + 1];
            let got = unsafe { DragQueryFileW(hdrop, i, buf.as_mut_ptr(), len + 1) };
            if got > 0 {
                let slice = buf.get(..got as usize).unwrap_or(&buf);
                paths.push(String::from_utf16_lossy(slice));
            }
        }
        unsafe { GlobalUnlock(med.data) };
    }
    unsafe { ReleaseStgMedium(&raw mut med) };
    let cm = unsafe { &mut *this.cast::<RsrarClassicContextMenu>() };
    cm.paths = deduplicate_multivolume_paths(&paths);
    S_OK
}
unsafe extern "system" fn cm_query_menu(
    _this: *mut c_void,
    hmenu: *mut c_void,
    index_menu: u32,
    id_cmd_first: u32,
    id_cmd_last: u32,
    flags: u32,
) -> HRESULT {
    if hmenu.is_null() {
        return E_POINTER;
    }
    if (flags & CMF_DEFAULTONLY) != 0 {
        return 0;
    }
    if id_cmd_last < id_cmd_first {
        return 0;
    }
    let max_slots = usize::try_from(id_cmd_last - id_cmd_first)
        .unwrap_or(usize::MAX)
        .saturating_add(1);
    let count = ShellVerb::ALL.len().min(max_slots);
    for (i, verb) in ShellVerb::ALL.iter().take(count).enumerate() {
        let text: Vec<u16> = verb
            .title()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let offset = u32::try_from(i).unwrap_or(0);
        unsafe {
            InsertMenuW(
                hmenu,
                index_menu.saturating_add(offset),
                MF_STRING,
                (id_cmd_first + offset) as usize,
                text.as_ptr(),
            )
        };
    }
    i32::try_from(count).unwrap_or(0)
}
unsafe extern "system" fn cm_invoke(this: *mut c_void, ici: *const CMINVOKECOMMANDINFO) -> HRESULT {
    if this.is_null() || ici.is_null() {
        return E_POINTER;
    }
    let base = unsafe {
        this.cast::<u8>()
            .sub(std::mem::size_of::<*const c_void>())
            .cast::<RsrarClassicContextMenu>()
    };
    let cm = unsafe { &*base };
    let verb_ptr = unsafe { (*ici).lp_verb } as usize;
    // HIWORD(lp_verb) != 0 means Explorer passed a canonical ANSI verb string, not a numeric ID.
    if (verb_ptr >> 16) != 0 {
        return E_FAIL;
    }
    if let Some(&verb) = ShellVerb::ALL.get(verb_ptr) {
        dispatch_verb_to_gui(verb, &cm.paths);
        S_OK
    } else {
        E_FAIL
    }
}
unsafe extern "system" fn cm_get_str(
    _this: *mut c_void,
    _cmd: usize,
    _type: u32,
    _res: *mut u32,
    _name: *mut i8,
    _cch: u32,
) -> HRESULT {
    E_NOTIMPL
}

#[repr(C)]
struct RsrarClassFactory {
    vtbl: *const IClassFactoryVtbl,
    refs: AtomicU32,
}

static CLASS_FACTORY_VTBL: IClassFactoryVtbl = IClassFactoryVtbl {
    base: IUnknownVtbl {
        query_interface: cf_qi,
        add_ref: cf_add_ref,
        release: cf_release,
    },
    create_instance: cf_create,
    lock_server: cf_lock,
};

unsafe extern "system" fn cf_qi(
    this: *mut c_void,
    riid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if this.is_null() || riid.is_null() || out.is_null() {
        return E_POINTER;
    }
    let id = unsafe { *riid };
    if id == IID_IUNKNOWN || id == IID_ICLASS_FACTORY {
        unsafe { *out = this };
        unsafe { cf_add_ref(this) };
        S_OK
    } else {
        unsafe { *out = ptr::null_mut() };
        E_NOINTERFACE
    }
}
unsafe extern "system" fn cf_add_ref(this: *mut c_void) -> u32 {
    unsafe {
        (*this.cast::<RsrarClassFactory>())
            .refs
            .fetch_add(1, Ordering::AcqRel)
            + 1
    }
}
unsafe extern "system" fn cf_release(this: *mut c_void) -> u32 {
    let prev = unsafe {
        (*this.cast::<RsrarClassFactory>())
            .refs
            .fetch_sub(1, Ordering::AcqRel)
    };
    if prev == 1 {
        unsafe { drop(Box::from_raw(this.cast::<RsrarClassFactory>())) };
        ACTIVE_OBJECTS.fetch_sub(1, Ordering::AcqRel);
    }
    prev - 1
}
unsafe extern "system" fn cf_create(
    _this: *mut c_void,
    outer: *mut c_void,
    riid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if riid.is_null() || out.is_null() {
        return E_POINTER;
    }
    if !outer.is_null() {
        unsafe { *out = ptr::null_mut() };
        return E_CLASS_NO_AGGREGATION;
    }
    let id = unsafe { *riid };
    if id == IID_IEXPLORER_COMMAND || id == IID_IUNKNOWN {
        ACTIVE_OBJECTS.fetch_add(1, Ordering::AcqRel);
        let cmd = Box::into_raw(Box::new(RsrarExplorerCommand {
            vtbl: &EXPLORER_CMD_VTBL,
            refs: AtomicU32::new(1),
            verb: None,
        }));
        unsafe { *out = cmd.cast::<c_void>() };
        S_OK
    } else if id == IID_ISHELL_EXT_INIT || id == IID_ICONTEXT_MENU {
        ACTIVE_OBJECTS.fetch_add(1, Ordering::AcqRel);
        let cm = Box::into_raw(Box::new(RsrarClassicContextMenu {
            init_vtbl: &SHELL_EXT_INIT_VTBL,
            menu_vtbl: &CONTEXT_MENU_VTBL,
            refs: AtomicU32::new(1),
            paths: Vec::new(),
        }));
        let hr = unsafe { cm_qi(cm.cast::<c_void>(), riid, out) };
        unsafe { cm_release(cm.cast::<c_void>()) };
        hr
    } else {
        unsafe { *out = ptr::null_mut() };
        E_NOINTERFACE
    }
}
unsafe extern "system" fn cf_lock(_this: *mut c_void, lock: i32) -> HRESULT {
    if lock != 0 {
        ACTIVE_OBJECTS.fetch_add(1, Ordering::AcqRel);
    } else {
        ACTIVE_OBJECTS.fetch_sub(1, Ordering::AcqRel);
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if rclsid.is_null() || riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    if unsafe { *rclsid } != CLSID_RSRAR_EXPLORER_CMD {
        unsafe { *ppv = ptr::null_mut() };
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    ACTIVE_OBJECTS.fetch_add(1, Ordering::AcqRel);
    let factory = Box::into_raw(Box::new(RsrarClassFactory {
        vtbl: &CLASS_FACTORY_VTBL,
        refs: AtomicU32::new(1),
    }));
    let hr = unsafe { cf_qi(factory.cast::<c_void>(), riid, ppv) };
    unsafe { cf_release(factory.cast::<c_void>()) };
    hr
}
