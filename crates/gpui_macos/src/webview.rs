#![allow(unsafe_op_in_unsafe_fn)]
use std::{ffi::c_void, path::PathBuf, ptr, sync::Mutex, sync::Once};

use cocoa::{
    appkit::{NSApplication, NSWindowStyleMask},
    base::{id, nil},
    foundation::{NSPoint, NSRect, NSSize},
};
use objc::{
    class, msg_send,
    runtime::{BOOL, Class, Object, Sel},
    sel, sel_impl,
};

use crate::ns_string;

const PAGE_FILE: &str = ".config/wu/webview.url";
const ASSOCIATION_RETAIN: usize = 1;
const HEADER_HEIGHT: f64 = 36.;
const GRIP_WIDTH: f64 = 8.;
const MIN_WIDTH: f64 = 360.;

static STARTED: Once = Once::new();
static BUTTON_CLASS: Once = Once::new();
static GRIP_CLASS: Once = Once::new();
static HOST_KEY: u8 = 0;
static WEB_KEY: u8 = 0;
static LOADED_KEY: u8 = 0;
static HEADER_KEY: u8 = 0;
static GRIP_KEY: u8 = 0;
static PANEL_WIDTH: Mutex<Option<f64>> = Mutex::new(None);
static DRAG_START: Mutex<Option<(f64, f64)>> = Mutex::new(None);

#[link(name = "WebKit", kind = "framework")]
unsafe extern "C" {
    #[link_name = "OBJC_CLASS_$_WKWebView"]
    static WKWEBVIEW_CLASS: u8;
}

unsafe extern "C" {
    fn objc_getAssociatedObject(object: *mut Object, key: *const c_void) -> *mut Object;
    fn objc_setAssociatedObject(
        object: *mut Object,
        key: *const c_void,
        value: *mut Object,
        policy: usize,
    );
}

pub fn start() {
    STARTED.call_once(|| unsafe {
        let _ = ptr::read_volatile(&WKWEBVIEW_CLASS);
        let block = block::ConcreteBlock::new(|_timer: id| tick());
        let block = block.copy();
        let _: id = msg_send![
            class!(NSTimer),
            scheduledTimerWithTimeInterval: 0.4_f64
            repeats: objc::runtime::YES
            block: &*block
        ];
        std::mem::forget(block);
    });
}

fn page_file() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    PathBuf::from(home).join(PAGE_FILE)
}

fn read_page() -> String {
    std::fs::read_to_string(page_file())
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn button_class() -> *const Class {
    BUTTON_CLASS.call_once(|| unsafe {
        let mut decl = objc::declare::ClassDecl::new("WuWebCloseButton", class!(NSButton)).unwrap();
        decl.add_method(
            sel!(closeClicked:),
            close_clicked as extern "C" fn(&Object, Sel, id),
        );
        decl.register();
    });
    class!(WuWebCloseButton)
}

fn grip_class() -> *const Class {
    GRIP_CLASS.call_once(|| unsafe {
        let mut decl = objc::declare::ClassDecl::new("WuWebResizeGrip", class!(NSView)).unwrap();
        decl.add_method(
            sel!(mouseDown:),
            resize_mouse_down as extern "C" fn(&Object, Sel, id),
        );
        decl.add_method(
            sel!(mouseDragged:),
            resize_mouse_dragged as extern "C" fn(&Object, Sel, id),
        );
        decl.add_method(
            sel!(mouseUp:),
            resize_mouse_up as extern "C" fn(&Object, Sel, id),
        );
        decl.add_method(
            sel!(resetCursorRects),
            reset_grip_cursor as extern "C" fn(&Object, Sel),
        );
        decl.register();
    });
    class!(WuWebResizeGrip)
}

extern "C" fn close_clicked(_this: &Object, _sel: Sel, _sender: id) {
    let path = page_file();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, "hide");
}

