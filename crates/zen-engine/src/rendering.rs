// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Adapted from Servo's servo-paint-api rendering_context.rs (MPL-2.0),
// with the adapter selection made explicit for an offscreen embedder.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use dpi::PhysicalSize;
use euclid::Size2D;
use euclid::default::Size2D as UntypedSize2D;
use gleam::gl::{self, Gl};
use image::RgbaImage;
use servo::{DeviceIntRect, RefreshDriver, RenderingContext};
use surfman::chains::{PreserveBuffer, SwapChain};
use surfman::{
    Adapter, Connection, Context, ContextAttributeFlags, ContextAttributes, Device, Error, GLApi,
    GLVersion, NativeWidget, Surface, SurfaceAccess, SurfaceTexture, SurfaceType,
};

#[derive(Clone)]
pub struct ZenRefreshDriver {
    frame_starts: Arc<AtomicUsize>,
    sender: crossbeam_channel::Sender<Box<dyn Fn() + Send + 'static>>,
}

impl ZenRefreshDriver {
    fn new() -> Self {
        let (sender, receiver) = crossbeam_channel::unbounded::<Box<dyn Fn() + Send + 'static>>();
        let frame_starts = Arc::new(AtomicUsize::new(0));
        let worker_starts = frame_starts.clone();
        std::thread::Builder::new()
            .name("zen-refresh-driver".into())
            .spawn(move || {
                loop {
                    let Ok(first) = receiver.recv() else {
                        break;
                    };
                    let mut pending = vec![first];
                    let deadline = Instant::now() + Duration::from_millis(33);
                    loop {
                        let now = Instant::now();
                        if now >= deadline {
                            break;
                        }
                        match receiver.recv_timeout(deadline - now) {
                            Ok(callback) => pending.push(callback),
                            Err(crossbeam_channel::RecvTimeoutError::Timeout) => break,
                            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => return,
                        }
                    }
                    worker_starts.fetch_add(1, Ordering::Relaxed);
                    for callback in pending.drain(..) {
                        callback();
                    }
                }
            })
            .expect("could not start refresh driver thread");
        Self {
            frame_starts,
            sender,
        }
    }

    pub fn shared() -> &'static Self {
        static DRIVER: OnceLock<ZenRefreshDriver> = OnceLock::new();
        DRIVER.get_or_init(ZenRefreshDriver::new)
    }

    pub fn frame_starts(&self) -> usize {
        self.frame_starts.load(Ordering::Relaxed)
    }
}

