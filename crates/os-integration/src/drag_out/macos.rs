//! macOS `NSDraggingSession` + `NSFilePromiseProvider` (`objc2-app-kit`) with self-drop guard.

use std::path::PathBuf;

use rsrar_core::CoreError;

use super::{DragOutMode, DragPromiseItem};

#[allow(unsafe_code)]
mod macos_drag {
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::path::PathBuf;

    use block2::DynBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, ProtocolObject};
    use objc2::{
        AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    };
    use objc2_app_kit::{
        NSApplication, NSDragOperation, NSDraggingContext, NSDraggingItem, NSDraggingSession,
        NSDraggingSource, NSEventType, NSFilePromiseProvider, NSFilePromiseProviderDelegate,
        NSPasteboardType, NSView, NSWorkspace,
    };
    use objc2_foundation::{
        NSArray, NSDictionary, NSError, NSLocalizedDescriptionKey, NSObject, NSObjectProtocol,
        NSOperationQueue, NSPoint, NSRect, NSSize, NSString, NSURL, ns_string,
    };
    use rsrar_core::CoreError;

    use super::{DragOutMode, DragPromiseItem};

    thread_local! {
        // Keep weak-referenced `NSFilePromiseProvider` delegates alive until Finder invokes
        // `filePromiseProvider:writePromiseToURL:completionHandler:` on its operation queue.
        static IN_FLIGHT_DELEGATES: RefCell<Vec<Retained<RsrarPromiseDelegate>>> = const { RefCell::new(Vec::new()) };
    }

    pub struct DragSourceIvars {
        view: Retained<NSView>,
        saved_types: RefCell<Option<Retained<NSArray<NSPasteboardType>>>>,
        // Retain weak-referenced `NSFilePromiseProvider` delegates until drag ends.
        delegates: RefCell<Vec<Retained<RsrarPromiseDelegate>>>,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "RsrarDraggingSource"]
        #[ivars = DragSourceIvars]
        pub struct RsrarDraggingSource;

        unsafe impl NSObjectProtocol for RsrarDraggingSource {}

        unsafe impl NSDraggingSource for RsrarDraggingSource {
            #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
            fn dragging_session_source_operation_mask(
                &self,
                _session: &NSDraggingSession,
                context: NSDraggingContext,
            ) -> NSDragOperation {
                if context == NSDraggingContext::WithinApplication {
                    // Prevent accidental self-drop back into our own WKWebView.
                    NSDragOperation::None
                } else {
                    NSDragOperation::Copy
                }
            }

            #[unsafe(method(draggingSession:endedAtPoint:operation:))]
            fn dragging_session_ended(
                &self,
                _session: &NSDraggingSession,
                _screen_point: NSPoint,
                operation: NSDragOperation,
            ) {
                if let Some(types) = self.ivars().saved_types.borrow_mut().take() {
                    self.ivars().view.registerForDraggedTypes(&types);
                }
                let pending = self
                    .ivars()
                    .delegates
                    .borrow_mut()
                    .drain(..)
                    .collect::<Vec<_>>();
                if operation != NSDragOperation::None && !pending.is_empty() {
                    IN_FLIGHT_DELEGATES.with(|slot| slot.borrow_mut().extend(pending));
                }
            }
        }
    );

    impl RsrarDraggingSource {
        fn new(
            mtm: MainThreadMarker,
            view: Retained<NSView>,
            saved_types: Retained<NSArray<NSPasteboardType>>,
            delegates: Vec<Retained<RsrarPromiseDelegate>>,
        ) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(DragSourceIvars {
                view,
                saved_types: RefCell::new(Some(saved_types)),
                delegates: RefCell::new(delegates),
            });
            // SAFETY: Superclass `NSObject` has a trivial `-init`.
            unsafe { msg_send![super(this), init] }
        }
    }

    pub struct PromiseDelegateIvars {
        item: DragPromiseItem,
        queue: Retained<NSOperationQueue>,
        fulfilled: std::sync::atomic::AtomicBool,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[name = "RsrarPromiseDelegate"]
        #[ivars = PromiseDelegateIvars]
        pub struct RsrarPromiseDelegate;

        unsafe impl NSObjectProtocol for RsrarPromiseDelegate {}

        unsafe impl NSFilePromiseProviderDelegate for RsrarPromiseDelegate {
            #[unsafe(method_id(filePromiseProvider:fileNameForType:))]
            fn file_name_for_type(
                &self,
                _provider: &NSFilePromiseProvider,
                _file_type: &NSString,
            ) -> Retained<NSString> {
                let safe = self
                    .ivars()
                    .item
                    .file_name
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or(&self.ivars().item.file_name);
                NSString::from_str(safe)
            }

            #[unsafe(method(filePromiseProvider:writePromiseToURL:completionHandler:))]
            fn write_promise_to_url(
                &self,
                _provider: &NSFilePromiseProvider,
                url: &NSURL,
                completion_handler: &DynBlock<dyn Fn(*mut NSError)>,
            ) {
                let dest_dir = url
                    .path()
                    .map(|p| PathBuf::from(p.to_string()))
                    .and_then(|p| p.parent().map(PathBuf::from));
                let result = match dest_dir {
                    Some(dir) => (self.ivars().item.fulfill_to_dir)(&dir),
                    None => Err(CoreError::InvalidArgument(
                        "Finder returned empty promise URL".to_owned(),
                    )),
                };
                match result {
                    Ok(()) => completion_handler.call((std::ptr::null_mut(),)),
                    Err(e) => {
                        let msg = NSString::from_str(&e.to_string());
                        // SAFETY: `msg` is an `NSString` which is an Objective-C `AnyObject`.
                        let msg_obj: &AnyObject = unsafe { &*Retained::as_ptr(&msg).cast() };
                        // SAFETY: `NSLocalizedDescriptionKey` is a valid constant key and `msg_obj` is valid.
                        let dict: Retained<NSDictionary<NSString, AnyObject>> = unsafe {
                            NSDictionary::dictionaryWithObject_forKey(
                                msg_obj,
                                ProtocolObject::from_ref(NSLocalizedDescriptionKey),
                            )
                        };
                        // SAFETY: `initWithDomain:code:userInfo:` is safe with valid Cocoa domain and dict.
                        let err = unsafe {
                            NSError::initWithDomain_code_userInfo(
                                NSError::alloc(),
                                ns_string!("dev.rsrar.drag"),
                                1,
                                Some(&dict),
                            )
                        };
                        completion_handler.call((Retained::as_ptr(&err).cast_mut(),));
                    }
                }
                self.ivars()
                    .fulfilled
                    .store(true, std::sync::atomic::Ordering::Release);
            }

            #[unsafe(method_id(operationQueueForFilePromiseProvider:))]
            fn operation_queue(
                &self,
                _provider: &NSFilePromiseProvider,
            ) -> Retained<NSOperationQueue> {
                self.ivars().queue.clone()
            }
        }
    );

    impl RsrarPromiseDelegate {
        fn new(item: DragPromiseItem) -> Retained<Self> {
            let queue = NSOperationQueue::new();
            let this = Self::alloc().set_ivars(PromiseDelegateIvars {
                item,
                queue,
                fulfilled: std::sync::atomic::AtomicBool::new(false),
            });
            // SAFETY: Superclass `NSObject` has a trivial `-init`.
            unsafe { msg_send![super(this), init] }
        }
    }

    pub fn start_macos_drag_session(
        ns_view_ptr: *mut c_void,
        mode: DragOutMode,
        staged_paths: &[PathBuf],
        promises: Vec<DragPromiseItem>,
    ) -> Result<bool, CoreError> {
        if ns_view_ptr.is_null() {
            return Ok(false);
        }
        let Some(mtm) = MainThreadMarker::new() else {
            return Err(CoreError::InvalidArgument(
                "macOS NSDraggingSession must start on the main thread".to_owned(),
            ));
        };
        let app = NSApplication::sharedApplication(mtm);
        let Some(event) = app.currentEvent() else {
            // Headless or synthetic call without an active mouse event.
            return Ok(false);
        };
        let ev_type = event.r#type();
        if !matches!(
            ev_type,
            NSEventType::LeftMouseDown
                | NSEventType::LeftMouseDragged
                | NSEventType::OtherMouseDragged
        ) {
            return Ok(false);
        }

        // SAFETY: Caller passes the live `NSView *` owned by the Tauri WebView window.
        let view = unsafe {
            let ptr = ns_view_ptr.cast::<NSView>();
            Retained::retain(ptr)
        }
        .ok_or_else(|| CoreError::InvalidArgument("failed to retain NSView".to_owned()))?;

        let pt = view.convertPoint_fromView(event.locationInWindow(), None);
        let frame = NSRect::new(
            NSPoint::new(pt.x - 16.0, pt.y - 16.0),
            NSSize::new(32.0, 32.0),
        );
        let ws = NSWorkspace::sharedWorkspace();
        let mut drag_items: Vec<Retained<NSDraggingItem>> = Vec::new();
        let mut delegates: Vec<Retained<RsrarPromiseDelegate>> = Vec::new();

        match mode {
            DragOutMode::FastStaging => {
                for path in staged_paths {
                    let ns_path = NSString::from_str(&path.to_string_lossy());
                    let url = NSURL::fileURLWithPath(&ns_path);
                    let item = NSDraggingItem::initWithPasteboardWriter(
                        NSDraggingItem::alloc(),
                        ProtocolObject::from_ref(&*url),
                    );
                    let icon = ws.iconForFile(&ns_path);
                    // SAFETY: `NSImage` is a valid Objective-C `AnyObject` accepted by `setDraggingFrame:contents:`.
                    unsafe {
                        let icon_obj: &AnyObject = &*Retained::as_ptr(&icon).cast();
                        item.setDraggingFrame_contents(frame, Some(icon_obj));
                    }
                    drag_items.push(item);
                }
            }
            DragOutMode::LazyStream => {
                for promise in promises {
                    let ext = if promise.is_dir {
                        String::new()
                    } else {
                        promise
                            .file_name
                            .rsplit('.')
                            .next()
                            .unwrap_or("")
                            .to_owned()
                    };
                    let delegate = RsrarPromiseDelegate::new(promise);
                    let provider = NSFilePromiseProvider::initWithFileType_delegate(
                        NSFilePromiseProvider::alloc(),
                        ns_string!("public.data"),
                        ProtocolObject::from_ref(&*delegate),
                    );
                    let item = NSDraggingItem::initWithPasteboardWriter(
                        NSDraggingItem::alloc(),
                        ProtocolObject::from_ref(&*provider),
                    );
                    let ns_ext = NSString::from_str(&ext);
                    #[allow(deprecated)]
                    let icon = ws.iconForFileType(&ns_ext);
                    // SAFETY: `NSImage` is a valid Objective-C `AnyObject` accepted by `setDraggingFrame:contents:`.
                    unsafe {
                        let icon_obj: &AnyObject = &*Retained::as_ptr(&icon).cast();
                        item.setDraggingFrame_contents(frame, Some(icon_obj));
                    }
                    drag_items.push(item);
                    delegates.push(delegate);
                }
            }
        }

        if drag_items.is_empty() {
            return Ok(false);
        }

        let refs: Vec<&NSDraggingItem> = drag_items.iter().map(Retained::as_ref).collect();
        let items_array = NSArray::from_slice(&refs);
        let saved_types = view.registeredDraggedTypes();
        view.unregisterDraggedTypes();

        // Prune previously fulfilled lazy-promise delegates on the main thread.
        IN_FLIGHT_DELEGATES.with(|slot| {
            slot.borrow_mut().retain(|d| {
                !d.ivars()
                    .fulfilled
                    .load(std::sync::atomic::Ordering::Acquire)
            });
        });

        let source = RsrarDraggingSource::new(mtm, view.clone(), saved_types, delegates);
        let _session = view.beginDraggingSessionWithItems_event_source(
            &items_array,
            &event,
            ProtocolObject::from_ref(&*source),
        );
        Ok(true)
    }
}

/// Starts a native macOS `NSDraggingSession` (`FastStaging` URLs or `LazyStream` promises).
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub fn start_macos_drag_session(
    ns_view_ptr: *mut std::ffi::c_void,
    mode: DragOutMode,
    staged_paths: &[PathBuf],
    promises: Vec<DragPromiseItem>,
) -> Result<bool, CoreError> {
    macos_drag::start_macos_drag_session(ns_view_ptr, mode, staged_paths, promises)
}
