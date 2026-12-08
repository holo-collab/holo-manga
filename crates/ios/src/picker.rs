//! The system's file picker (the Files app's own sheet) for the files the app needs: a backup to
//! restore, manga archives to read. The picker hands back copies inside the app's own folders, so
//! nothing here needs access to anyone else's files after the pick.

use crate::sheets;
use crate::uikit::{Ev, post};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSString, NSURL};
use objc2_ui_kit::{UIDocumentPickerDelegate, UIDocumentPickerViewController};
use objc2_uniform_type_identifiers::UTType;
use std::cell::RefCell;

/// What the picked files are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// One backup file to restore.
    Restore,
    /// Manga archives to keep for the app to read.
    Local,
}

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "HoloPickerDelegate"]
    #[ivars = Purpose]
    struct PickerDelegate;

    unsafe impl NSObjectProtocol for PickerDelegate {}

    unsafe impl UIDocumentPickerDelegate for PickerDelegate {
        #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
        fn picked(&self, _picker: &UIDocumentPickerViewController, urls: &NSArray<NSURL>) {
            let paths: Vec<String> = urls.iter().filter_map(|u| u.path()).map(|p| p.to_string()).collect();
            post(Ev::Picked { purpose: *self.ivars(), paths });
        }

        #[unsafe(method(documentPickerWasCancelled:))]
        fn cancelled(&self, _picker: &UIDocumentPickerViewController) {}
    }
);

thread_local! {
    /// The picker's delegate is held weakly by the picker: kept here while the sheet is up.
    static HELD: RefCell<Option<Retained<PickerDelegate>>> = const { RefCell::new(None) };
}

/// Opens the picker. Files come back as copies the app owns (a backup, or archives).
pub fn pick(purpose: Purpose) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let Some(from) = sheets::presenter() else { return };
    let any = UTType::typeWithIdentifier(&NSString::from_str("public.data"));
    let types: Retained<NSArray<UTType>> = match any {
        Some(t) => NSArray::from_retained_slice(&[t]),
        None => return,
    };
    let picker = UIDocumentPickerViewController::initForOpeningContentTypes_asCopy(UIDocumentPickerViewController::alloc(mtm), &types, true);
    picker.setAllowsMultipleSelection(purpose == Purpose::Local);
    let delegate: Retained<PickerDelegate> = unsafe { msg_send![super(PickerDelegate::alloc(mtm).set_ivars(purpose)), init] };
    picker.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    HELD.with(|h| *h.borrow_mut() = Some(delegate));
    from.presentViewController_animated_completion(&picker, true, None);
}
