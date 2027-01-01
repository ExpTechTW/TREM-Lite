//! A window with an OpenGL context of its own, and egui painted into it.

use std::ffi::CString;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Ui, ViewportId};
use glow::HasContext as _;
use glutin::config::{Config, ConfigTemplateBuilder};
use glutin::context::{ContextApi, ContextAttributesBuilder, PossiblyCurrentContext};
use glutin::display::GetGlDisplay as _;
use glutin::prelude::*;
use glutin::surface::{Surface, SwapInterval, WindowSurface};
use glutin_winit::{ApiPreference, DisplayBuilder, GlWindow as _};
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::raw_window_handle::HasWindowHandle as _;
use winit::window::{Window, WindowAttributes};

use crate::ui;

/// The shortest time between two frames, for a driver that does not wait for
/// the screen.
const FRAME: Duration = Duration::from_millis(7);

pub struct GlWindow {
    painter: egui_glow::Painter,
    state: egui_winit::State,
    pub gl: Arc<glow::Context>,
    surface: Surface<WindowSurface>,
    context: PossiblyCurrentContext,
    pub window: Window,
    /// When to draw again if nothing happens before.
    pub next: Instant,
    /// The system says that none of it can be seen.
    occluded: bool,
}

/// Between a frame's widgets and its painting.
pub struct Frame {
    output: egui::FullOutput,
    started: Instant,
}

impl GlWindow {
    /// `config` is what the first window found the system to have; the rest are
    /// given the same.
    pub fn open(
        event_loop: &ActiveEventLoop,
        attributes: WindowAttributes,
        config: &mut Option<Config>,
        waits_for_screen: bool,
    ) -> Result<Self, String> {
        // Shown once there is a picture in it.
        let attributes = attributes.with_visible(false);
        let (window, config) = match config {
            Some(config) => {
                let window = glutin_winit::finalize_window(event_loop, attributes, config);
                (window.map_err(|e| e.to_string())?, config)
            }
            None => {
                let (window, found) = first(event_loop, attributes)?;
                (window, config.insert(found))
            }
        };
        let (surface, context) = surface(&window, config)?;
        let wayland = cfg!(all(unix, not(target_os = "macos"))) && super::wayland(event_loop);
        // On Wayland the compositor says when to draw (`pre_present_notify`),
        // and waiting for a window it does not show would never end.
        let interval = if waits_for_screen && !wayland {
            SwapInterval::Wait(NonZeroU32::MIN)
        } else {
            SwapInterval::DontWait
        };
        if let Err(e) = surface.set_swap_interval(&context, interval) {
            log::debug!(target: "window", "無法設定垂直同步：{e}");
        }

        let display = config.display();
        // SAFETY: the context was made current just now, on this thread.
        let gl = unsafe {
            glow::Context::from_loader_function(|name| {
                let name = CString::new(name).expect("a name of OpenGL's");
                display.get_proc_address(&name)
            })
        };
        let gl = Arc::new(gl);
        let painter = egui_glow::Painter::new(gl.clone(), "", None, true);
        let painter = painter.map_err(|e| e.to_string())?;

        let ctx = egui::Context::default();
        // A frame is laid out once: what is pressed in it is acted upon once.
        ctx.options_mut(|o| o.max_passes = NonZeroU32::MIN.try_into().expect("one"));
        ui::prepare(&ctx);
        let state = egui_winit::State::new(
            ctx,
            ViewportId::ROOT,
            event_loop,
            Some(window.scale_factor() as f32),
            Some(winit::window::Theme::Dark),
            Some(painter.max_texture_side()),
        );
        Ok(Self {
            painter,
            state,
            gl,
            surface,
            context,
            window,
            next: Instant::now(),
            occluded: false,
        })
    }

    pub fn ctx(&self) -> &egui::Context {
        self.state.egui_ctx()
    }

    /// In physical pixels.
    pub fn size(&self) -> [u32; 2] {
        self.window.inner_size().into()
    }

    pub fn scale(&self) -> f32 {
        self.ctx().pixels_per_point()
    }

    pub fn event(&mut self, event: &WindowEvent) {
        match event {
            WindowEvent::Resized(_) => {
                if self.current() {
                    self.window.resize_surface(&self.surface, &self.context);
                }
                self.soon();
            }
            WindowEvent::Occluded(occluded) => {
                self.occluded = *occluded;
                self.soon();
            }
            _ => {}
        }
        if self.state.on_window_event(&self.window, event).repaint {
            self.soon();
        }
    }

    /// Draw as soon as may be.
    pub fn soon(&mut self) {
        self.next = Instant::now();
    }