extern "C" fn resize_mouse_down(this: &Object, _sel: Sel, event: id) {
    unsafe {
        let location: NSPoint = msg_send![event, locationInWindow];
        let host: id = msg_send![this, superview];
        let bounds: NSRect = msg_send![host, bounds];
        *DRAG_START.lock().unwrap() = Some((location.x, bounds.size.width));
        let cursor: id = msg_send![class!(NSCursor), resizeLeftRightCursor];
        let _: () = msg_send![cursor, push];
    }
}

extern "C" fn resize_mouse_dragged(this: &Object, _sel: Sel, event: id) {
    unsafe {
        let Some((start_x, start_width)) = *DRAG_START.lock().unwrap() else {
            return;
        };
        let location: NSPoint = msg_send![event, locationInWindow];
        let window: id = msg_send![this, window];
        if window.is_null() {
            return;
        }
        let content: id = msg_send![window, contentView];
        let content_bounds: NSRect = msg_send![content, bounds];
        let max_width = (content_bounds.size.width - 120.).max(MIN_WIDTH);
        let width = (start_width + (start_x - location.x)).clamp(MIN_WIDTH, max_width);
        *PANEL_WIDTH.lock().unwrap() = Some(width);
        let host: id = msg_send![this, superview];
        place(host, content);
        layout(host);
    }
}

extern "C" fn resize_mouse_up(_this: &Object, _sel: Sel, _event: id) {
    unsafe {
        if DRAG_START.lock().unwrap().take().is_some() {
            let _: () = msg_send![class!(NSCursor), pop];
        }
    }
}

extern "C" fn reset_grip_cursor(this: &Object, _sel: Sel) {
    unsafe {
        let bounds: NSRect = msg_send![this, bounds];
        let cursor: id = msg_send![class!(NSCursor), resizeLeftRightCursor];
        let _: () = msg_send![this, addCursorRect: bounds cursor: cursor];
    }
}

unsafe fn existing_host(window: id) -> id {
    objc_getAssociatedObject(window, &HOST_KEY as *const u8 as *const c_void)
}

unsafe fn responder_is_in(responder: id, host: id) -> bool {
    if responder.is_null() || host.is_null() {
        return false;
    }
    let inside: BOOL = msg_send![responder, isDescendantOf: host];
    inside == objc::runtime::YES
}

unsafe fn restore_editor_focus(window: id, content: id) {
    let Some(class) = objc::runtime::Class::get("GPUIView") else {
        return;
    };
    let subviews: id = msg_send![content, subviews];
    let count: usize = msg_send![subviews, count];
    for index in 0..count {
        let view: id = msg_send![subviews, objectAtIndex: index];
        let is_editor: BOOL = msg_send![view, isKindOfClass: class];
        if is_editor == objc::runtime::YES {
            let _: BOOL = msg_send![window, makeFirstResponder: view];
            return;
        }
    }
}

unsafe fn tick() {
    let page = read_page();
    let hidden = page.is_empty() || page == "hide";
    let app = NSApplication::sharedApplication(nil);
    let windows: id = msg_send![app, windows];
    let count: usize = msg_send![windows, count];
    for index in 0..count {
        let window: id = msg_send![windows, objectAtIndex: index];
        if !is_document_window(window) {
            continue;
        }
        let content: id = msg_send![window, contentView];
        let host = existing_host(window);
        if hidden {
            if host.is_null() {
                continue;
            }
            let superview: id = msg_send![host, superview];
            if superview.is_null() {
                continue;
            }
            let responder: id = msg_send![window, firstResponder];
            let stolen = responder_is_in(responder, host);
            let _: () = msg_send![host, removeFromSuperview];
            if stolen || responder.is_null() {
                restore_editor_focus(window, content);
            }
            continue;
        }
        let host = if host.is_null() {
            host_for(window, content)
        } else {
            host
        };
        let superview: id = msg_send![host, superview];
        if superview.is_null() {
            let _: () = msg_send![content, addSubview: host];
            place(host, content);
            layout(host);
            load(host, &page);
            restore_editor_focus(window, content);
        } else {
            load(host, &page);
        }
    }
}

