//! Deliver Finder Open Documents events through the ordinary file-open path.
use iced::futures::{Stream, StreamExt, channel::mpsc, stream};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel};
use objc2_app_kit::NSApplicationWillFinishLaunchingNotification;
use objc2_foundation::{
    NSAppleEventDescriptor, NSAppleEventManager, NSNotification, NSNotificationCenter, NSObject,
};
use std::{
    ffi::CStr,
    os::unix::ffi::OsStrExt,
    path::PathBuf,
    ptr::NonNull,
    sync::{LazyLock, Mutex},
};

type OpenChannel = (
    mpsc::UnboundedSender<PathBuf>,
    Mutex<Option<mpsc::UnboundedReceiver<PathBuf>>>,
);
static OPEN_FILES: LazyLock<OpenChannel> = LazyLock::new(|| {
    let (sender, receiver) = mpsc::unbounded();
    (sender, Mutex::new(Some(receiver)))
});

pub(crate) fn incoming() -> impl Stream<Item = PathBuf> {
    stream::iter(OPEN_FILES.1.lock().unwrap().take()).flatten()
}

fn file_paths(list: &NSAppleEventDescriptor) -> impl Iterator<Item = PathBuf> + '_ {
    (1..=list.numberOfItems()).filter_map(|index| {
        let url = list.descriptorAtIndex(index)?.fileURLValue()?;
        let mut buffer = [0_u8; libc::PATH_MAX as usize];
        let capacity = buffer.len();
        let destination = NonNull::from(&mut buffer[0]).cast();
        // Foundation writes at most capacity bytes, including the terminator.
        if !unsafe { url.getFileSystemRepresentation_maxLength(destination, capacity) } {
            return None;
        }
        let path = CStr::from_bytes_until_nul(&buffer).ok()?;
        if path.to_bytes().is_empty() {
            return None;
        }
        Some(std::ffi::OsStr::from_bytes(path.to_bytes()).into())
    })
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WxeleOpenDocumentsHandler"]
    pub struct OpenDocumentsHandler;

    impl OpenDocumentsHandler {
        #[unsafe(method(wxeleWillFinishLaunching:))]
        fn will_finish_launching(&self, _notification: &NSNotification) {
            let manager = NSAppleEventManager::sharedAppleEventManager();
            // The class and event ID are the four-character Apple Event codes.
            let _: () = unsafe { msg_send![&*manager,
                setEventHandler: self,
                andSelector: sel!(wxeleOpenDocuments:reply:),
                forEventClass: u32::from_be_bytes(*b"aevt"),
                andEventID: u32::from_be_bytes(*b"odoc"),
            ] };
        }

        #[unsafe(method(wxeleOpenDocuments:reply:))]
        fn open_documents(&self, event: &NSAppleEventDescriptor, _reply: Option<&NSAppleEventDescriptor>) {
            let list: Option<Retained<NSAppleEventDescriptor>> = unsafe {
                msg_send![event, descriptorForKeyword: u32::from_be_bytes(*b"----")]
            };
            let Some(list) = list else { return };
            for path in file_paths(&list) {
                let _ = OPEN_FILES.0.unbounded_send(path);
            }
        }
    }
);

pub fn install() -> Option<Retained<OpenDocumentsHandler>> {
    let main_thread = MainThreadMarker::new()?;
    let handler: Retained<OpenDocumentsHandler> =
        unsafe { msg_send![main_thread.alloc::<OpenDocumentsHandler>(), init] };
    // AppKit installs its default Apple Event handlers during startup.
    unsafe {
        NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
            &handler,
            sel!(wxeleWillFinishLaunching:),
            Some(NSApplicationWillFinishLaunchingNotification),
            None,
        );
    }
    Some(handler)
}

#[test]
fn open_document_descriptor_keeps_multiple_unicode_paths() {
    use objc2_foundation::{NSString, NSURL};

    let list = NSAppleEventDescriptor::listDescriptor();
    let files = ["/tmp/見積 1.xlsx", "/tmp/資料 🦀.docx"];
    let long_path = format!("/tmp/{}", "a".repeat(libc::PATH_MAX as usize));
    for (index, path) in [files[0], long_path.as_str(), files[1]]
        .into_iter()
        .enumerate()
    {
        let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(path), false);
        let descriptor = NSAppleEventDescriptor::descriptorWithFileURL(&url);
        list.insertDescriptor_atIndex(&descriptor, index as isize + 1);
    }
    assert_eq!(
        file_paths(&list).collect::<Vec<_>>(),
        files.map(PathBuf::from)
    );
}
