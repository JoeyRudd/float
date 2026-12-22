//! Stand-in games: fullscreen windows that show frames at a steady rate, one through
//! DirectX 11 and one through OpenGL.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::OpenGL::*;
use windows::core::{Interface, Result};

pub enum Game {
    DirectX(IDXGISwapChain, ID3D11DeviceContext, ID3D11RenderTargetView),
    OpenGl(HDC, HGLRC),
}

impl Game {
    pub fn directx(hwnd: HWND) -> Result<Self> {
        let how = DXGI_SWAP_CHAIN_DESC {
            BufferDesc: DXGI_MODE_DESC { Format: DXGI_FORMAT_B8G8R8A8_UNORM, ..Default::default() },
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            OutputWindow: hwnd,
            Windowed: true.into(),
            SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
            ..Default::default()
        };
        let (mut chain, mut device, mut context) = (None, None, None);
        unsafe {
            D3D11CreateDeviceAndSwapChain(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                Default::default(),
                None,
                D3D11_SDK_VERSION,
                Some(&how),
                Some(&mut chain),
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let chain = chain.unwrap();
            let back: ID3D11Texture2D = chain.GetBuffer(0)?;
            let mut view = None;
            device.unwrap().CreateRenderTargetView(&back, None, Some(&mut view))?;
            Ok(Self::DirectX(chain, context.unwrap(), view.unwrap()))
        }
    }

    /// Like `directx`, but shows frames the way newer borderless games do, which lets
    /// Windows send them straight to the screen.
    pub fn flip(hwnd: HWND) -> Result<Self> {
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let device = device.unwrap();
            let factory: IDXGIFactory2 = device.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?;
            let how = DXGI_SWAP_CHAIN_DESC1 {
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 3,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                Flags: DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING.0 as u32,
                ..Default::default()
            };
            let chain = factory.CreateSwapChainForHwnd(&device, hwnd, &how, None, None)?;
            let back: ID3D11Texture2D = chain.GetBuffer(0)?;
            let mut view = None;
            device.CreateRenderTargetView(&back, None, Some(&mut view))?;
            Ok(Self::DirectX(chain.cast()?, context.unwrap(), view.unwrap()))
        }
    }

    /// How Windows brought the frames to the screen while playing: mixed with the rest of
    /// the desktop, on a layer of their own, neither, or failed. Then how many had no answer.
    pub fn paths(&self, fps: f64, secs: f64) -> [u32; 5] {
        let Self::DirectX(chain, context, view) = self else { return [0; 5] };
        let media: IDXGISwapChainMedia = chain.cast().unwrap();
        let (start, mut n, mut seen) = (Instant::now(), 0u32, [0; 5]);
        while start.elapsed().as_secs_f64() < secs {
            unsafe {
                context.OMSetRenderTargets(Some(&[Some(view.clone())]), None);
                context.ClearRenderTargetView(view, &[(n % 60) as f32 / 240.0, 0.1, 0.2, 1.0]);
                chain.Present(0, DXGI_PRESENT_ALLOW_TEARING).unwrap();
                let mut about = DXGI_FRAME_STATISTICS_MEDIA::default();
                let at = match media.GetFrameStatisticsMedia(&mut about) {
                    Ok(()) => about.CompositionMode.0.clamp(0, 3) as usize,
                    Err(_) => 4,
                };
                seen[at] += 1;
            }
            n += 1;
            while start.elapsed() < Duration::from_secs_f64(n as f64 / fps) {
                super::pump();
                std::thread::sleep(Duration::from_micros(500));
            }
        }
        seen
    }

    pub fn opengl(hwnd: HWND) -> Result<Self> {
        unsafe {
            let dc = GetDC(Some(hwnd));
            let how = PIXELFORMATDESCRIPTOR {
                nSize: size_of::<PIXELFORMATDESCRIPTOR>() as u16,
                nVersion: 1,
                dwFlags: PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER,
                iPixelType: PFD_TYPE_RGBA,
                cColorBits: 32,
                ..Default::default()
            };
            SetPixelFormat(dc, ChoosePixelFormat(dc, &how), &how)?;
            let gl = wglCreateContext(dc)?;
            wglMakeCurrent(dc, gl)?;
            Ok(Self::OpenGl(dc, gl))
        }
    }

    /// Show frames for a while. Returns how many a second it managed.
    pub fn play(&self, fps: f64, secs: f64) -> f64 {
        let start = Instant::now();
        let mut n = 0u32;
        while start.elapsed().as_secs_f64() < secs {
            let shade = (n % 60) as f32 / 240.0;
            unsafe {
                match self {
                    Self::DirectX(chain, context, view) => {
                        context.OMSetRenderTargets(Some(&[Some(view.clone())]), None);
                        context.ClearRenderTargetView(view, &[shade, 0.1, 0.2, 1.0]);
                        chain.Present(0, DXGI_PRESENT(0)).unwrap();
                    }
                    Self::OpenGl(dc, _) => {
                        glClearColor(shade, 0.1, 0.2, 1.0);
                        glClear(GL_COLOR_BUFFER_BIT);
                        SwapBuffers(*dc).unwrap();
                    }
                }
            }
            n += 1;
            let next = Duration::from_secs_f64(n as f64 / fps);
            while start.elapsed() < next {
                super::pump();
                std::thread::sleep(Duration::from_micros(500));
            }
        }
        n as f64 / start.elapsed().as_secs_f64()
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        if let Self::OpenGl(_, gl) = self {
            unsafe {
                let _ = wglMakeCurrent(HDC::default(), HGLRC::default());
                let _ = wglDeleteContext(*gl);
            }
        }
    }
}
