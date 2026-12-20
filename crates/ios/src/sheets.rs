//! The system's own sheets (a list of choices, a line of text), shown over the app. What a choice
//! does runs on the main thread when it is tapped; callers only post an event for the frame loop.

use crate::uikit::with_ui;
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use objc2_ui_kit::{UIAlertAction, UIAlertActionStyle, UIAlertController, UIAlertControllerStyle, UIPopoverArrowDirection, UIViewController};
use std::ptr::NonNull;

type Act = Box<dyn Fn() + 'static>;

fn action(mtm: MainThreadMarker, title: &str, style: UIAlertActionStyle, f: Option<Act>) -> Retained<UIAlertAction> {
    let block = f.map(|f| block2::RcBlock::new(move |_a: NonNull<UIAlertAction>| f()));
    UIAlertAction::actionWithTitle_style_handler(Some(&NSString::from_str(title)), style, block.as_deref(), mtm)
}

/// The view controller a sheet is shown from: the front-most one.
pub fn presenter() -> Option<Retained<UIViewController>> {
    let mut vc: Retained<UIViewController> = with_ui(|ui| ui.root_controller())?;
    while let Some(next) = vc.presentedViewController() {
        vc = next;
    }
    Some(vc)
}

/// A sheet rising from the bottom: one line per choice, and a last one that only closes it.
pub fn choices(title: &str, items: Vec<(String, Act)>, close: &str, on_close: Option<Act>) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let Some(from) = presenter() else { return };
    let sheet = UIAlertController::alertControllerWithTitle_message_preferredStyle(Some(&NSString::from_str(title)), None, UIAlertControllerStyle::ActionSheet, mtm);
    for (label, f) in items {
        sheet.addAction(&action(mtm, &label, UIAlertActionStyle::Default, Some(f)));
    }
    sheet.addAction(&action(mtm, close, UIAlertActionStyle::Cancel, on_close));
    // iPad requires a popover anchor for ActionSheet or UIKit raises NSGenericException.
    if let Some(pop) = sheet.popoverPresentationController() {
        if let Some(view) = from.view() {
            let b = view.bounds();
            pop.setSourceView(Some(&view));
            pop.setSourceRect(NSRect::new(
                NSPoint::new(b.size.width * 0.5, b.size.height * 0.5),
                NSSize::new(1.0, 1.0),
            ));
            pop.setPermittedArrowDirections(UIPopoverArrowDirection::empty());
        }
    }
    from.presentViewController_animated_completion(&sheet, true, None);
}

/// A box with one line of text, Cancel and a button that hands the text on.
pub fn text(title: &str, current: &str, save: &str, on_save: Box<dyn Fn(String) + 'static>, on_cancel: Option<Act>) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let Some(from) = presenter() else { return };
    let alert = UIAlertController::alertControllerWithTitle_message_preferredStyle(Some(&NSString::from_str(title)), None, UIAlertControllerStyle::Alert, mtm);
    let start = current.to_string();
    let setup = block2::RcBlock::new(move |f: NonNull<objc2_ui_kit::UITextField>| {
        let f = unsafe { f.as_ref() };
        f.setText(Some(&NSString::from_str(&start)));
        f.setClearButtonMode(objc2_ui_kit::UITextFieldViewMode::WhileEditing);
    });
    alert.addTextFieldWithConfigurationHandler(Some(&setup));
    alert.addAction(&action(mtm, "Cancel", UIAlertActionStyle::Cancel, on_cancel));
    let weak = objc2::rc::Weak::from_retained(&alert);
    let go: Act = Box::new(move || {
        let typed = weak.load().and_then(|a| a.textFields()).and_then(|t| t.firstObject()).and_then(|f| f.text()).map(|t| t.to_string()).unwrap_or_default();
        on_save(typed);
    });
    alert.addAction(&action(mtm, save, UIAlertActionStyle::Default, Some(go)));
    from.presentViewController_animated_completion(&alert, true, None);
}