unsafe fn is_document_window(window: id) -> bool {
    let is_panel: BOOL = msg_send![window, isKindOfClass: class!(NSPanel)];
    if is_panel == objc::runtime::YES {
        return false;
    }
    let mask: NSWindowStyleMask = msg_send![window, styleMask];
    if !mask.contains(NSWindowStyleMask::NSTitledWindowMask) {
        return false;
    }
    let content: id = msg_send![window, contentView];
    let bounds: NSRect = msg_send![content, bounds];
    bounds.size.width > 700. && bounds.size.height > 400.
}

unsafe fn solid_color(red: f64, green: f64, blue: f64) -> id {
    msg_send![
        class!(NSColor),
        colorWithSRGBRed: red
        green: green
        blue: blue
        alpha: 1.0_f64
    ]
}

unsafe fn paint_view(view: id, red: f64, green: f64, blue: f64) {
    let _: () = msg_send![view, setWantsLayer: objc::runtime::YES];
    let color = solid_color(red, green, blue);
    let cg: id = msg_send![color, CGColor];
    let layer: id = msg_send![view, layer];
    let _: () = msg_send![layer, setBackgroundColor: cg];
}

unsafe fn host_for(window: id, content: id) -> id {
    let existing = objc_getAssociatedObject(window, &HOST_KEY as *const u8 as *const c_void);
    if !existing.is_null() {
        return existing;
    }
    let bounds: NSRect = msg_send![content, bounds];
    let host: id = msg_send![class!(NSView), alloc];
    let host: id = msg_send![host, initWithFrame: bounds];
    paint_view(host, 0.11, 0.11, 0.12);

    let header: id = msg_send![class!(NSView), alloc];
    let header: id = msg_send![header, initWithFrame: NSRect::new(NSPoint::new(0., 0.), NSSize::new(10., HEADER_HEIGHT))];
    paint_view(header, 0.16, 0.16, 0.17);
    let _: () = msg_send![host, addSubview: header];

    let config: id = msg_send![class!(WKWebViewConfiguration), new];
    let web: id = msg_send![class!(WKWebView), alloc];
    let web: id = msg_send![web, initWithFrame: NSRect::new(NSPoint::new(0., 0.), bounds.size) configuration: config];
    let _: () = msg_send![host, addSubview: web];

    let grip: id = msg_send![grip_class(), alloc];
    let grip: id = msg_send![grip, initWithFrame: NSRect::new(NSPoint::new(0., 0.), NSSize::new(GRIP_WIDTH, 10.))];
    paint_view(grip, 0.28, 0.28, 0.30);
    let _: () = msg_send![host, addSubview: grip];

    let label: id = msg_send![class!(NSTextField), labelWithString: ns_string("DevTools")];
    let _: () = msg_send![label, setTextColor: solid_color(0.86, 0.86, 0.88)];
    let _: () = msg_send![host, addSubview: label];

    let button: id = msg_send![button_class(), alloc];
    let button: id =
        msg_send![button, initWithFrame: NSRect::new(NSPoint::new(0., 0.), NSSize::new(28., 28.))];
    let image: id = msg_send![
        class!(NSImage),
        imageWithSystemSymbolName: ns_string("xmark")
        accessibilityDescription: ns_string("Close")
    ];
    if image.is_null() {
        let _: () = msg_send![button, setTitle: ns_string("×")];
    } else {
        let _: () = msg_send![button, setImage: image];
        let _: () = msg_send![button, setImagePosition: 1_usize];
        let _: () = msg_send![button, setBordered: objc::runtime::NO];
    }
    let _: () = msg_send![button, setContentTintColor: solid_color(0.86, 0.86, 0.88)];
    let _: () = msg_send![button, setToolTip: ns_string("Close")];
    let _: () = msg_send![button, setTarget: button];
    let _: () = msg_send![button, setAction: sel!(closeClicked:)];
    let _: () = msg_send![host, addSubview: button];

    objc_setAssociatedObject(
        host,
        &WEB_KEY as *const u8 as *const c_void,
        web,
        ASSOCIATION_RETAIN,
    );
    objc_setAssociatedObject(
        host,
        &HEADER_KEY as *const u8 as *const c_void,
        header,
        ASSOCIATION_RETAIN,
    );
    objc_setAssociatedObject(
        host,
        &GRIP_KEY as *const u8 as *const c_void,
        grip,
        ASSOCIATION_RETAIN,
    );
    objc_setAssociatedObject(
        window,
        &HOST_KEY as *const u8 as *const c_void,
        host,
        ASSOCIATION_RETAIN,
    );
    let _: () = msg_send![config, release];
    host
}

