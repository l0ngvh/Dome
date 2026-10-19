use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use tokio::time::Instant;

use dome_core::{Length, Physical, Size};
use windows::Win32::Graphics::DirectComposition::{IDCompositionDevice, IDCompositionVisual};
use windows::core::Interface;

use super::ui_window::{Window, WindowAttributes, WindowInput};
use crate::config::Appearance;
use crate::platform::overlay_style::OverlayStyle;
use crate::theme::{Flavor, Theme};
use dome_core::font::FontConfig;

pub(in crate::platform::windows) struct WgpuComponents {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
}

pub(in crate::platform::windows) struct WgpuContext {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    composition_device: IDCompositionDevice,
}

#[derive(Clone)]
pub(in crate::platform) struct Renderer {
    shared: Rc<RefCell<SharedRenderer>>,
    viewport: Rc<RefCell<ViewportState>>,
}

impl Renderer {
    pub(in crate::platform) fn theme(&self) -> Theme {
        self.shared
            .borrow()
            .style
            .as_ref()
            .expect("overlay style initialized")
            .theme()
    }

    pub(in crate::platform) fn set_theme(&mut self, flavor: Flavor) {
        let changed = {
            let mut shared = self.shared.borrow_mut();
            let shared = &mut *shared;
            shared
                .style
                .as_mut()
                .expect("overlay style initialized")
                .set_theme(&shared.context, flavor)
        };
        if changed {
            self.mark_all_dirty();
        }
    }

    pub(in crate::platform) fn set_font(&mut self, font: &FontConfig) {
        let changed = {
            let mut shared = self.shared.borrow_mut();
            let shared = &mut *shared;
            shared
                .style
                .as_mut()
                .expect("overlay style initialized")
                .set_font(&shared.context, font)
        };
        if changed {
            self.mark_all_dirty();
        }
    }

    pub(in crate::platform) fn mark_dirty(&self) {
        self.viewport.borrow_mut().dirty = true;
    }

    pub(in crate::platform) fn resize(&mut self, scale: f32, size: Size<Physical>) {
        let mut viewport = self.viewport.borrow_mut();
        if viewport.input_size != size || viewport.pixels_per_point != scale {
            viewport.dirty = true;
        }
        viewport.input_size = size;
        viewport.pixels_per_point = scale;
    }

    pub(in crate::platform) fn set_input_size(&mut self, size: Size<Physical>) {
        self.viewport.borrow_mut().input_size = size;
    }

    pub(in crate::platform) fn set_callback(
        &mut self,
        callback: Arc<egui::DeferredViewportUiCallback>,
    ) {
        let mut viewport = self.viewport.borrow_mut();
        viewport.callback = Some(callback);
        viewport.dirty = true;
    }

    pub(in crate::platform) fn process_callback(&mut self, scale: f32, events: Vec<egui::Event>) {
        let mut shared = self.shared.borrow_mut();
        shared.run_root();
        let output = {
            let mut viewport = self.viewport.borrow_mut();
            viewport.pixels_per_point = scale;
            viewport.dirty = true;
            let output = viewport.process(
                &shared.context,
                events,
                shared.time_origin.elapsed().as_secs_f64(),
            );
            viewport.meshes.clear();
            output
        };
        shared.consume(output);
    }

    pub(super) fn retire(&mut self) {
        let mut shared = self.shared.borrow_mut();
        let id = {
            let mut viewport = self.viewport.borrow_mut();
            viewport.callback = None;
            viewport.deferred_callback = None;
            viewport.meshes.clear();
            viewport.repaint_at = None;
            viewport.id
        };
        if shared.children.remove(&id).is_some() {
            shared.run_root();
            shared.submit_textures(None);
        }
    }

    fn mark_all_dirty(&self) {
        for child in self.shared.borrow().children.values() {
            child.borrow_mut().dirty = true;
        }
    }
}

pub(super) struct SharedRenderer {
    context: egui::Context,
    graphics: WgpuContext,
    painter: egui_wgpu::Renderer,
    textures: egui::TexturesDelta,
    time_origin: Instant,
    children: HashMap<egui::ViewportId, Rc<RefCell<ViewportState>>>,
    next_viewport: u64,
    style: Option<OverlayStyle>,
}

