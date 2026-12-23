//! A stand-in game: a fullscreen window that shows DirectX 11 frames at a steady rate.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::core::{BOOL, Interface, Result};

pub struct Game(IDXGISwapChain, ID3D11DeviceContext, ID3D11RenderTargetView);

impl Drop for Game {
    fn drop(&mut self) {
        // A swap chain must not be let go of while it owns the screen.
        let _ = unsafe { self.0.SetFullscreenState(false, None) };
    }
}

impl Game {
    /// Shows frames the way newer borderless games do, which lets Windows send them
    /// straight to the screen.
    pub fn flip(hwnd: HWND) -> Result<Self> {
        Self::new(hwnd, false)
    }

    /// `exclusive` asks Windows for the whole screen, as "Fullscreen" does in many games.
    pub fn new(hwnd: HWND, exclusive: bool) -> Result<Self> {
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
            // Don't queue frames, so the delay is only what Windows adds.
            device.cast::<IDXGIDevice1>()?.SetMaximumFrameLatency(1)?;
            if exclusive {
                chain.SetFullscreenState(true, None)?;
                let flags = DXGI_SWAP_CHAIN_FLAG(how.Flags as i32);
                chain.ResizeBuffers(0, 0, 0, DXGI_FORMAT_UNKNOWN, flags)?;
            }
            let back: ID3D11Texture2D = chain.GetBuffer(0)?;
            let mut view = None;
            device.CreateRenderTargetView(&back, None, Some(&mut view))?;
            Ok(Self(chain.cast()?, context.unwrap(), view.unwrap()))
        }
    }

    pub fn is_exclusive(&self) -> bool {
        let mut on = BOOL(0);
        unsafe { self.0.GetFullscreenState(Some(&mut on), None).is_ok() && on.as_bool() }
    }

    /// How long frames took from being handed over to reaching the screen, in ms, sorted.
    pub fn delays(&self, secs: f64) -> Vec<f64> {
        let Self(chain, context, view) = self;
        let (mut sent, mut out) = (HashMap::new(), Vec::new());
        let mut rate = 0;
        let _ = unsafe { QueryPerformanceFrequency(&mut rate) };
        let start = Instant::now();
        while start.elapsed().as_secs_f64() < secs {
            unsafe {
                context.OMSetRenderTargets(Some(&[Some(view.clone())]), None);
                context.ClearRenderTargetView(view, &[0.1, 0.1, 0.2, 1.0]);
                let mut now = 0;
                let _ = QueryPerformanceCounter(&mut now);
                if chain.Present(1, DXGI_PRESENT(0)).is_err() {
                    break;
                }
                sent.insert(chain.GetLastPresentCount().unwrap_or(0), now);
                let mut about = DXGI_FRAME_STATISTICS::default();
                if chain.GetFrameStatistics(&mut about).is_ok()
                    && let Some(then) = sent.remove(&about.PresentCount)
                {
                    out.push((about.SyncQPCTime - then) as f64 * 1000.0 / rate as f64);
                }
            }
            super::pump();
        }
        out.sort_by(f64::total_cmp);
        out
    }

    /// How Windows brought the frames to the screen while playing: mixed with the rest of
    /// the desktop, on a layer of their own, neither, or failed. Then how many had no answer.
    pub fn paths(&self, fps: f64, secs: f64) -> [u32; 5] {
        let Self(chain, context, view) = self;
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
}
