//! # layerlens-egui
//!
//! An egui viewport widget around [`layerlens_render`], for hosts built on egui/eframe with the wgpu renderer:
//! orbit, pan, zoom, shift-drag to move the light, alt-click to focus, double-click to reset, overlays and the
//! settle delay.
//!
//! ```ignore
//! let mut view = layerlens_egui::SceneView::new(render_state);   // eframe's wgpu RenderState
//! view.show(ui, &scene, &mut camera, &mut light);
//! ```
#![deny(missing_docs)]

use egui::{Color32, CursorIcon, FontId, Pos2, Rect, Sense, Vec2};
use layerlens_render::{self as render, Camera, Light, Quality, Scene, Viewport};

/// Interaction constants (§13.4).
pub mod input {
    /// Yaw per dragged point (radians).
    pub const YAW_PER_PX: f32 = -0.008;
    /// Pitch per dragged point (radians).
    pub const PITCH_PER_PX: f32 = 0.008;
    /// Light azimuth per dragged point (degrees).
    pub const AZIMUTH_PER_PX: f32 = -0.5;
    /// Light elevation per dragged point (degrees).
    pub const ELEVATION_PER_PX: f32 = -0.3;
    /// Scroll divisor for zoom: `zoom · exp(Δ / 300)`.
    pub const ZOOM_SCROLL: f32 = 300.0;
}

/// Appearance of the widget.
#[derive(Clone, Debug)]
pub struct ViewStyle {
    /// Letterbox / background colour.
    pub background: Color32,
    /// Overlay text colour (grey 200).
    pub overlay: Color32,
    /// Overlay font (HUD type).
    pub overlay_font: FontId,
    /// Extra letter spacing of overlay text in points.
    pub overlay_spacing: f32,
    /// Show the RENDERING / RENDERED overlay.
    pub show_progress: bool,
}

impl Default for ViewStyle {
    fn default() -> Self {
        ViewStyle {
            background: Color32::from_rgb(6, 6, 7),
            overlay: Color32::from_gray(200),
            overlay_font: FontId::monospace(11.0),
            overlay_spacing: 1.65,
            show_progress: true,
        }
    }
}

/// What happened in the widget this frame.
pub struct SceneResponse {
    /// The egui response of the view area.
    pub response: egui::Response,
    /// Render progress.
    pub status: Option<render::Status>,
    /// The camera or light changed.
    pub changed: bool,
    /// An alt-click asked to focus at this world point (already applied to the scene's setting).
    pub focused: Option<[f32; 3]>,
    /// The pointer hovers this point of the print.
    pub hover: Option<render::Hit>,
}

/// The viewport widget. Keep one per view; it owns the render target.
pub struct SceneView {
    rs: egui_wgpu::RenderState,
    viewport: Option<Viewport>,
    texture: Option<(egui::TextureId, wgpu_ptr::TexKey)>,
    dragging_light: bool,
    /// Appearance.
    pub style: ViewStyle,
    /// Sample limit for progressive rendering.
    pub max_samples: u32,
    /// Run the denoiser.
    pub denoise: bool,
    /// The next plain click focuses depth of field on the clicked point (then disarms). Alt-click always does.
    pub pick_focus: bool,
    /// Stop rendering (keep showing the last image), e.g. while a still image renders on the same GPU.
    pub paused: bool,
    last_status: Option<render::Status>,
}

mod wgpu_ptr {
    /// Identifies a texture allocation so the egui registration can be refreshed when it changes.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub struct TexKey(pub [u32; 2], pub u64);
}

impl SceneView {
    /// A widget drawing with eframe's wgpu render state.
    pub fn new(render_state: egui_wgpu::RenderState) -> SceneView {
        SceneView {
            rs: render_state,
            viewport: None,
            texture: None,
            dragging_light: false,
            style: ViewStyle::default(),
            max_samples: 256,
            denoise: true,
            pick_focus: false,
            paused: false,
            last_status: None,
        }
    }

    /// The render state.
    pub fn render_state(&self) -> &egui_wgpu::RenderState {
        &self.rs
    }

    /// The viewport (after the first `show`).
    pub fn viewport(&self) -> Option<&Viewport> {
        self.viewport.as_ref()
    }

    /// Restarts progressive refinement (after changes the widget can't see).
    pub fn restart(&mut self) {
        if let Some(v) = self.viewport.as_mut() {
            v.restart();
        }
    }

    /// Shows the scene in the available space.
    pub fn show(&mut self, ui: &mut egui::Ui, scene: &Scene, camera: &mut Camera, light: &mut Light) -> SceneResponse {
        let rect = ui.available_rect_before_wrap();
        self.show_in(ui, rect, scene, camera, light)
    }