pub(super) struct RenderedWindow {
    drawing: GpuPresentation,
    pub(super) window: Window,
}

pub(super) struct GpuPresentation {
    surface: wgpu::Surface<'static>,
    surface_config: wgpu::SurfaceConfiguration,
    content: NativeContent,
}

pub(in crate::platform::windows) async fn prepare_wgpu_components() -> WgpuComponents {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = wgpu::Backends::DX12;
    let instance = wgpu::Instance::new(descriptor);
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions::default())
        .await
        .expect("No DX12 adapter");
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor::default())
        .await
        .expect("Failed to create wgpu device");
    WgpuComponents {
        instance,
        adapter,
        device: Arc::new(device),
        queue: Arc::new(queue),
    }
}

impl WgpuContext {
    pub(in crate::platform::windows) fn new(components: WgpuComponents) -> anyhow::Result<Self> {
        Ok(Self {
            instance: components.instance,
            adapter: components.adapter,
            device: components.device,
            queue: components.queue,
            composition_device: unsafe {
                windows::Win32::Graphics::DirectComposition::DCompositionCreateDevice2(None)?
            },
        })
    }
}

impl SharedRenderer {
    pub(super) fn new(
        graphics: WgpuContext,
        repaint: impl Fn(egui::RequestRepaintInfo) + Send + Sync + 'static,
    ) -> Rc<RefCell<Self>> {
        let context = egui::Context::default();
        context.set_embed_viewports(false);
        context.set_zoom_factor(1.0);
        context.set_request_repaint_callback(repaint);
        let painter = egui_wgpu::Renderer::new(
            &graphics.device,
            wgpu::TextureFormat::Bgra8UnormSrgb,
            egui_wgpu::RendererOptions {
                msaa_samples: 1,
                dithering: false,
                ..Default::default()
            },
        );
        Rc::new(RefCell::new(Self {
            context,
            graphics,
            painter,
            textures: egui::TexturesDelta::default(),
            time_origin: Instant::now(),
            children: HashMap::new(),
            next_viewport: 0,
            style: None,
        }))
    }

    /// The first drawing installs `appearance` into the shared context. Later drawings reuse
    /// that style, and appearance changes go through `Renderer::set_theme` and `set_font`.
    pub(super) fn create_drawing(
        shared: &Rc<RefCell<Self>>,
        size: Size<Physical>,
        appearance: &Appearance,
    ) -> anyhow::Result<(Renderer, GpuPresentation)> {
        let mut owner = shared.borrow_mut();
        let drawing = GpuPresentation::new(&owner.graphics, size)?;
        let owner = &mut *owner;
        owner.style.get_or_insert_with(|| {
            OverlayStyle::new(&owner.context, appearance.theme, &appearance.font)
        });
        owner.next_viewport = owner
            .next_viewport
            .checked_add(1)
            .expect("viewport identity exhausted");
        let id = egui::ViewportId::from_hash_of(("overlay", owner.next_viewport));
        let viewport = Rc::new(RefCell::new(ViewportState::new(id, size)));
        Ok((
            Renderer {
                shared: shared.clone(),
                viewport,
            },
            drawing,
        ))
    }

    pub(super) fn repaint(&mut self, viewport: egui::ViewportId, deadline: Instant) {
        if let Some(child) = self.children.get(&viewport) {
            child.borrow_mut().request_repaint(deadline);
        }
    }

    pub(super) fn finish_turn(&mut self) {
        self.run_root();
        self.submit_textures(None);
    }

    fn run_root(&mut self) {
        let output = ViewportState::process_root(
            &self.context,
            self.children.values(),
            self.time_origin.elapsed().as_secs_f64(),
        );
        self.consume(output);
    }

    fn consume(&mut self, output: egui::FullOutput) {
        self.textures.append(output.textures_delta);
        let now = Instant::now();
        for (id, output) in output.viewport_output {
            if let Some(child) = self.children.get(&id) {
                let mut child = child.borrow_mut();
                if let Some(callback) = output.viewport_ui_cb {
                    child.deferred_callback = Some(callback);
                }
                if let Some(deadline) = now.checked_add(output.repaint_delay) {
                    child.request_repaint(deadline);
                }
            }
        }
    }

