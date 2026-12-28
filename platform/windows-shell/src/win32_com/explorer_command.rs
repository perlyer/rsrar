//! Windows 11 `IExplorerCommand` and `IEnumExplorerCommand` COM implementations.

use super::*;

#[repr(C)]
pub(super) struct RsrarExplorerCommand {
    pub(super) vtbl: *const IExplorerCommandVtbl,
    pub(super) refs: AtomicU32,
    pub(super) verb: Option<ShellVerb>,
}

pub(super) static EXPLORER_CMD_VTBL: IExplorerCommandVtbl = IExplorerCommandVtbl {
    base: IUnknownVtbl {
        query_interface: ec_qi,
        add_ref: ec_add_ref,
        release: ec_release,
    },
    get_title: ec_get_title,
    get_icon: ec_get_icon,
    get_tool_tip: ec_get_tooltip,
    get_canonical_name: ec_get_canonical_name,
    get_state: ec_get_state,
    invoke: ec_invoke,
    get_flags: ec_get_flags,
    enum_sub_commands: ec_enum_sub,
};

unsafe extern "system" fn ec_qi(
    this: *mut c_void,
    riid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if this.is_null() || riid.is_null() || out.is_null() {
        return E_POINTER;
    }
    let id = unsafe { *riid };
    if id == IID_IUNKNOWN || id == IID_IEXPLORER_COMMAND {
        unsafe { *out = this };
        unsafe { ec_add_ref(this) };
        S_OK
    } else {
        unsafe { *out = ptr::null_mut() };
        E_NOINTERFACE
    }
}
unsafe extern "system" fn ec_add_ref(this: *mut c_void) -> u32 {
    unsafe {
        (*this.cast::<RsrarExplorerCommand>())
            .refs
            .fetch_add(1, Ordering::AcqRel)
            + 1
    }
}
unsafe extern "system" fn ec_release(this: *mut c_void) -> u32 {
    let prev = unsafe {
        (*this.cast::<RsrarExplorerCommand>())
            .refs
            .fetch_sub(1, Ordering::AcqRel)
    };
    if prev == 1 {
        unsafe { drop(Box::from_raw(this.cast::<RsrarExplorerCommand>())) };
        ACTIVE_OBJECTS.fetch_sub(1, Ordering::AcqRel);
    }
    prev - 1
}
unsafe extern "system" fn ec_get_title(
    this: *mut c_void,
    _items: *mut c_void,
    out: *mut *mut u16,
) -> HRESULT {
    if this.is_null() || out.is_null() {
        return E_POINTER;
    }
    let cmd = unsafe { &*this.cast::<RsrarExplorerCommand>() };
    let label = cmd.verb.map_or("rsrar", ShellVerb::title);
    unsafe { *out = alloc_cotask_utf16(label) };
    S_OK
}
unsafe extern "system" fn ec_get_icon(
    _this: *mut c_void,
    _items: *mut c_void,
    out: *mut *mut u16,
) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    let icon = resolve_sibling_gui_exe().map_or_else(
        || "rsrar-gui.exe,0".to_owned(),
        |p| format!("{},0", p.display()),
    );
    unsafe { *out = alloc_cotask_utf16(&icon) };
    S_OK
}
unsafe extern "system" fn ec_get_tooltip(
    _this: *mut c_void,
    _items: *mut c_void,
    out: *mut *mut u16,
) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    unsafe { *out = ptr::null_mut() };
    E_NOTIMPL
}
unsafe extern "system" fn ec_get_canonical_name(_this: *mut c_void, out: *mut GUID) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    unsafe { *out = CLSID_RSRAR_EXPLORER_CMD };
    S_OK
}
unsafe extern "system" fn ec_get_state(
    _this: *mut c_void,
    _items: *mut c_void,
    _ok: i32,
    out: *mut u32,
) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    unsafe { *out = ECS_ENABLED };
    S_OK
}
unsafe extern "system" fn ec_invoke(
    this: *mut c_void,
    items: *mut c_void,
    _bc: *mut c_void,
) -> HRESULT {
    if this.is_null() {
        return E_POINTER;
    }
    let cmd = unsafe { &*this.cast::<RsrarExplorerCommand>() };
    if let Some(verb) = cmd.verb {
        let paths = unsafe { extract_paths_from_item_array(items) };
        dispatch_verb_to_gui(verb, &paths);
    }
    S_OK
}
unsafe extern "system" fn ec_get_flags(this: *mut c_void, out: *mut u32) -> HRESULT {
    if this.is_null() || out.is_null() {
        return E_POINTER;
    }
    let cmd = unsafe { &*this.cast::<RsrarExplorerCommand>() };
    unsafe {
        *out = if cmd.verb.is_none() {
            ECF_HASSUBCOMMANDS
        } else {
            ECF_DEFAULT
        }
    };
    S_OK
}
unsafe extern "system" fn ec_enum_sub(this: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    if this.is_null() || out.is_null() {
        return E_POINTER;
    }
    let cmd = unsafe { &*this.cast::<RsrarExplorerCommand>() };
    if cmd.verb.is_some() {
        unsafe { *out = ptr::null_mut() };
        return E_NOTIMPL;
    }
    ACTIVE_OBJECTS.fetch_add(1, Ordering::AcqRel);
    let en = Box::into_raw(Box::new(RsrarEnumExplorerCommand {
        vtbl: &ENUM_CMD_VTBL,
        refs: AtomicU32::new(1),
        index: 0,
    }));
    unsafe { *out = en.cast::<c_void>() };
    S_OK
}