    /// Shows the scene in `rect`.
    pub fn show_in(&mut self, ui: &mut egui::Ui, rect: Rect, scene: &Scene, camera: &mut Camera, light: &mut Light) -> SceneResponse {
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        let ppp = ui.ctx().pixels_per_point();
        let mut changed = false;
        let mut focused = None;
        let (shift, alt) = ui.input(|i| (i.modifiers.shift, i.modifiers.alt));

        // Input.
        if response.drag_started_by(egui::PointerButton::Primary) {
            self.dragging_light = shift;
        }
        if response.dragged_by(egui::PointerButton::Primary) {
            let d = response.drag_delta();
            if self.dragging_light {
                light.azimuth_deg += d.x * input::AZIMUTH_PER_PX;
                light.elevation_deg += d.y * input::ELEVATION_PER_PX;
                *light = light.clamped();
            } else {
                camera.yaw += d.x * input::YAW_PER_PX;
                camera.pitch += d.y * input::PITCH_PER_PX;
                *camera = camera.clamped();
            }
            changed |= d != Vec2::ZERO;
        }
        if response.dragged_by(egui::PointerButton::Secondary) || response.dragged_by(egui::PointerButton::Middle) {
            let d = response.drag_delta();
            camera.pan[0] += d.x;
            camera.pan[1] += d.y;
            changed |= d != Vec2::ZERO;
        }
        if !response.dragged() {
            self.dragging_light = false;
        }
        if response.hovered() {
            let (scroll, zoom) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            if scroll != 0.0 || zoom != 1.0 {
                camera.zoom *= (scroll / input::ZOOM_SCROLL).exp() * zoom;
                *camera = camera.clamped();
                changed = true;
            }
        }
        if response.double_clicked() {
            *camera = Camera::hero(scene);
            changed = true;
        }
        let local = |p: Pos2| [(p.x - rect.min.x) * ppp, (p.y - rect.min.y) * ppp];
        if response.clicked()
            && (alt || self.pick_focus)
            && let (Some(p), Some(vp)) = (response.interact_pointer_pos(), self.viewport.as_ref())
            && let Some(hit) = vp.pick(scene, local(p))
        {
            let mut s = scene.setting();
            s.options_mut().lens.focus = Some(hit.world);
            s.options_mut().lens.dof = true;
            scene.set_setting(&self.rs.device, &self.rs.queue, s);
            focused = Some(hit.world);
            self.pick_focus = false;
        }
        let hover = match (response.hover_pos(), self.viewport.as_ref()) {
            (Some(p), Some(vp)) if !response.dragged() && ui.input(|i| i.pointer.is_still()) => vp.pick(scene, local(p)),
            _ => None,
        };
        let cursor = if self.dragging_light && response.dragged() {
            CursorIcon::Crosshair
        } else if response.dragged() {
            CursorIcon::Grabbing
        } else if shift || self.pick_focus {
            CursorIcon::Crosshair
        } else {
            CursorIcon::Grab
        };
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(cursor);
        }

        // Render.
        let px = [((rect.width() * ppp).round() as u32).max(1), ((rect.height() * ppp).round() as u32).max(1)];
        let vp = self.viewport.get_or_insert_with(|| Viewport::new(&self.rs.device, px));
        vp.resize(px, ppp);
        vp.max_samples = self.max_samples;
        vp.denoise = self.denoise;
        let moving = response.dragged() || changed;
        let status = match self.last_status {
            // Pause only once the image is presentable (64 samples or done), so a pause never freezes noise.
            Some(s) if self.paused && vp.texture().is_some() && !s.quick && (s.done || s.samples >= 64) => {
                render::Status { needs_redraw: false, ..s }
            }
            _ => vp.draw(&self.rs.device, &self.rs.queue, scene, camera, light, Quality::Interactive { moving }),
        };
        self.last_status = Some(status);
        if let Some(tex) = vp.texture() {
            let key = wgpu_ptr::TexKey(px, tex.global_id_hash());
            let view = tex.create_view(&Default::default());
            let mut r = self.rs.renderer.write();
            match self.texture {
                Some((id, k)) if k == key => {
                    let _ = id;
                }
                Some((id, _)) => {
                    r.update_egui_texture_from_wgpu_texture(&self.rs.device, &view, wgpu_filter(), id);
                    self.texture = Some((id, key));
                }
                None => {
                    let id = r.register_native_texture(&self.rs.device, &view, wgpu_filter());
                    self.texture = Some((id, key));
                }
            }
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, self.style.background);
        if let Some((id, _)) = self.texture {
            painter.image(id, rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        // Overlays.
        let pad = 12.0;
        if self.style.show_progress {
            let text = if self.paused && !status.needs_redraw {
                "PAUSED".to_string()
            } else if status.quick || !status.done {
                format!("RENDERING {}/{}", status.samples, status.max_samples)
            } else {
                "RENDERED".to_string()
            };
            self.overlay(&painter, Pos2::new(rect.min.x + pad, rect.max.y - pad), egui::Align2::LEFT_BOTTOM, &text);
        }
        if self.dragging_light && response.dragged() {
            let text = format!("LIGHT {:.0}° · {:.0}° HIGH", light.azimuth_deg, light.elevation_deg);
            self.overlay(&painter, Pos2::new(rect.min.x + pad, rect.min.y + pad), egui::Align2::LEFT_TOP, &text);
        }
        if status.needs_redraw || status.quick {
            ui.ctx().request_repaint();
        }
        SceneResponse { response, status: Some(status), changed, focused, hover }
    }

    fn overlay(&self, painter: &egui::Painter, pos: Pos2, align: egui::Align2, text: &str) {
        let mut job = egui::text::LayoutJob::default();
        job.append(
            text,
            0.0,
            egui::TextFormat {
                font_id: self.style.overlay_font.clone(),
                color: self.style.overlay,
                extra_letter_spacing: self.style.overlay_spacing,
                ..Default::default()
            },
        );
        let galley = painter.layout_job(job);
        let r = align.anchor_size(pos, galley.size());
        painter.galley(r.min, galley, self.style.overlay);
    }
}

fn wgpu_filter() -> egui_wgpu::wgpu::FilterMode {
    egui_wgpu::wgpu::FilterMode::Linear
}

trait GlobalIdHash {
    fn global_id_hash(&self) -> u64;
}

impl GlobalIdHash for egui_wgpu::wgpu::Texture {
    fn global_id_hash(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.hash(&mut h);
        h.finish()
    }
}
