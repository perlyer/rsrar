//! Windows STA COM `IDropSource` + complete 12-slot `IDataObject` + `SHCreateMemStream` + `DoDragDrop`.

use std::path::PathBuf;

use rsrar_core::CoreError;

use super::{DragOutMode, DragPromiseItem};

#[allow(
    unsafe_code,
    clippy::undocumented_unsafe_blocks,
    clippy::upper_case_acronyms,
    clippy::collapsible_if,
    clippy::too_many_lines
)]
mod windows_drag {
    use std::ffi::c_void;
    use std::io::Read;
    use std::path::PathBuf;
    use std::ptr;
    use std::sync::atomic::{AtomicU32, Ordering};

    use rsrar_core::{CancelToken, CoreError};

    use super::super::{build_cf_hdrop_payload, build_file_group_descriptor_w};
    use super::{DragOutMode, DragPromiseItem};

    type HRESULT = i32;
    const S_OK: HRESULT = 0;
    const S_FALSE: HRESULT = 1;
    const E_POINTER: HRESULT = -2_147_467_261_i32;
    const E_NOTIMPL: HRESULT = -2_147_467_263_i32;
    const E_NOINTERFACE: HRESULT = -2_147_467_262_i32;
    const E_INVALIDARG: HRESULT = -2_147_024_809_i32;
    const E_FAIL: HRESULT = -2_147_467_259_i32;
    const DV_E_FORMATETC: HRESULT = -2_147_221_404_i32;
    const DATA_S_SAMEFORMATETC: HRESULT = 0x0004_0130;
    const OLE_E_ADVISENOTSUPPORTED: HRESULT = -2_147_221_501_i32;
    const DRAGDROP_S_DROP: HRESULT = 0x0004_0100;
    const DRAGDROP_S_CANCEL: HRESULT = 0x0004_0101;
    const DRAGDROP_S_USEDEFAULTCURSORS: HRESULT = 0x0004_0102;
    const DROPEFFECT_COPY: u32 = 1;
    const MK_LBUTTON: u32 = 1;
    const VK_LBUTTON: i32 = 0x01;
    const TYMED_HGLOBAL: u32 = 1;
    const TYMED_ISTREAM: u32 = 4;
    const DVASPECT_CONTENT: u32 = 1;
    const DATADIR_GET: u32 = 1;
    const CF_HDROP: u16 = 15;
    const GMEM_MOVEABLE: u32 = 0x0002;
    const GMEM_ZEROINIT: u32 = 0x0040;
    const STGM_READ: u32 = 0x0000_0000;
    const STGM_SHARE_DENY_WRITE: u32 = 0x0000_0020;
    const FILE_ATTRIBUTE_TEMPORARY: u32 = 0x0000_0100;
    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
    const MEM_STREAM_MAX_BYTES: u64 = 64 * 1024 * 1024;

    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Eq)]
    struct GUID {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    const IID_IUNKNOWN: GUID = GUID {
        data1: 0x0000_0000,
        data2: 0,
        data3: 0,
        data4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46],
    };
    const IID_IDROP_SOURCE: GUID = GUID {
        data1: 0x0000_0121,
        data2: 0,
        data3: 0,
        data4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46],
    };
    const IID_IDATA_OBJECT: GUID = GUID {
        data1: 0x0000_010E,
        data2: 0,
        data3: 0,
        data4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46],
    };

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
    struct DropSourceVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        query_continue_drag: unsafe extern "system" fn(*mut c_void, i32, u32) -> HRESULT,
        give_feedback: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
    }

    #[repr(C)]
    struct DropSource {
        vtbl: *const DropSourceVtbl,
        refs: AtomicU32,
        cancel: CancelToken,
    }

    static DROP_SOURCE_VTBL: DropSourceVtbl = DropSourceVtbl {
        query_interface: ds_qi,
        add_ref: ds_add_ref,
        release: ds_release,
        query_continue_drag: ds_query_continue,
        give_feedback: ds_give_feedback,
    };

    unsafe extern "system" fn ds_qi(
        this: *mut c_void,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT {
        if riid.is_null() || out.is_null() {
            return E_POINTER;
        }
        let id = unsafe { *riid };
        if id == IID_IUNKNOWN || id == IID_IDROP_SOURCE {
            unsafe { *out = this };
            unsafe { ds_add_ref(this) };
            S_OK
        } else {
            unsafe { *out = ptr::null_mut() };
            E_NOINTERFACE
        }
    }
    unsafe extern "system" fn ds_add_ref(this: *mut c_void) -> u32 {
        unsafe {
            (*this.cast::<DropSource>())
                .refs
                .fetch_add(1, Ordering::AcqRel)
                + 1
        }
    }
    unsafe extern "system" fn ds_release(this: *mut c_void) -> u32 {
        let prev = unsafe {
            (*this.cast::<DropSource>())
                .refs
                .fetch_sub(1, Ordering::AcqRel)
        };
        if prev == 1 {
            unsafe { drop(Box::from_raw(this.cast::<DropSource>())) };
        }
        prev - 1
    }
    unsafe extern "system" fn ds_query_continue(
        this: *mut c_void,
        escape_pressed: i32,
        key_state: u32,
    ) -> HRESULT {
        if escape_pressed != 0 {
            unsafe { (*this.cast::<DropSource>()).cancel.cancel() };
            return DRAGDROP_S_CANCEL;
        }
        if (key_state & MK_LBUTTON) == 0 {
            return DRAGDROP_S_DROP;
        }
        S_OK
    }
    unsafe extern "system" fn ds_give_feedback(_this: *mut c_void, _effect: u32) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }

    /// Complete 12-slot COM `IDataObject` vtable matching `objidl.h` layout exactly.
    #[repr(C)]
    struct DataObjectVtbl {
        // Slot 0..2: IUnknown
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        // Slot 3: GetData
        get_data:
            unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut STGMEDIUM) -> HRESULT,
        // Slot 4: GetDataHere
        get_data_here:
            unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut STGMEDIUM) -> HRESULT,
        // Slot 5: QueryGetData
        query_get_data: unsafe extern "system" fn(*mut c_void, *const FORMATETC) -> HRESULT,
        // Slot 6: GetCanonicalFormatEtc
        get_canonical_format_etc:
            unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut FORMATETC) -> HRESULT,
        // Slot 7: SetData
        set_data: unsafe extern "system" fn(
            *mut c_void,
            *const FORMATETC,
            *mut STGMEDIUM,
            i32,
        ) -> HRESULT,
        // Slot 8: EnumFormatEtc
        enum_format_etc: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HRESULT,
        // Slot 9: DAdvise
        d_advise: unsafe extern "system" fn(
            *mut c_void,
            *const FORMATETC,
            u32,
            *mut c_void,
            *mut u32,
        ) -> HRESULT,
        // Slot 10: DUnadvise
        d_unadvise: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
        // Slot 11: EnumDAdvise
        enum_d_advise: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    }

    #[repr(C)]
    struct DragDataObject {
        vtbl: *const DataObjectVtbl,
        refs: AtomicU32,
        cf_fgd: u16,
        cf_contents: u16,
        staged_paths: Vec<PathBuf>,
        promises: Vec<DragPromiseItem>,
    }

    static DATA_OBJ_VTBL: DataObjectVtbl = DataObjectVtbl {
        query_interface: do_qi,
        add_ref: do_add_ref,
        release: do_release,
        get_data: do_get_data,
        get_data_here: do_get_data_here,
        query_get_data: do_query_get_data,
        get_canonical_format_etc: do_get_canonical_format_etc,
        set_data: do_set_data,
        enum_format_etc: do_enum_format_etc,
        d_advise: do_d_advise,
        d_unadvise: do_d_unadvise,
        enum_d_advise: do_enum_d_advise,
    };

    unsafe extern "system" fn do_qi(
        this: *mut c_void,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT {
        if riid.is_null() || out.is_null() {
            return E_POINTER;
        }
        let id = unsafe { *riid };
        if id == IID_IUNKNOWN || id == IID_IDATA_OBJECT {
            unsafe { *out = this };
            unsafe { do_add_ref(this) };
            S_OK
        } else {
            unsafe { *out = ptr::null_mut() };
            E_NOINTERFACE
        }
    }
    unsafe extern "system" fn do_add_ref(this: *mut c_void) -> u32 {
        unsafe {
            (*this.cast::<DragDataObject>())
                .refs
                .fetch_add(1, Ordering::AcqRel)
                + 1
        }
    }
    unsafe extern "system" fn do_release(this: *mut c_void) -> u32 {
        let prev = unsafe {
            (*this.cast::<DragDataObject>())
                .refs
                .fetch_sub(1, Ordering::AcqRel)
        };
        if prev == 1 {
            unsafe { drop(Box::from_raw(this.cast::<DragDataObject>())) };
        }
        prev - 1
    }

    fn format_supported(obj: &DragDataObject, f: &FORMATETC) -> bool {
        if f.dw_aspect != DVASPECT_CONTENT {
            return false;
        }
        if f.cf_format == CF_HDROP && (f.tymed & TYMED_HGLOBAL) != 0 && !obj.staged_paths.is_empty()
        {
            return true;
        }
        if f.cf_format == obj.cf_fgd
            && obj.cf_fgd != 0
            && (f.tymed & TYMED_HGLOBAL) != 0
            && !obj.promises.is_empty()
        {
            return true;
        }
        if f.cf_format == obj.cf_contents
            && obj.cf_contents != 0
            && (f.tymed & TYMED_ISTREAM) != 0
            && !obj.promises.is_empty()
            && (f.lindex == -1
                || usize::try_from(f.lindex).is_ok_and(|idx| idx < obj.promises.len()))
        {
            return true;
        }
        false
    }

    unsafe extern "system" fn do_get_data(
        this: *mut c_void,
        fmt: *const FORMATETC,
        med: *mut STGMEDIUM,
    ) -> HRESULT {
        if fmt.is_null() || med.is_null() {
            return E_INVALIDARG;
        }
        let obj = unsafe { &*this.cast::<DragDataObject>() };
        let f = unsafe { &*fmt };
        if f.dw_aspect != DVASPECT_CONTENT {
            return DV_E_FORMATETC;
        }
        if f.cf_format == CF_HDROP && (f.tymed & TYMED_HGLOBAL) != 0 && !obj.staged_paths.is_empty()
        {
            let payload = build_cf_hdrop_payload(&obj.staged_paths);
            if let Some(hmem) = unsafe { alloc_hglobal(&payload) } {
                unsafe {
                    *med = STGMEDIUM {
                        tymed: TYMED_HGLOBAL,
                        data: hmem,
                        punk_for_release: ptr::null_mut(),
                    };
                }
                return S_OK;
            }
            return E_FAIL;
        }
        if f.cf_format == obj.cf_fgd
            && obj.cf_fgd != 0
            && (f.tymed & TYMED_HGLOBAL) != 0
            && !obj.promises.is_empty()
        {
            let items: Vec<(&str, u64, Option<i64>, bool)> = obj
                .promises
                .iter()
                .map(|p| {
                    (
                        p.file_name.as_str(),
                        p.uncompressed_size,
                        p.mtime_unix,
                        p.is_dir,
                    )
                })
                .collect();
            let payload = build_file_group_descriptor_w(&items);
            if let Some(hmem) = unsafe { alloc_hglobal(&payload) } {
                unsafe {
                    *med = STGMEDIUM {
                        tymed: TYMED_HGLOBAL,
                        data: hmem,
                        punk_for_release: ptr::null_mut(),
                    };
                }
                return S_OK;
            }
            return E_FAIL;
        }
        if f.cf_format == obj.cf_contents
            && obj.cf_contents != 0
            && (f.tymed & TYMED_ISTREAM) != 0
            && !obj.promises.is_empty()
        {
            let Ok(idx) = usize::try_from(f.lindex) else {
                return DV_E_FORMATETC;
            };
            let Some(promise) = obj.promises.get(idx) else {
                return DV_E_FORMATETC;
            };
            if promise.is_dir {
                let st = unsafe { SHCreateMemStream(ptr::null(), 0) };
                if st.is_null() {
                    return E_FAIL;
                }
                unsafe {
                    *med = STGMEDIUM {
                        tymed: TYMED_ISTREAM,
                        data: st,
                        punk_for_release: ptr::null_mut(),
                    };
                }
                return S_OK;
            }
            if promise.uncompressed_size <= MEM_STREAM_MAX_BYTES
                && let Some(ref read_fn) = promise.read_bytes
            {
                let data = match read_fn() {
                    Ok(bytes) => bytes,
                    Err(_) => return E_FAIL,
                };
                if let Ok(len_u32) = u32::try_from(data.len()) {
                    let st = unsafe { SHCreateMemStream(data.as_ptr(), len_u32) };
                    if st.is_null() {
                        return E_FAIL;
                    }
                    unsafe {
                        *med = STGMEDIUM {
                            tymed: TYMED_ISTREAM,
                            data: st,
                            punk_for_release: ptr::null_mut(),
                        };
                    }
                    return S_OK;
                }
            }
            // Stream larger files (including >4 GiB) from a disk-backed `IStream` so RAM stays bounded.
            let Ok(stage_dir) = super::super::create_drag_session_dir() else {
                return E_FAIL;
            };
            if (promise.fulfill_to_dir)(&stage_dir).is_err() {
                let _ = std::fs::remove_dir_all(&stage_dir);
                return E_FAIL;
            }
            let Some(materialized) = find_materialized_file(&stage_dir, &promise.file_name) else {
                let _ = std::fs::remove_dir_all(&stage_dir);
                return E_FAIL;
            };
            let path_w = utf16_nul(&materialized.to_string_lossy());
            let mut st: *mut c_void = ptr::null_mut();
            let hr = unsafe {
                SHCreateStreamOnFileEx(
                    path_w.as_ptr(),
                    STGM_READ | STGM_SHARE_DENY_WRITE,
                    FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_DELETE_ON_CLOSE,
                    0,
                    ptr::null_mut(),
                    &raw mut st,
                )
            };
            if hr < 0 || st.is_null() {
                let _ = std::fs::remove_dir_all(&stage_dir);
                return E_FAIL;
            }
            unsafe {
                *med = STGMEDIUM {
                    tymed: TYMED_ISTREAM,
                    data: st,
                    punk_for_release: ptr::null_mut(),
                };
            }
            return S_OK;
        }
        DV_E_FORMATETC
    }

    unsafe extern "system" fn do_get_data_here(
        _this: *mut c_void,
        _fmt: *const FORMATETC,
        _med: *mut STGMEDIUM,
    ) -> HRESULT {
        E_NOTIMPL
    }

    unsafe extern "system" fn do_query_get_data(
        this: *mut c_void,
        fmt: *const FORMATETC,
    ) -> HRESULT {
        if fmt.is_null() {
            return E_INVALIDARG;
        }
        let obj = unsafe { &*this.cast::<DragDataObject>() };
        let f = unsafe { &*fmt };
        if format_supported(obj, f) {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }

    unsafe extern "system" fn do_get_canonical_format_etc(
        _this: *mut c_void,
        fmt_in: *const FORMATETC,
        fmt_out: *mut FORMATETC,
    ) -> HRESULT {
        if fmt_in.is_null() || fmt_out.is_null() {
            return E_INVALIDARG;
        }
        unsafe {
            *fmt_out = *fmt_in;
            (*fmt_out).ptd = ptr::null_mut();
        }
        DATA_S_SAMEFORMATETC
    }

    unsafe extern "system" fn do_set_data(
        _this: *mut c_void,
        _fmt: *const FORMATETC,
        _med: *mut STGMEDIUM,
        _f_release: i32,
    ) -> HRESULT {
        E_NOTIMPL
    }

    unsafe extern "system" fn do_enum_format_etc(
        this: *mut c_void,
        dw_direction: u32,
        ppenum: *mut *mut c_void,
    ) -> HRESULT {
        if ppenum.is_null() {
            return E_POINTER;
        }
        if dw_direction != DATADIR_GET {
            unsafe { *ppenum = ptr::null_mut() };
            return E_NOTIMPL;
        }
        let obj = unsafe { &*this.cast::<DragDataObject>() };
        let mut formats = Vec::with_capacity(2);
        if !obj.staged_paths.is_empty() {
            formats.push(FORMATETC {
                cf_format: CF_HDROP,
                ptd: ptr::null_mut(),
                dw_aspect: DVASPECT_CONTENT,
                lindex: -1,
                tymed: TYMED_HGLOBAL,
            });
        } else if !obj.promises.is_empty() && obj.cf_fgd != 0 && obj.cf_contents != 0 {
            formats.push(FORMATETC {
                cf_format: obj.cf_fgd,
                ptd: ptr::null_mut(),
                dw_aspect: DVASPECT_CONTENT,
                lindex: -1,
                tymed: TYMED_HGLOBAL,
            });
            formats.push(FORMATETC {
                cf_format: obj.cf_contents,
                ptd: ptr::null_mut(),
                dw_aspect: DVASPECT_CONTENT,
                lindex: -1,
                tymed: TYMED_ISTREAM,
            });
        }
        let len = u32::try_from(formats.len()).unwrap_or(0);
        unsafe { SHCreateStdEnumFmtEtc(len, formats.as_ptr(), ppenum) }
    }

    unsafe extern "system" fn do_d_advise(
        _this: *mut c_void,
        _fmt: *const FORMATETC,
        _advf: u32,
        _sink: *mut c_void,
        _conn: *mut u32,
    ) -> HRESULT {
        OLE_E_ADVISENOTSUPPORTED
    }

    unsafe extern "system" fn do_d_unadvise(_this: *mut c_void, _conn: u32) -> HRESULT {
        OLE_E_ADVISENOTSUPPORTED
    }

    unsafe extern "system" fn do_enum_d_advise(
        _this: *mut c_void,
        ppenum: *mut *mut c_void,
    ) -> HRESULT {
        if !ppenum.is_null() {
            unsafe { *ppenum = ptr::null_mut() };
        }
        OLE_E_ADVISENOTSUPPORTED
    }

    unsafe fn alloc_hglobal(bytes: &[u8]) -> Option<*mut c_void> {
        let hmem = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes.len()) };
        if hmem.is_null() {
            return None;
        }
        let dst = unsafe { GlobalLock(hmem) };
        if dst.is_null() {
            unsafe { GlobalFree(hmem) };
            return None;
        }
        unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), dst.cast::<u8>(), bytes.len()) };
        unsafe { GlobalUnlock(hmem) };
        Some(hmem)
    }

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn OleInitialize(reserved: *mut c_void) -> HRESULT;
        fn OleUninitialize();
        fn DoDragDrop(
            pdata: *mut c_void,
            psrc: *mut c_void,
            ok_effect: u32,
            peffect: *mut u32,
        ) -> HRESULT;
    }
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHCreateStdEnumFmtEtc(
            cfmt: u32,
            afmt: *const FORMATETC,
            ppenum: *mut *mut c_void,
        ) -> HRESULT;
    }
    #[link(name = "shlwapi")]
    unsafe extern "system" {
        fn SHCreateMemStream(p_init: *const u8, cb_init: u32) -> *mut c_void;
        fn SHCreateStreamOnFileEx(
            psz_file: *const u16,
            grf_mode: u32,
            dw_attributes: u32,
            f_create: i32,
            pstm_template: *mut c_void,
            ppstm: *mut *mut c_void,
        ) -> HRESULT;
    }

    fn find_materialized_file(root: &std::path::Path, file_name: &str) -> Option<PathBuf> {
        let rel = file_name.trim_matches(['/', '\\']);
        if !rel.is_empty() {
            let direct = root.join(rel);
            if direct.is_file() {
                return Some(direct);
            }
            if let Some(base) = rel.rsplit(['/', '\\']).next() {
                let by_base = root.join(base);
                if by_base.is_file() {
                    return Some(by_base);
                }
            }
        }
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_file() {
                    return Some(p);
                }
                if p.is_dir() {
                    stack.push(p);
                }
            }
        }
        None
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn RegisterClipboardFormatW(name: *const u16) -> u16;
        fn GetAsyncKeyState(vkey: i32) -> i16;
        fn ReleaseCapture() -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalAlloc(flags: u32, bytes: usize) -> *mut c_void;
        fn GlobalLock(hmem: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(hmem: *mut c_void) -> i32;
        fn GlobalFree(hmem: *mut c_void) -> *mut c_void;
    }

    fn utf16_nul(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Runs OLE `DoDragDrop` synchronously on the caller's STA UI thread.
    pub fn start_windows_drag_session(
        _mode: DragOutMode,
        staged_paths: Vec<PathBuf>,
        promises: Vec<DragPromiseItem>,
        cancel: CancelToken,
    ) -> Result<bool, CoreError> {
        if staged_paths.is_empty() && promises.is_empty() {
            return Ok(false);
        }
        // SAFETY: Query left mouse button state and release WebView2 capture before entering `DoDragDrop`.
        unsafe {
            if GetAsyncKeyState(VK_LBUTTON) >= 0 {
                return Ok(false);
            }
            let _ = ReleaseCapture();

            let ole_hr = OleInitialize(ptr::null_mut());
            if ole_hr < 0 {
                return Err(CoreError::Io(std::io::Error::other(format!(
                    "OleInitialize failed with HRESULT 0x{ole_hr:08X}"
                ))));
            }
            let need_uninit = ole_hr == S_OK || ole_hr == S_FALSE;

            let fgd_name = utf16_nul("FileGroupDescriptorW");
            let contents_name = utf16_nul("FileContents");
            let cf_fgd = RegisterClipboardFormatW(fgd_name.as_ptr());
            let cf_contents = RegisterClipboardFormatW(contents_name.as_ptr());

            let data_obj = Box::into_raw(Box::new(DragDataObject {
                vtbl: &raw const DATA_OBJ_VTBL,
                refs: AtomicU32::new(1),
                cf_fgd,
                cf_contents,
                staged_paths,
                promises,
            }));
            let drop_src = Box::into_raw(Box::new(DropSource {
                vtbl: &raw const DROP_SOURCE_VTBL,
                refs: AtomicU32::new(1),
                cancel,
            }));
            let mut effect = 0u32;
            let _ = DoDragDrop(
                data_obj.cast::<c_void>(),
                drop_src.cast::<c_void>(),
                DROPEFFECT_COPY,
                &raw mut effect,
            );
            ds_release(drop_src.cast::<c_void>());
            do_release(data_obj.cast::<c_void>());
            if need_uninit {
                OleUninitialize();
            }
        }
        Ok(true)
    }
}

/// Starts a Windows STA COM `DoDragDrop` loop (`IDropSource` + 12-slot `IDataObject` / `SHCreateMemStream`).
///
/// Must be called on the main UI STA thread (via `window.run_on_main_thread`).
#[cfg(target_os = "windows")]
pub fn start_windows_drag_session(
    mode: DragOutMode,
    staged_paths: Vec<PathBuf>,
    promises: Vec<DragPromiseItem>,
    cancel: rsrar_core::CancelToken,
) -> Result<bool, CoreError> {
    windows_drag::start_windows_drag_session(mode, staged_paths, promises, cancel)
}
