//! Android: eframe owns the app, but the Android event loop must keep the
//! player ticking while the window is gone (screen off, app in the
//! background). [`creator`] hands eframe a thin delegate and returns an
//! [`AppHandle`] the event loop uses to reach the same [`TomeApp`].

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use eframe::egui;

use super::AppContext;
use super::app::TomeApp;

type Slot = Rc<RefCell<Option<Rc<RefCell<TomeApp>>>>>;

/// The event loop's handle on the app; empty until eframe created it.
#[derive(Clone, Default)]
pub struct AppHandle(Slot);

impl AppHandle {
    /// Ticks the app without drawing; `None` before it exists.
    pub fn background_tick(&self) -> Option<Duration> {
        let app = self.0.borrow().clone()?;
        let mut app = app.try_borrow_mut().ok()?;
        Some(app.background_tick())
    }
}

struct Delegate(Rc<RefCell<TomeApp>>);

impl eframe::App for Delegate {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.0.borrow_mut().logic(ctx, frame);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.0.borrow_mut().ui(ui, frame);
    }

    /// NativeActivity may draw under the status bar, and always draws under
    /// the navigation bar and the keyboard;
    /// reporting them as a safe area keeps panels and dialogs clear of both.
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        let points = |px: i32| px.max(0) as f32 / ctx.pixels_per_point();
        let margin = egui::epaint::MarginF32 {
            top: points(crate::android::bridge::top_inset_px()),
            bottom: points(crate::android::bridge::bottom_inset_px()),
            ..egui::epaint::MarginF32::ZERO
        };
        raw_input.safe_area_insets = Some(egui::SafeAreaInsets(margin));
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        self.0.borrow_mut().on_exit(gl);
    }
}

/// The app creator for `eframe::create_native`, plus the handle to it.
pub fn creator(context: AppContext) -> (eframe::AppCreator<'static>, AppHandle) {
    let handle = AppHandle::default();
    let slot = Rc::clone(&handle.0);
    let creator: eframe::AppCreator<'static> = Box::new(move |cc| {
        let app = Rc::new(RefCell::new(TomeApp::new(cc, context)));
        *slot.borrow_mut() = Some(Rc::clone(&app));
        Ok(Box::new(Delegate(app)))
    });
    (creator, handle)
}
