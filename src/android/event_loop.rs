//! Wraps eframe's winit handler. Android drops the window when the screen
//! turns off or Tome goes to the background, and eframe then stops calling
//! the app; this wrapper keeps ticking it so chapters advance and progress
//! is saved while the playback service keeps the process alive.

use std::time::{Duration, Instant};

use eframe::{EframeWinitApplication, UserEvent};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::window::WindowId;

use crate::ui::AppHandle;

/// Floor between background ticks, so a busy player cannot spin the CPU.
const MIN_TICK: Duration = Duration::from_millis(100);

pub struct Shell<'a> {
    eframe: EframeWinitApplication<'a>,
    app: AppHandle,
    suspended: bool,
}

impl<'a> Shell<'a> {
    pub fn new(eframe: EframeWinitApplication<'a>, app: AppHandle) -> Self {
        Self {
            eframe,
            app,
            suspended: false,
        }
    }
}

impl ApplicationHandler<UserEvent> for Shell<'_> {
    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        self.eframe.new_events(event_loop, cause);
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.suspended = false;
        self.eframe.resumed(event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        self.eframe.user_event(event_loop, event);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        self.eframe.window_event(event_loop, id, event);
    }

    fn device_event(&mut self, event_loop: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        self.eframe.device_event(event_loop, id, event);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.eframe.about_to_wait(event_loop);
        if !self.suspended {
            return;
        }
        let Some(next) = self.app.background_tick() else {
            return;
        };
        let at = Instant::now() + next.max(MIN_TICK);
        event_loop.set_control_flow(ControlFlow::WaitUntil(at));
    }

    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        self.suspended = true;
        self.eframe.suspended(event_loop);
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        self.eframe.exiting(event_loop);
    }

    fn memory_warning(&mut self, event_loop: &ActiveEventLoop) {
        self.eframe.memory_warning(event_loop);
    }
}
