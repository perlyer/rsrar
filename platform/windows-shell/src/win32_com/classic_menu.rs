//! Classic `IShellExtInit`, `IContextMenu`, and `IClassFactory` COM implementations.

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
unsafe extern "system" fn cm_init(
    _this: *mut c_void,
    _folder: *const c_void,
    _data: *mut c_void,
    _hkey: *mut c_void,
) -> HRESULT {
    S_OK
}
unsafe extern "system" fn cm_query_menu(
    _this: *mut c_void,
    hmenu: *mut c_void,
    index_menu: u32,
    id_cmd_first: u32,
    _id_cmd_last: u32,
    _flags: u32,
) -> HRESULT {
    for (i, verb) in ShellVerb::ALL.iter().enumerate() {
        let text: Vec<u16> = verb
            .title()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            InsertMenuW(
                hmenu,
                index_menu + u32::try_from(i).unwrap_or(0),
                MF_STRING,
                (id_cmd_first + u32::try_from(i).unwrap_or(0)) as usize,
                text.as_ptr(),
            )
        };
    }
    i32::try_from(ShellVerb::ALL.len()).unwrap_or(0)
}
unsafe extern "system" fn cm_invoke(this: *mut c_void, ici: *const CMINVOKECOMMANDINFO) -> HRESULT {
    let base = unsafe {
        this.cast::<u8>()
            .sub(std::mem::size_of::<*const c_void>())
            .cast::<RsrarClassicContextMenu>()
    };
    let cm = unsafe { &*base };
    let verb_ptr = unsafe { (*ici).lp_verb } as usize;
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
    if !outer.is_null() {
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
        return E_FAIL;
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