    pub fn by(&mut self, at: Instant) {
        self.next = self.next.min(at);
    }

    /// Whether anybody would see a frame.
    pub fn seen(&self) -> bool {
        !self.occluded && self.size().iter().all(|&side| side > 0)
    }

    fn current(&self) -> bool {
        let made = self.context.make_current(&self.surface);
        made.inspect_err(|e| log::warn!(target: "window", "OpenGL 無法使用：{e}"))
            .is_ok()
    }

    /// Lays out and hears the widgets. The map is drawn between this and
    /// [`finish`](Self::finish), under them.
    pub fn begin(&mut self, ui: impl FnMut(&mut Ui)) -> Option<Frame> {
        if !self.current() {
            return None;
        }
        let started = Instant::now();
        let input = self.state.take_egui_input(&self.window);
        let ctx = self.ctx().clone();
        let mut output = ctx.run_ui(input, ui);
        let platform = std::mem::take(&mut output.platform_output);
        self.state.handle_platform_output(&self.window, platform);
        Some(Frame { output, started })
    }

    /// Clears the window to `color`, where no map is.
    pub fn clear(&self, color: egui::Color32) {
        let [r, g, b, a] = color.to_normalized_gamma_f32();
        // SAFETY: the context is current since `begin`.
        unsafe {
            self.gl.disable(glow::SCISSOR_TEST);
            self.gl.clear_color(r, g, b, a);
            self.gl.clear(glow::COLOR_BUFFER_BIT);
        }
    }

    pub fn finish(&mut self, frame: Frame) {
        let Frame {
            mut output,
            started,
        } = frame;
        let scale = output.pixels_per_point;
        let shapes = self.ctx().tessellate(output.shapes, scale);
        let textures = &mut output.textures_delta;
        self.painter
            .paint_and_update_textures(self.size(), scale, &shapes, textures);
        self.window.pre_present_notify();
        if let Err(e) = self.surface.swap_buffers(&self.context) {
            log::warn!(target: "window", "畫面無法送出：{e}");
        }
        let wait = output.viewport_output.get(&ViewportId::ROOT);
        let wait = wait.map_or(Duration::MAX, |v| v.repaint_delay);
        let far = Duration::from_secs(3600);
        self.next = started + wait.clamp(FRAME, far);
    }
}

impl Drop for GlWindow {
    fn drop(&mut self) {
        // What is in the context goes with it.
        if self.current() {
            self.painter.destroy();
        }
    }
}

fn first(
    event_loop: &ActiveEventLoop,
    attributes: WindowAttributes,
) -> Result<(Window, Config), String> {
    let template = ConfigTemplateBuilder::new()
        .prefer_hardware_accelerated(None)
        .with_depth_size(0)
        .with_stencil_size(0)
        .with_transparency(false);
    // The fewest samples: lines and circles are smoothed by their shaders.
    let pick = |configs: Box<dyn Iterator<Item = Config> + '_>| {
        configs
            .reduce(|best, next| {
                if next.num_samples() < best.num_samples() {
                    next
                } else {
                    best
                }
            })
            .expect("glutin gives at least one")
    };
    let (window, config) = DisplayBuilder::new()
        .with_preference(ApiPreference::FallbackEgl)
        .with_window_attributes(Some(attributes.clone()))
        .build(event_loop, template, pick)
        .map_err(|e| e.to_string())?;
    let window = match window {
        Some(window) => window,
        None => glutin_winit::finalize_window(event_loop, attributes, &config)
            .map_err(|e| e.to_string())?,
    };
    Ok((window, config))
}

fn surface(
    window: &Window,
    config: &Config,
) -> Result<(Surface<WindowSurface>, PossiblyCurrentContext), String> {
    let handle = window.window_handle().map_err(|e| e.to_string())?.as_raw();
    let display = config.display();
    let core = ContextAttributesBuilder::new().build(Some(handle));
    let gles = ContextAttributesBuilder::new()
        .with_context_api(ContextApi::Gles(None))
        .build(Some(handle));
    // SAFETY: the handle is of a window that outlives both, see the order of
    // `GlWindow`'s fields.
    let context = unsafe {
        display
            .create_context(config, &core)
            .or_else(|_| display.create_context(config, &gles))
    };
    let context = context.map_err(|e| e.to_string())?;
    let attributes = window
        .build_surface_attributes(Default::default())
        .map_err(|e| e.to_string())?;
    // SAFETY: as above.
    let surface = unsafe { display.create_window_surface(config, &attributes) };
    let surface = surface.map_err(|e| e.to_string())?;
    let context = context.make_current(&surface).map_err(|e| e.to_string())?;
    Ok((surface, context))
}