unsafe fn place(host: id, content: id) {
    let bounds: NSRect = msg_send![content, bounds];
    let max_width = (bounds.size.width - 120.).max(MIN_WIDTH);
    let preferred = PANEL_WIDTH
        .lock()
        .unwrap()
        .unwrap_or(bounds.size.width * 0.62);
    let width = preferred.clamp(MIN_WIDTH, max_width);
    let frame = NSRect::new(
        NSPoint::new(bounds.size.width - width, 0.),
        NSSize::new(width, bounds.size.height),
    );
    let _: () = msg_send![host, setFrame: frame];
}

unsafe fn layout(host: id) {
    let bounds: NSRect = msg_send![host, bounds];
    let header = objc_getAssociatedObject(host, &HEADER_KEY as *const u8 as *const c_void);
    let web = objc_getAssociatedObject(host, &WEB_KEY as *const u8 as *const c_void);
    let grip = objc_getAssociatedObject(host, &GRIP_KEY as *const u8 as *const c_void);
    let content_height = (bounds.size.height - HEADER_HEIGHT).max(0.);
    let _: () = msg_send![header, setFrame: NSRect::new(
        NSPoint::new(0., content_height),
        NSSize::new(bounds.size.width, HEADER_HEIGHT),
    )];
    let _: () = msg_send![web, setFrame: NSRect::new(
        NSPoint::new(GRIP_WIDTH, 0.),
        NSSize::new((bounds.size.width - GRIP_WIDTH).max(0.), content_height),
    )];
    let _: () = msg_send![grip, setFrame: NSRect::new(
        NSPoint::new(0., 0.),
        NSSize::new(GRIP_WIDTH, bounds.size.height),
    )];
    let subviews: id = msg_send![host, subviews];
    let count: usize = msg_send![subviews, count];
    for index in 0..count {
        let view: id = msg_send![subviews, objectAtIndex: index];
        let is_label: BOOL = msg_send![view, isKindOfClass: class!(NSTextField)];
        let is_button: BOOL = msg_send![view, isKindOfClass: class!(NSButton)];
        if is_label == objc::runtime::YES {
            let _: () = msg_send![view, setFrame: NSRect::new(
                NSPoint::new(16., bounds.size.height - 24.),
                NSSize::new((bounds.size.width - 56.).max(40.), 18.),
            )];
        } else if is_button == objc::runtime::YES {
            let _: () = msg_send![view, setFrame: NSRect::new(
                NSPoint::new((bounds.size.width - 34.).max(0.), bounds.size.height - 32.),
                NSSize::new(28., 28.),
            )];
        }
    }
}

unsafe fn load(host: id, page: &str) {
    let previous = objc_getAssociatedObject(host, &LOADED_KEY as *const u8 as *const c_void);
    let same = if previous.is_null() {
        false
    } else {
        let bytes: *const i8 = msg_send![previous, UTF8String];
        !bytes.is_null() && std::ffi::CStr::from_ptr(bytes).to_string_lossy() == page
    };
    if same {
        return;
    }
    let stored = ns_string(page);
    objc_setAssociatedObject(
        host,
        &LOADED_KEY as *const u8 as *const c_void,
        stored,
        ASSOCIATION_RETAIN,
    );
    let url: id = msg_send![class!(NSURL), URLWithString: ns_string(page)];
    if url.is_null() {
        return;
    }
    let request: id = msg_send![class!(NSURLRequest), requestWithURL: url];
    let web = objc_getAssociatedObject(host, &WEB_KEY as *const u8 as *const c_void);
    let _: () = msg_send![web, loadRequest: request];
}