impl RefreshDriver for ZenRefreshDriver {
    fn observe_next_frame(&self, start_frame_callback: Box<dyn Fn() + Send + 'static>) {
        let _ = self.sender.send(start_frame_callback);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderBackend {
    HardwareGl,
    SoftwareGl,
}

pub struct ZenRenderingContext {
    size: Cell<PhysicalSize<u32>>,
    inner: SurfmanRenderingContext,
    swap_chain: RefCell<SwapChain<Device>>,
    backend: RenderBackend,
}

impl ZenRenderingContext {
    pub fn new(size: PhysicalSize<u32>) -> Result<Self, Error> {
        if size.width == 0 || size.height == 0 {
            return Err(Error::Failed);
        }
        let connection = Connection::new()?;
        let (adapter, backend) = match connection.create_hardware_adapter() {
            Ok(adapter) => (adapter, RenderBackend::HardwareGl),
            Err(_) => (
                connection.create_software_adapter()?,
                RenderBackend::SoftwareGl,
            ),
        };
        Self::with_connection_and_adapter(size, connection, adapter, backend)
    }

    pub fn software(size: PhysicalSize<u32>) -> Result<Self, Error> {
        let connection = Connection::new()?;
        let adapter = connection.create_software_adapter()?;
        Self::with_connection_and_adapter(size, connection, adapter, RenderBackend::SoftwareGl)
    }

    fn with_connection_and_adapter(
        size: PhysicalSize<u32>,
        connection: Connection,
        adapter: Adapter,
        backend: RenderBackend,
    ) -> Result<Self, Error> {
        let inner = SurfmanRenderingContext::new(&connection, &adapter)?;
        let surfman_size = Size2D::new(size.width as i32, size.height as i32);
        let surface = inner.create_surface(SurfaceType::Generic { size: surfman_size })?;
        inner.bind_surface(surface)?;
        inner.make_current()?;
        let swap_chain = inner.create_attached_swap_chain()?;
        Ok(Self {
            size: Cell::new(size),
            inner,
            swap_chain: RefCell::new(swap_chain),
            backend,
        })
    }

    pub fn backend(&self) -> RenderBackend {
        self.backend
    }

    /// Reads pixels in the BGRA byte order required by GPUI's image atlas.
    /// The image crate has no distinct BGRA buffer type, so RgbaImage is only a container here.
    pub fn read_to_bgra_image(&self, source_rectangle: DeviceIntRect) -> Option<RgbaImage> {
        self.inner.read_to_bgra_image(source_rectangle)
    }

    pub fn last_readback_direct_bgra(&self) -> bool {
        self.inner.last_readback_direct_bgra()
    }
}

impl Drop for ZenRenderingContext {
    fn drop(&mut self) {
        let device = &mut self.inner.device.borrow_mut();
        let context = &mut self.inner.context.borrow_mut();
        let _ = self.swap_chain.borrow_mut().destroy(device, context);
    }
}

impl RenderingContext for ZenRenderingContext {
    fn prepare_for_rendering(&self) {
        self.inner.prepare_for_rendering();
    }

    fn read_to_image(&self, source_rectangle: DeviceIntRect) -> Option<RgbaImage> {
        self.inner.read_to_image(source_rectangle)
    }

    fn size(&self) -> PhysicalSize<u32> {
        self.size.get()
    }

    fn resize(&self, size: PhysicalSize<u32>) {
        if size.width == 0 || size.height == 0 || self.size.get() == size {
            return;
        }
        self.size.set(size);
        let device = &mut self.inner.device.borrow_mut();
        let context = &mut self.inner.context.borrow_mut();
        let size = Size2D::new(size.width as i32, size.height as i32);
        let _ = self.swap_chain.borrow_mut().resize(device, context, size);
    }

    fn present(&self) {
        let device = &mut self.inner.device.borrow_mut();
        let context = &mut self.inner.context.borrow_mut();
        let _ = self
            .swap_chain
            .borrow_mut()
            .swap_buffers(device, context, PreserveBuffer::No);
    }

    fn make_current(&self) -> Result<(), Error> {
        self.inner.make_current()
    }

    fn gleam_gl_api(&self) -> Rc<dyn Gl> {
        self.inner.gleam_gl.clone()
    }

    fn glow_gl_api(&self) -> Arc<glow::Context> {
        self.inner.glow_gl.clone()
    }

    fn create_texture(
        &self,
        surface: Surface,
    ) -> Option<(SurfaceTexture, u32, UntypedSize2D<i32>)> {
        self.inner.create_texture(surface)
    }

    fn destroy_texture(&self, surface_texture: SurfaceTexture) -> Option<Surface> {
        self.inner.destroy_texture(surface_texture)
    }

    fn refresh_driver(&self) -> Option<Rc<dyn RefreshDriver>> {
        Some(Rc::new(ZenRefreshDriver::shared().clone()))
    }

    fn connection(&self) -> Option<Connection> {
        Some(self.inner.device.borrow().connection())
    }

    fn adapter(&self) -> Option<Adapter> {
        Some(self.inner.device.borrow().adapter())
    }
}

struct SurfmanRenderingContext {
    gleam_gl: Rc<dyn Gl>,
    glow_gl: Arc<glow::Context>,
    device: RefCell<Device>,
    context: RefCell<Context>,
    readback_format: gl::GLenum,
    last_readback_direct_bgra: Cell<bool>,
}

impl Drop for SurfmanRenderingContext {
    fn drop(&mut self) {
        let device = &mut self.device.borrow_mut();
        let context = &mut self.context.borrow_mut();
        let _ = device.destroy_context(context);
    }
}

impl SurfmanRenderingContext {
    fn new(connection: &Connection, adapter: &Adapter) -> Result<Self, Error> {
        let device = connection.create_device(adapter)?;
        let flags = ContextAttributeFlags::ALPHA
            | ContextAttributeFlags::DEPTH
            | ContextAttributeFlags::STENCIL;
        let gl_api = connection.gl_api();
        let version = match &gl_api {
            GLApi::GLES => GLVersion { major: 3, minor: 0 },
            GLApi::GL => GLVersion { major: 3, minor: 2 },
        };
        let context_descriptor =
            device.create_context_descriptor(&ContextAttributes { flags, version })?;
        let mut context = device.create_context(&context_descriptor, None)?;
        device.make_context_current(&context)?;

        let gleam_gl = unsafe {
            match gl_api {
                GLApi::GL => gl::GlFns::load_with(|name| device.get_proc_address(&context, name)),
                GLApi::GLES => {
                    gl::GlesFns::load_with(|name| device.get_proc_address(&context, name))
                }
            }
        };
        let glow_gl = unsafe {
            glow::Context::from_loader_function(|name| device.get_proc_address(&context, name))
        };
        const IMPLEMENTATION_COLOR_READ_FORMAT: gl::GLenum = 0x8B9B;
        let mut implementation_format = [0];
        unsafe {
            gleam_gl.get_integer_v(IMPLEMENTATION_COLOR_READ_FORMAT, &mut implementation_format);
        }
        let readback_format =
            if matches!(gl_api, GLApi::GL) || implementation_format[0] as gl::GLenum == gl::BGRA {
                gl::BGRA
            } else {
                gl::RGBA
            };
        let _ = &mut context;
        Ok(Self {
            gleam_gl,
            glow_gl: Arc::new(glow_gl),
            device: RefCell::new(device),
            context: RefCell::new(context),
            readback_format,
            last_readback_direct_bgra: Cell::new(false),
        })
    }

    fn create_surface(&self, surface_type: SurfaceType<NativeWidget>) -> Result<Surface, Error> {
        self.device.borrow_mut().create_surface(
            &self.context.borrow(),
            SurfaceAccess::GPUOnly,
            surface_type,
        )
    }

    fn bind_surface(&self, surface: Surface) -> Result<(), Error> {
        let device = self.device.borrow();
        let context = &mut self.context.borrow_mut();
        device
            .bind_surface_to_context(context, surface)
            .map_err(|(error, mut surface)| {
                let _ = device.destroy_surface(context, &mut surface);
                error
            })
    }

    fn create_attached_swap_chain(&self) -> Result<SwapChain<Device>, Error> {
        SwapChain::create_attached(
            &self.device.borrow_mut(),
            &mut self.context.borrow_mut(),
            SurfaceAccess::GPUOnly,
        )
    }

    fn framebuffer(&self) -> Option<glow::NativeFramebuffer> {
        self.device
            .borrow()
            .context_surface_info(&self.context.borrow())
            .unwrap_or(None)
            .and_then(|info| info.framebuffer_object)
    }

    fn prepare_for_rendering(&self) {
        let framebuffer = self
            .framebuffer()
            .map_or(0, |framebuffer| framebuffer.0.into());
        self.gleam_gl.bind_framebuffer(gl::FRAMEBUFFER, framebuffer);
    }

    fn read_to_image(&self, source_rectangle: DeviceIntRect) -> Option<RgbaImage> {
        let framebuffer = self
            .framebuffer()
            .map_or(0, |framebuffer| framebuffer.0.into());
        self.gleam_gl.bind_framebuffer(gl::FRAMEBUFFER, framebuffer);
        self.gleam_gl.bind_vertex_array(0);
        let mut pixels = self.gleam_gl.read_pixels(
            source_rectangle.min.x,
            source_rectangle.min.y,
            source_rectangle.width(),
            source_rectangle.height(),
            gl::RGBA,
            gl::UNSIGNED_BYTE,
        );
        let source_rectangle = source_rectangle.to_usize();
        let stride = source_rectangle.width() * 4;
        let height = source_rectangle.height();
        for y in 0..height / 2 {
            let (top, bottom) = pixels.split_at_mut((height - y - 1) * stride);
            top[y * stride..(y + 1) * stride].swap_with_slice(&mut bottom[..stride]);
        }
        RgbaImage::from_raw(
            source_rectangle.width() as u32,
            source_rectangle.height() as u32,
            pixels,
        )
    }

    fn last_readback_direct_bgra(&self) -> bool {
        self.last_readback_direct_bgra.get()
    }

    fn read_to_bgra_image(&self, source_rectangle: DeviceIntRect) -> Option<RgbaImage> {
        let framebuffer = self
            .framebuffer()
            .map_or(0, |framebuffer| framebuffer.0.into());
        self.gleam_gl.bind_framebuffer(gl::FRAMEBUFFER, framebuffer);
        self.gleam_gl.bind_vertex_array(0);
        let direct_bgra = self.readback_format == gl::BGRA;
        self.last_readback_direct_bgra.set(direct_bgra);
        let mut pixels = self.gleam_gl.read_pixels(
            source_rectangle.min.x,
            source_rectangle.min.y,
            source_rectangle.width(),
            source_rectangle.height(),
            self.readback_format,
            gl::UNSIGNED_BYTE,
        );
        let source_rectangle = source_rectangle.to_usize();
        let stride = source_rectangle.width() * 4;
        let height = source_rectangle.height();
        for y in 0..height / 2 {
            let (top, bottom) = pixels.split_at_mut((height - y - 1) * stride);
            top[y * stride..(y + 1) * stride].swap_with_slice(&mut bottom[..stride]);
        }
        if !direct_bgra {
            for pixel in pixels.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
        }
        RgbaImage::from_raw(
            source_rectangle.width() as u32,
            source_rectangle.height() as u32,
            pixels,
        )
    }

    fn make_current(&self) -> Result<(), Error> {
        self.device
            .borrow()
            .make_context_current(&self.context.borrow())
    }

    fn create_texture(
        &self,
        surface: Surface,
    ) -> Option<(SurfaceTexture, u32, UntypedSize2D<i32>)> {
        let device = self.device.borrow();
        let context = &mut self.context.borrow_mut();
        let info = device.surface_info(&surface);
        let surface_texture = device.create_surface_texture(context, surface).ok()?;
        let texture = device
            .surface_texture_object(&surface_texture)
            .map(|texture| texture.0.get())
            .unwrap_or(0);
        Some((surface_texture, texture, info.size))
    }

    fn destroy_texture(&self, surface_texture: SurfaceTexture) -> Option<Surface> {
        self.device
            .borrow()
            .destroy_surface_texture(&mut self.context.borrow_mut(), surface_texture)
            .ok()
    }
}
