//! Windows STA COM `IDropSource` + `IStream` + `IDataObject` + `SHDoDragDrop`.

use std::path::PathBuf;

use rsrar_core::CoreError;

use super::{DragOutMode, DragPromiseItem};

#[allow(
    unsafe_code,
    clippy::undocumented_unsafe_blocks,
    clippy::upper_case_acronyms,
    clippy::collapsible_if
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
    const E_NOINTERFACE: HRESULT = -2_147_467_262_i32;
    const E_FAIL: HRESULT = -2_147_467_259_i32;
    const DV_E_FORMATETC: HRESULT = -2_147_221_404_i32;
    const DRAGDROP_S_DROP: HRESULT = 0x0004_0100;
    const DRAGDROP_S_CANCEL: HRESULT = 0x0004_0101;
    const DRAGDROP_S_USEDEFAULTCURSORS: HRESULT = 0x0004_0102;
    const DROPEFFECT_COPY: u32 = 1;
    const MK_LBUTTON: u32 = 1;
    const TYMED_HGLOBAL: u32 = 1;
    const TYMED_ISTREAM: u32 = 4;
    const CF_HDROP: u16 = 15;
    const GMEM_MOVEABLE: u32 = 0x0002;
    const GMEM_ZEROINIT: u32 = 0x0040;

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
    const IID_ISTREAM: GUID = GUID {
        data1: 0x0000_000C,
        data2: 0,
        data3: 0,
        data4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46],
    };

    #[repr(C)]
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

    #[repr(C)]
    struct StreamVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        read: unsafe extern "system" fn(*mut c_void, *mut c_void, u32, *mut u32) -> HRESULT,
        write: unsafe extern "system" fn(*mut c_void, *const c_void, u32, *mut u32) -> HRESULT,
    }

    #[repr(C)]
    struct MemoryStream {
        vtbl: *const StreamVtbl,
        refs: AtomicU32,
        data: Vec<u8>,
        pos: usize,
    }

    static STREAM_VTBL: StreamVtbl = StreamVtbl {
        query_interface: st_qi,
        add_ref: st_add_ref,
        release: st_release,
        read: st_read,
        write: st_write,
    };

    unsafe extern "system" fn st_qi(
        this: *mut c_void,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT {
        let id = unsafe { *riid };
        if id == IID_IUNKNOWN || id == IID_ISTREAM {
            unsafe { *out = this };
            unsafe { st_add_ref(this) };
            S_OK
        } else {
            unsafe { *out = ptr::null_mut() };
            E_NOINTERFACE
        }
    }
    unsafe extern "system" fn st_add_ref(this: *mut c_void) -> u32 {
        unsafe {
            (*this.cast::<MemoryStream>())
                .refs
                .fetch_add(1, Ordering::AcqRel)
                + 1
        }
    }
    unsafe extern "system" fn st_release(this: *mut c_void) -> u32 {
        let prev = unsafe {
            (*this.cast::<MemoryStream>())
                .refs
                .fetch_sub(1, Ordering::AcqRel)
        };
        if prev == 1 {
            unsafe { drop(Box::from_raw(this.cast::<MemoryStream>())) };
        }
        prev - 1
    }
    unsafe extern "system" fn st_read(
        this: *mut c_void,
        pv: *mut c_void,
        cb: u32,
        pcb_read: *mut u32,
    ) -> HRESULT {
        let st = unsafe { &mut *this.cast::<MemoryStream>() };
        let avail = st.data.len().saturating_sub(st.pos);
        let take = avail.min(cb as usize);
        if take > 0 && !pv.is_null() {
            let src = st.data.get(st.pos..st.pos + take).unwrap_or(&[]);
            unsafe { ptr::copy_nonoverlapping(src.as_ptr(), pv.cast::<u8>(), take) };
            st.pos += take;
        }
        if !pcb_read.is_null() {
            unsafe { *pcb_read = u32::try_from(take).unwrap_or(0) };
        }
        if take < cb as usize { S_FALSE } else { S_OK }
    }
    unsafe extern "system" fn st_write(
        _this: *mut c_void,
        _pv: *const c_void,
        _cb: u32,
        _pcb: *mut u32,
    ) -> HRESULT {
        E_FAIL
    }

    #[repr(C)]
    struct DataObjectVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        get_data:
            unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut STGMEDIUM) -> HRESULT,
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
    };

    unsafe extern "system" fn do_qi(
        this: *mut c_void,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT {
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
    unsafe extern "system" fn do_get_data(
        this: *mut c_void,
        fmt: *const FORMATETC,
        med: *mut STGMEDIUM,
    ) -> HRESULT {
        let obj = unsafe { &*this.cast::<DragDataObject>() };
        let f = unsafe { &*fmt };
        if f.cf_format == CF_HDROP && (f.tymed & TYMED_HGLOBAL) != 0 {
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
        if f.cf_format == obj.cf_fgd && (f.tymed & TYMED_HGLOBAL) != 0 {
            let items: Vec<(&str, u64, Option<i64>)> = obj
                .promises
                .iter()
                .map(|p| (p.file_name.as_str(), p.uncompressed_size, p.mtime_unix))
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
        if f.cf_format == obj.cf_contents && (f.tymed & TYMED_ISTREAM) != 0 {
            let idx = usize::try_from(f.lindex.max(0)).unwrap_or(0);
            if let Some(promise) = obj.promises.get(idx) {
                let mut data = Vec::new();
                if let Ok(td) = tempfile::tempdir() {
                    if (promise.fulfill_to_dir)(td.path()).is_ok() {
                        let target = td.path().join(&promise.file_name);
                        if let Ok(mut file) = std::fs::File::open(target) {
                            let _ = file.read_to_end(&mut data);
                        }
                    }
                }
                let st = Box::into_raw(Box::new(MemoryStream {
                    vtbl: &raw const STREAM_VTBL,
                    refs: AtomicU32::new(1),
                    data,
                    pos: 0,
                }));
                unsafe {
                    *med = STGMEDIUM {
                        tymed: TYMED_ISTREAM,
                        data: st.cast::<c_void>(),
                        punk_for_release: ptr::null_mut(),
                    };
                }
                return S_OK;
            }
        }
        DV_E_FORMATETC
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
    }
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHDoDragDrop(
            hwnd: *mut c_void,
            pdata: *mut c_void,
            psrc: *mut c_void,
            ok_effect: u32,
            peffect: *mut u32,
        ) -> HRESULT;
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn RegisterClipboardFormatW(name: *const u16) -> u16;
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

    pub fn start_windows_drag_session(
        _mode: DragOutMode,
        staged_paths: Vec<PathBuf>,
        promises: Vec<DragPromiseItem>,
        cancel: CancelToken,
    ) -> Result<bool, CoreError> {
        std::thread::Builder::new()
            .name("rsrar-ole-drag".to_owned())
            .spawn(move || {
                // SAFETY: Dedicated STA thread initializes and balances OLE.
                unsafe {
                    if OleInitialize(ptr::null_mut()) < 0 {
                        return;
                    }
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
                    let _ = SHDoDragDrop(
                        ptr::null_mut(),
                        data_obj.cast::<c_void>(),
                        drop_src.cast::<c_void>(),
                        DROPEFFECT_COPY,
                        &raw mut effect,
                    );
                    ds_release(drop_src.cast::<c_void>());
                    do_release(data_obj.cast::<c_void>());
                    OleUninitialize();
                }
            })
            .map_err(CoreError::Io)?;
        Ok(true)
    }
}

/// Starts a Windows STA COM `SHDoDragDrop` loop (`IDropSource` + `IDataObject` / `IStream`).
#[cfg(target_os = "windows")]
pub fn start_windows_drag_session(
    mode: DragOutMode,
    staged_paths: Vec<PathBuf>,
    promises: Vec<DragPromiseItem>,
    cancel: rsrar_core::CancelToken,
) -> Result<bool, CoreError> {
    windows_drag::start_windows_drag_session(mode, staged_paths, promises, cancel)
}