    fn submit_textures(&mut self, drawing: Option<(&mut GpuPresentation, &ViewportState)>) -> bool {
        let textures = std::mem::take(&mut self.textures);
        for (id, delta) in &textures.set {
            self.painter
                .update_texture(&self.graphics.device, &self.graphics.queue, *id, delta);
        }
        let drawn = if let Some((drawing, viewport)) = drawing
            && let Some(frame) = drawing.acquire()
        {
            let commands = drawing.encode(&self.graphics, &mut self.painter, viewport, &frame);
            self.graphics.queue.submit(commands);
            frame.present();
            true
        } else {
            self.graphics.queue.submit([]);
            false
        };
        for id in textures.free {
            self.painter.free_texture(&id);
        }
        drawn
    }
}

impl RenderedWindow {
    pub(super) fn new(
        drawing: GpuPresentation,
        renderer: &Renderer,
        attributes: &WindowAttributes,
        input: Option<WindowInput>,
    ) -> anyhow::Result<Self> {
        let window = Window::new(attributes, input)?;
        if let Err(error) =
            window.set_content_visual(&drawing.content.device, &drawing.content.visual)
        {
            drop(drawing);
            drop(window);
            return Err(error);
        }
        let id = renderer.viewport.borrow().id;
        assert!(
            renderer.viewport.borrow().callback.is_some(),
            "child must have paint content before attachment"
        );
        renderer
            .shared
            .borrow_mut()
            .children
            .insert(id, renderer.viewport.clone());
        Ok(Self { drawing, window })
    }

    pub(super) fn paint(&mut self, renderer: &Renderer, scale: f32, size: Size<Physical>) {
        let now = Instant::now();
        {
            let viewport = renderer.viewport.borrow();
            if !viewport.dirty && viewport.repaint_at.is_none_or(|deadline| deadline > now) {
                return;
            }
        }
        let mut shared = renderer.shared.borrow_mut();
        self.drawing.resize(&shared.graphics, size);
        shared.run_root();
        let output = {
            let mut viewport = renderer.viewport.borrow_mut();
            viewport.input_size = size;
            viewport.pixels_per_point = scale;
            viewport.dirty = false;
            viewport.process(
                &shared.context,
                Vec::new(),
                shared.time_origin.elapsed().as_secs_f64(),
            )
        };
        shared.consume(output);
        let drawn = shared.submit_textures(Some((&mut self.drawing, &renderer.viewport.borrow())));
        renderer.viewport.borrow_mut().meshes.clear();
        if !drawn {
            renderer.mark_dirty();
        }
    }
}

struct ViewportState {
    id: egui::ViewportId,
    callback: Option<Arc<egui::DeferredViewportUiCallback>>,
    deferred_callback: Option<Arc<egui::DeferredViewportUiCallback>>,
    input_size: Size<Physical>,
    pixels_per_point: f32,
    meshes: Vec<egui::ClippedPrimitive>,
    dirty: bool,
    repaint_at: Option<Instant>,
}

struct NativeContent {
    device: IDCompositionDevice,
    visual: IDCompositionVisual,
}

impl ViewportState {
    fn new(id: egui::ViewportId, input_size: Size<Physical>) -> Self {
        Self {
            id,
            callback: None,
            deferred_callback: None,
            input_size,
            pixels_per_point: 1.0,
            meshes: Vec::new(),
            dirty: true,
            repaint_at: None,
        }
    }

    fn request_repaint(&mut self, deadline: Instant) {
        self.repaint_at = Some(
            self.repaint_at
                .map_or(deadline, |current| current.min(deadline)),
        );
    }

