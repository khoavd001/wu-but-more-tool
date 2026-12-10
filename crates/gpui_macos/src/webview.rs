#[allow(unsafe_op_in_unsafe_fn)]
use std::{ffi::c_void, path::PathBuf, ptr, sync::Once};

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

static STARTED: Once = Once::new();
static BUTTON_CLASS: Once = Once::new();
static HOST_KEY: u8 = 0;
static WEB_KEY: u8 = 0;
static LOADED_KEY: u8 = 0;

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
        let mut decl = objc::declare::ClassDecl::new("WuWebHideButton", class!(NSButton)).unwrap();
        decl.add_method(
            sel!(hideClicked:),
            hide_clicked as extern "C" fn(&Object, Sel, id),
        );
        decl.register();
    });
    class!(WuWebHideButton)
}

extern "C" fn hide_clicked(_this: &Object, _sel: Sel, _sender: id) {
    let path = page_file();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, "hide");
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
        let host = host_for(window, content);
        if hidden {
            let _: () = msg_send![host, removeFromSuperview];
            continue;
        }
        let _: () = msg_send![content, addSubview: host];
        place(host, content);
        layout(host);
        load(host, &page);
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

unsafe fn host_for(window: id, content: id) -> id {
    let existing = objc_getAssociatedObject(window, &HOST_KEY as *const u8 as *const c_void);
    if !existing.is_null() {
        return existing;
    }
    let bounds: NSRect = msg_send![content, bounds];
    let host: id = msg_send![class!(NSView), alloc];
    let host: id = msg_send![host, initWithFrame: bounds];
    let _: () = msg_send![host, setWantsLayer: objc::runtime::YES];

    let config: id = msg_send![class!(WKWebViewConfiguration), new];
    let web: id = msg_send![class!(WKWebView), alloc];
    let web: id = msg_send![web, initWithFrame: NSRect::new(NSPoint::new(0., 0.), bounds.size) configuration: config];
    let _: () = msg_send![host, addSubview: web];

    let label: id = msg_send![class!(NSTextField), labelWithString: ns_string("WebView")];
    let _: () = msg_send![host, addSubview: label];

    let button: id = msg_send![button_class(), alloc];
    let button: id =
        msg_send![button, initWithFrame: NSRect::new(NSPoint::new(0., 0.), NSSize::new(56., 22.))];
    let _: () = msg_send![button, setTitle: ns_string("Hide")];
    let _: () = msg_send![button, setTarget: button];
    let _: () = msg_send![button, setAction: sel!(hideClicked:)];
    let _: () = msg_send![host, addSubview: button];

    objc_setAssociatedObject(
        host,
        &WEB_KEY as *const u8 as *const c_void,
        web,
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
    let mut width = bounds.size.width * 0.62;
    if width < 720. {
        width = (bounds.size.width * 0.8).min(720.);
    }
    let frame = NSRect::new(
        NSPoint::new(bounds.size.width - width, 0.),
        NSSize::new(width, bounds.size.height),
    );
    let _: () = msg_send![host, setFrame: frame];
}

unsafe fn layout(host: id) {
    let bounds: NSRect = msg_send![host, bounds];
    let web = objc_getAssociatedObject(host, &WEB_KEY as *const u8 as *const c_void);
    let bar = 28_f64;
    let _: () = msg_send![web, setFrame: NSRect::new(
        NSPoint::new(0., 0.),
        NSSize::new(bounds.size.width, (bounds.size.height - bar).max(0.)),
    )];
    let subviews: id = msg_send![host, subviews];
    let count: usize = msg_send![subviews, count];
    for index in 0..count {
        let view: id = msg_send![subviews, objectAtIndex: index];
        let is_label: BOOL = msg_send![view, isKindOfClass: class!(NSTextField)];
        let is_button: BOOL = msg_send![view, isKindOfClass: class!(NSButton)];
        if is_label == objc::runtime::YES {
            let _: () = msg_send![view, setFrame: NSRect::new(
                NSPoint::new(10., bounds.size.height - 22.),
                NSSize::new(160., 18.),
            )];
        } else if is_button == objc::runtime::YES {
            let _: () = msg_send![view, setFrame: NSRect::new(
                NSPoint::new((bounds.size.width - 64.).max(0.), bounds.size.height - 26.),
                NSSize::new(56., 22.),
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