#[repr(C)]
struct RsrarEnumExplorerCommand {
    vtbl: *const IEnumExplorerCommandVtbl,
    refs: AtomicU32,
    index: usize,
}

static ENUM_CMD_VTBL: IEnumExplorerCommandVtbl = IEnumExplorerCommandVtbl {
    base: IUnknownVtbl {
        query_interface: en_qi,
        add_ref: en_add_ref,
        release: en_release,
    },
    next: en_next,
    skip: en_skip,
    reset: en_reset,
    clone_enum: en_clone,
};

unsafe extern "system" fn en_qi(
    this: *mut c_void,
    riid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if this.is_null() || riid.is_null() || out.is_null() {
        return E_POINTER;
    }
    let id = unsafe { *riid };
    if id == IID_IUNKNOWN || id == IID_IENUM_EXPLORER_COMMAND {
        unsafe { *out = this };
        unsafe { en_add_ref(this) };
        S_OK
    } else {
        unsafe { *out = ptr::null_mut() };
        E_NOINTERFACE
    }
}
unsafe extern "system" fn en_add_ref(this: *mut c_void) -> u32 {
    unsafe {
        (*this.cast::<RsrarEnumExplorerCommand>())
            .refs
            .fetch_add(1, Ordering::AcqRel)
            + 1
    }
}
unsafe extern "system" fn en_release(this: *mut c_void) -> u32 {
    let prev = unsafe {
        (*this.cast::<RsrarEnumExplorerCommand>())
            .refs
            .fetch_sub(1, Ordering::AcqRel)
    };
    if prev == 1 {
        unsafe { drop(Box::from_raw(this.cast::<RsrarEnumExplorerCommand>())) };
        ACTIVE_OBJECTS.fetch_sub(1, Ordering::AcqRel);
    }
    prev - 1
}
unsafe extern "system" fn en_next(
    this: *mut c_void,
    celt: u32,
    rgelt: *mut *mut c_void,
    fetched: *mut u32,
) -> HRESULT {
    if this.is_null() || (celt > 0 && rgelt.is_null()) || (celt > 1 && fetched.is_null()) {
        return E_POINTER;
    }
    let en = unsafe { &mut *this.cast::<RsrarEnumExplorerCommand>() };
    let mut count = 0u32;
    while count < celt && en.index < ShellVerb::ALL.len() {
        let verb = ShellVerb::ALL[en.index];
        en.index += 1;
        ACTIVE_OBJECTS.fetch_add(1, Ordering::AcqRel);
        let cmd = Box::into_raw(Box::new(RsrarExplorerCommand {
            vtbl: &EXPLORER_CMD_VTBL,
            refs: AtomicU32::new(1),
            verb: Some(verb),
        }));
        unsafe { *rgelt.add(count as usize) = cmd.cast::<c_void>() };
        count += 1;
    }
    if !fetched.is_null() {
        unsafe { *fetched = count };
    }
    if count == celt { S_OK } else { S_FALSE }
}
unsafe extern "system" fn en_skip(this: *mut c_void, celt: u32) -> HRESULT {
    let en = unsafe { &mut *this.cast::<RsrarEnumExplorerCommand>() };
    en.index = en
        .index
        .saturating_add(celt as usize)
        .min(ShellVerb::ALL.len());
    S_OK
}
unsafe extern "system" fn en_reset(this: *mut c_void) -> HRESULT {
    unsafe { (*this.cast::<RsrarEnumExplorerCommand>()).index = 0 };
    S_OK
}
unsafe extern "system" fn en_clone(this: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    if this.is_null() || out.is_null() {
        return E_POINTER;
    }
    let en = unsafe { &*this.cast::<RsrarEnumExplorerCommand>() };
    ACTIVE_OBJECTS.fetch_add(1, Ordering::AcqRel);
    let cloned = Box::into_raw(Box::new(RsrarEnumExplorerCommand {
        vtbl: &ENUM_CMD_VTBL,
        refs: AtomicU32::new(1),
        index: en.index,
    }));
    unsafe { *out = cloned.cast::<c_void>() };
    S_OK
}