    fn process_root<'a>(
        context: &egui::Context,
        children: impl Iterator<Item = &'a Rc<RefCell<Self>>>,
        time: f64,
    ) -> egui::FullOutput {
        let children: Vec<_> = children
            .map(|child| {
                let child = child.borrow();
                (
                    child.id,
                    child
                        .callback
                        .as_ref()
                        .expect("live child callback")
                        .clone(),
                )
            })
            .collect();
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1.0, 1.0),
                )),
                time: Some(time),
                focused: false,
                ..Default::default()
            },
            |ui| {
                for (id, callback) in &children {
                    let callback = callback.clone();
                    ui.ctx()
                        .show_viewport_deferred(*id, Default::default(), move |ui, _| callback(ui));
                }
            },
        );
        let _meshes =
            context.tessellate(std::mem::take(&mut output.shapes), output.pixels_per_point);
        output
    }

    fn process(
        &mut self,
        context: &egui::Context,
        events: Vec<egui::Event>,
        time: f64,
    ) -> egui::FullOutput {
        let rect = egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(
                self.input_size.width().value() as f32 / self.pixels_per_point,
                self.input_size.height().value() as f32 / self.pixels_per_point,
            ),
        );
        let input = egui::RawInput {
            viewport_id: self.id,
            viewports: [(
                self.id,
                egui::ViewportInfo {
                    parent: Some(egui::ViewportId::ROOT),
                    native_pixels_per_point: Some(self.pixels_per_point),
                    inner_rect: Some(rect),
                    focused: Some(false),
                    ..Default::default()
                },
            )]
            .into_iter()
            .collect(),
            screen_rect: Some(rect),
            time: Some(time),
            focused: false,
            events,
            ..Default::default()
        };
        self.repaint_at = None;
        let callback = self
            .deferred_callback
            .as_ref()
            .or(self.callback.as_ref())
            .expect("live child callback")
            .clone();
        let mut output = context.run_ui(input, move |ui| callback(ui));
        self.meshes =
            context.tessellate(std::mem::take(&mut output.shapes), output.pixels_per_point);
        self.pixels_per_point = output.pixels_per_point;
        output
    }
}

impl GpuPresentation {
    fn new(graphics: &WgpuContext, size: Size<Physical>) -> anyhow::Result<Self> {
        let device = graphics.composition_device.clone();
        let visual = unsafe { device.CreateVisual()? };
        let content = NativeContent { device, visual };
        let surface = unsafe {
            graphics.instance.create_surface_unsafe(
                wgpu::SurfaceTargetUnsafe::CompositionVisual(content.visual.as_raw() as *mut _),
            )?
        };
        let capabilities = surface.get_capabilities(&graphics.adapter);
        let alpha_mode = [
            wgpu::CompositeAlphaMode::PreMultiplied,
            wgpu::CompositeAlphaMode::PostMultiplied,
        ]
        .into_iter()
        .find(|mode| capabilities.alpha_modes.contains(mode))
        .expect("surface must support a non-opaque alpha mode for translucent overlays");
        let surface_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: wgpu::TextureFormat::Bgra8UnormSrgb,
            width: size.width().max(Length::new(1)).value(),
            height: size.height().max(Length::new(1)).value(),
            present_mode: wgpu::PresentMode::Immediate,
            alpha_mode,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&graphics.device, &surface_config);
        unsafe { content.device.Commit()? };
        Ok(Self {
            surface,
            surface_config,
            content,
        })
    }

    fn resize(&mut self, graphics: &WgpuContext, size: Size<Physical>) {
        let width = size.width().max(Length::new(1)).value();
        let height = size.height().max(Length::new(1)).value();
        if self.surface_config.width == width && self.surface_config.height == height {
            return;
        }
        self.surface_config.width = width;
        self.surface_config.height = height;
        self.surface
            .configure(&graphics.device, &self.surface_config);
        unsafe {
            self.content
                .device
                .Commit()
                .expect("content configure after resize")
        };
    }

    fn acquire(&mut self) -> Option<wgpu::SurfaceTexture> {
        match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => Some(frame),
            wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded
            | wgpu::CurrentSurfaceTexture::Outdated => None,
            wgpu::CurrentSurfaceTexture::Lost => panic!("surface lost"),
            wgpu::CurrentSurfaceTexture::Validation => panic!("surface validation error"),
        }
    }

    fn encode(
        &self,
        graphics: &WgpuContext,
        painter: &mut egui_wgpu::Renderer,
        viewport: &ViewportState,
        frame: &wgpu::SurfaceTexture,
    ) -> Vec<wgpu::CommandBuffer> {
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.surface_config.width, self.surface_config.height],
            pixels_per_point: viewport.pixels_per_point,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = graphics
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        let mut commands = painter.update_buffers(
            &graphics.device,
            &graphics.queue,
            &mut encoder,
            &viewport.meshes,
            &screen,
        );
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            painter.render(&mut pass.forget_lifetime(), &viewport.meshes, &screen);
        }
        commands.push(encoder.finish());
        commands
    }
}
