//! Copying the picture into a frame. A plain copy needs no shaders, and leaves
//! everything the game set up alone.

use std::collections::HashMap;
use std::ffi::CStr;

use ash::vk::{self, Handle};

use crate::SetLoaderData;
use crate::shared::{MAX_H, MAX_W, Picture, Shared, sign};

const BYTES: u64 = (MAX_W * MAX_H * 4) as u64;
/// How often to look whether Float has been started, in frames.
const LOOK_EVERY: u32 = 120;
/// Longest wait for our own last copy, in nanoseconds. It is normally long done.
const PATIENCE: u64 = 20_000_000;

macro_rules! functions {
    ($($field:ident: $name:literal => $t:ident),+ $(,)?) => {
        pub struct Functions { $(pub $field: vk::$t),+ }
        impl Functions {
            unsafe fn load(d: vk::Device, next: vk::PFN_vkGetDeviceProcAddr) -> Option<Self> {
                unsafe {
                    Some(Self {
                        $($field: std::mem::transmute::<unsafe extern "system" fn(), vk::$t>(
                            next(d, $name.as_ptr())?,
                        )),+
                    })
                }
            }
        }
    };
}

functions! {
    create_swapchain: c"vkCreateSwapchainKHR" => PFN_vkCreateSwapchainKHR,
    destroy_swapchain: c"vkDestroySwapchainKHR" => PFN_vkDestroySwapchainKHR,
    swapchain_images: c"vkGetSwapchainImagesKHR" => PFN_vkGetSwapchainImagesKHR,
    queue_present: c"vkQueuePresentKHR" => PFN_vkQueuePresentKHR,
    queue_submit: c"vkQueueSubmit" => PFN_vkQueueSubmit,
    create_pool: c"vkCreateCommandPool" => PFN_vkCreateCommandPool,
    destroy_pool: c"vkDestroyCommandPool" => PFN_vkDestroyCommandPool,
    allocate_commands: c"vkAllocateCommandBuffers" => PFN_vkAllocateCommandBuffers,
    begin: c"vkBeginCommandBuffer" => PFN_vkBeginCommandBuffer,
    end: c"vkEndCommandBuffer" => PFN_vkEndCommandBuffer,
    barrier: c"vkCmdPipelineBarrier" => PFN_vkCmdPipelineBarrier,
    copy: c"vkCmdCopyBufferToImage" => PFN_vkCmdCopyBufferToImage,
    create_fence: c"vkCreateFence" => PFN_vkCreateFence,
    destroy_fence: c"vkDestroyFence" => PFN_vkDestroyFence,
    reset_fences: c"vkResetFences" => PFN_vkResetFences,
    wait_fences: c"vkWaitForFences" => PFN_vkWaitForFences,
    create_semaphore: c"vkCreateSemaphore" => PFN_vkCreateSemaphore,
    destroy_semaphore: c"vkDestroySemaphore" => PFN_vkDestroySemaphore,
    create_buffer: c"vkCreateBuffer" => PFN_vkCreateBuffer,
    destroy_buffer: c"vkDestroyBuffer" => PFN_vkDestroyBuffer,
    buffer_needs: c"vkGetBufferMemoryRequirements" => PFN_vkGetBufferMemoryRequirements,
    allocate: c"vkAllocateMemory" => PFN_vkAllocateMemory,
    free: c"vkFreeMemory" => PFN_vkFreeMemory,
    bind: c"vkBindBufferMemory" => PFN_vkBindBufferMemory,
    map: c"vkMapMemory" => PFN_vkMapMemory,
}

pub struct Device {
    pub handle: vk::Device,
    pub proc: vk::PFN_vkGetDeviceProcAddr,
    /// `None` when this program isn't one of ours, or can't show anything.
    pub vk: Option<Functions>,
    /// Which family each queue is from.
    pub queues: HashMap<vk::Queue, u32>,
    physical: vk::PhysicalDevice,
    memory: vk::PhysicalDeviceMemoryProperties,
    capabilities: Option<vk::PFN_vkGetPhysicalDeviceSurfaceCapabilitiesKHR>,
    set_data: Option<SetLoaderData>,
}

impl Device {
    pub unsafe fn new(
        handle: vk::Device,
        physical: vk::PhysicalDevice,
        proc: vk::PFN_vkGetDeviceProcAddr,
        find: impl Fn(&CStr) -> vk::PFN_vkVoidFunction,
        set_data: Option<SetLoaderData>,
    ) -> Self {
        let mut memory = vk::PhysicalDeviceMemoryProperties::default();
        unsafe {
            if let Some(f) = find(c"vkGetPhysicalDeviceMemoryProperties") {
                std::mem::transmute::<_, vk::PFN_vkGetPhysicalDeviceMemoryProperties>(f)(
                    physical,
                    &mut memory,
                );
            }
            let capabilities = find(c"vkGetPhysicalDeviceSurfaceCapabilitiesKHR")
                .map(|f| std::mem::transmute::<unsafe extern "system" fn(), _>(f));
            let vk = set_data.and_then(|_| Functions::load(handle, proc));
            Self {
                handle,
                proc,
                vk,
                queues: HashMap::new(),
                physical,
                memory,
                capabilities,
                set_data,
            }
        }
    }

    pub fn drawing(&self) -> bool {
        self.vk.is_some()
    }

    pub unsafe fn can_copy_into(&self, info: &vk::SwapchainCreateInfoKHR<'_>) -> bool {
        let Some(ask) = self.capabilities else { return false };
        let mut c = vk::SurfaceCapabilitiesKHR::default();
        let asked = unsafe { ask(self.physical, info.surface, &mut c) };
        asked == vk::Result::SUCCESS
            && c.supported_usage_flags.contains(vk::ImageUsageFlags::TRANSFER_DST)
            && !info.flags.contains(vk::SwapchainCreateFlagsKHR::PROTECTED)
            && info.image_array_layers == 1
            && encoder(info.image_format, info.image_color_space).is_some()
    }

    /// Memory the CPU can write and the GPU sees at once.
    fn memory_type(&self, allowed: u32) -> Option<u32> {
        let want = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        self.memory.memory_types_as_slice().iter().enumerate().find_map(|(i, t)| {
            (allowed >> i & 1 == 1 && t.property_flags.contains(want)).then_some(i as u32)
        })
    }
}

/// Turns 0xAARRGGBB into how this kind of frame stores a pixel.
type Encoder = fn(u32) -> u32;

fn encoder(format: vk::Format, space: vk::ColorSpaceKHR) -> Option<Encoder> {
    let hdr = space == vk::ColorSpaceKHR::HDR10_ST2084_EXT;
    if !hdr && space != vk::ColorSpaceKHR::SRGB_NONLINEAR {
        return None;
    }
    match format {
        vk::Format::B8G8R8A8_UNORM | vk::Format::B8G8R8A8_SRGB if !hdr => Some(|p| p | 0xff << 24),
        vk::Format::R8G8B8A8_UNORM | vk::Format::R8G8B8A8_SRGB if !hdr => {
            Some(|p| 0xff << 24 | (p & 0xff) << 16 | p & 0xff00 | p >> 16 & 0xff)
        }
        vk::Format::A2B10G10R10_UNORM_PACK32 if hdr => Some(|p| pack(p, pq, true)),
        vk::Format::A2B10G10R10_UNORM_PACK32 => Some(|p| pack(p, wider, true)),
        vk::Format::A2R10G10B10_UNORM_PACK32 if hdr => Some(|p| pack(p, pq, false)),
        vk::Format::A2R10G10B10_UNORM_PACK32 => Some(|p| pack(p, wider, false)),
        _ => None,
    }
}

fn pack(p: u32, level: fn(u32) -> u32, blue_high: bool) -> u32 {
    let [r, g, b] = [16, 8, 0].map(|s| level(p >> s & 0xff));
    let (high, low) = if blue_high { (b, r) } else { (r, b) };
    3 << 30 | high << 20 | g << 10 | low
}

/// 8 bits to 10.
fn wider(v: u32) -> u32 {
    v << 2 | v >> 6
}

/// HDR10 stores real brightness. White becomes 203 nits, as for subtitles.
fn pq(v: u32) -> u32 {
    let v = v as f32 / 255.0;
    let light = if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let y = (light * 203.0 / 10000.0).powf(0.159_301_76);
    (((0.835_937_5 + 18.851_563 * y) / (1.0 + 18.6875 * y)).powf(78.84375) * 1023.0).round() as u32
}

/// What is needed to draw into one of the frames that take turns on screen.
struct Frame {
    image: vk::Image,
    commands: vk::CommandBuffer,
    done: vk::Fence,
    ready: vk::Semaphore,
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    pixels: *mut u32,
    /// The picture these commands draw.
    turn: Option<u32>,
}

pub struct Swapchain {
    device: vk::Device,
    size: vk::Extent2D,
    encode: Encoder,
    images: Vec<vk::Image>,
    pool: vk::CommandPool,
    family: Option<u32>,
    frames: Vec<Frame>,
    /// Something went wrong. Leave this game alone from now on.
    broken: bool,
    shared: Option<Shared>,
    look: u32,
    picture: Option<(u32, Picture)>,
    /// Tells Float that the number can go in this game's frames.
    _sign: Option<Shared>,
}

// The mapped pointers are only used with the state locked.
unsafe impl Send for Swapchain {}

fn ok(r: vk::Result) -> Option<()> {
    (r == vk::Result::SUCCESS).then_some(())
}

impl Swapchain {
    pub unsafe fn new(
        device: &Device,
        handle: vk::SwapchainKHR,
        info: &vk::SwapchainCreateInfoKHR<'_>,
    ) -> Option<Self> {
        let f = device.vk.as_ref()?;
        let mut n = 0;
        let mut images;
        unsafe {
            ok((f.swapchain_images)(device.handle, handle, &mut n, std::ptr::null_mut()))?;
            images = vec![vk::Image::null(); n as usize];
            ok((f.swapchain_images)(device.handle, handle, &mut n, images.as_mut_ptr()))?;
        }
        Some(Self {
            device: device.handle,
            size: info.image_extent,
            encode: encoder(info.image_format, info.image_color_space)?,
            images,
            pool: vk::CommandPool::null(),
            family: None,
            frames: Vec::new(),
            broken: false,
            shared: None,
            look: 0,
            picture: None,
            _sign: Shared::create(&sign(std::process::id())),
        })
    }

    /// Put the number in the frame that is about to be shown. Returns what to wait for
    /// before showing it, or `None` if the frame was left alone.
    pub unsafe fn draw(
        &mut self,
        device: &Device,
        f: &Functions,
        queue: vk::Queue,
        info: &vk::PresentInfoKHR<'_>,
    ) -> Option<vk::Semaphore> {
        if self.broken {
            return None;
        }
        let turn = self.current()?;
        let family = *device.queues.get(&queue)?;
        if self.family.is_none() {
            self.family = Some(family);
            if unsafe { self.prepare(device, f, family) }.is_none() {
                self.broken = true;
            }
        }
        if self.broken || self.family != Some(family) {
            return None;
        }
        let index = unsafe { *info.p_image_indices } as usize;
        let frame = self.frames.get_mut(index)?;
        unsafe {
            ok((f.wait_fences)(self.device, 1, &frame.done, vk::TRUE, PATIENCE))?;
            if frame.turn != Some(turn) {
                frame.turn = None;
                let picture = &self.picture.as_ref()?.1;
                frame.record(f, picture, self.size, self.encode)?;
                frame.turn = Some(turn);
            }
            let stages = vec![vk::PipelineStageFlags::TRANSFER; info.wait_semaphore_count as usize];
            let submit = vk::SubmitInfo {
                wait_semaphore_count: info.wait_semaphore_count,
                p_wait_semaphores: info.p_wait_semaphores,
                p_wait_dst_stage_mask: stages.as_ptr(),
                command_buffer_count: 1,
                p_command_buffers: &frame.commands,
                signal_semaphore_count: 1,
                p_signal_semaphores: &frame.ready,
                ..Default::default()
            };
            ok((f.reset_fences)(self.device, 1, &frame.done))?;
            if (f.queue_submit)(queue, 1, &submit, frame.done) != vk::Result::SUCCESS {
                self.broken = true;
                return None;
            }
            Some(frame.ready)
        }
    }

    /// The picture Float wants shown now, if any.
    fn current(&mut self) -> Option<u32> {
        if self.shared.is_none() {
            self.look += 1;
            if self.look % LOOK_EVERY != 1 {
                return None;
            }
            self.shared = Shared::open(Shared::NAME);
        }
        let shared = self.shared.as_ref()?;
        let turn = shared.turn(std::process::id());
        match turn {
            Some(t) if self.picture.as_ref().is_none_or(|p| p.0 != t) => {
                if let Some(p) = shared.read(t) {
                    self.picture = Some((t, p));
                }
            }
            // Float is writing just now. Keep the last one for a frame.
            None if !shared.quiet(std::process::id()) => {}
            None => self.picture = None,
            _ => {}
        }
        self.picture.as_ref().map(|p| p.0)
    }

    unsafe fn prepare(&mut self, device: &Device, f: &Functions, family: u32) -> Option<()> {
        let none = std::ptr::null();
        let d = self.device;
        unsafe {
            let how = vk::CommandPoolCreateInfo {
                flags: vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER,
                queue_family_index: family,
                ..Default::default()
            };
            ok((f.create_pool)(d, &how, none, &mut self.pool))?;
            for &image in &self.images {
                let mut new = Frame {
                    image,
                    commands: vk::CommandBuffer::null(),
                    done: vk::Fence::null(),
                    ready: vk::Semaphore::null(),
                    buffer: vk::Buffer::null(),
                    memory: vk::DeviceMemory::null(),
                    pixels: std::ptr::null_mut(),
                    turn: None,
                };
                let made = new.fill(device, f, self.pool);
                // Kept either way, so that `destroy` cleans up what there is.
                self.frames.push(new);
                made?;
            }
        }
        Some(())
    }

    pub unsafe fn destroy(self, f: &Functions) {
        let none = std::ptr::null();
        let d = self.device;
        unsafe {
            for frame in &self.frames {
                if frame.done != vk::Fence::null() {
                    let _ = (f.wait_fences)(d, 1, &frame.done, vk::TRUE, 50 * PATIENCE);
                }
                (f.destroy_fence)(d, frame.done, none);
                (f.destroy_semaphore)(d, frame.ready, none);
                (f.destroy_buffer)(d, frame.buffer, none);
                (f.free)(d, frame.memory, none);
            }
            (f.destroy_pool)(d, self.pool, none);
        }
    }
}

impl Frame {
    unsafe fn fill(&mut self, device: &Device, f: &Functions, pool: vk::CommandPool) -> Option<()> {
        let none = std::ptr::null();
        let d = device.handle;
        unsafe {
            let how = vk::CommandBufferAllocateInfo {
                command_pool: pool,
                level: vk::CommandBufferLevel::PRIMARY,
                command_buffer_count: 1,
                ..Default::default()
            };
            ok((f.allocate_commands)(d, &how, &mut self.commands))?;
            // The loader has to know about handles that a layer made itself.
            ok(device.set_data?(d, self.commands.as_raw() as *mut _))?;
            let how =
                vk::FenceCreateInfo { flags: vk::FenceCreateFlags::SIGNALED, ..Default::default() };
            ok((f.create_fence)(d, &how, none, &mut self.done))?;
            let how = vk::SemaphoreCreateInfo::default();
            ok((f.create_semaphore)(d, &how, none, &mut self.ready))?;
            let how = vk::BufferCreateInfo {
                size: BYTES,
                usage: vk::BufferUsageFlags::TRANSFER_SRC,
                ..Default::default()
            };
            ok((f.create_buffer)(d, &how, none, &mut self.buffer))?;
            let mut needs = vk::MemoryRequirements::default();
            (f.buffer_needs)(d, self.buffer, &mut needs);
            let how = vk::MemoryAllocateInfo {
                allocation_size: needs.size,
                memory_type_index: device.memory_type(needs.memory_type_bits)?,
                ..Default::default()
            };
            ok((f.allocate)(d, &how, none, &mut self.memory))?;
            ok((f.bind)(d, self.buffer, self.memory, 0))?;
            let mut at = std::ptr::null_mut();
            ok((f.map)(d, self.memory, 0, BYTES, vk::MemoryMapFlags::empty(), &mut at))?;
            self.pixels = at.cast();
        }
        Some(())
    }

    unsafe fn record(
        &self,
        f: &Functions,
        p: &Picture,
        size: vk::Extent2D,
        encode: Encoder,
    ) -> Option<()> {
        let left =
            if p.right { size.width.checked_sub(p.side.checked_add(p.width)?)? } else { p.side };
        let fits =
            left.checked_add(p.width)? <= size.width && p.top.checked_add(p.height)? <= size.height;
        if !fits {
            return None;
        }
        let layers = vk::ImageSubresourceLayers {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            layer_count: 1,
            ..Default::default()
        };
        let mut rows = Vec::with_capacity(p.height as usize);
        for (y, row) in p.pixels.chunks_exact(p.width as usize).enumerate() {
            // Only the solid part. A copy can't mix with what is underneath.
            let solid = |v: &u32| v >> 24 >= 250;
            let (Some(a), Some(b)) = (row.iter().position(solid), row.iter().rposition(solid))
            else {
                continue;
            };
            let at = y * p.width as usize;
            for (x, v) in row.iter().enumerate() {
                unsafe { self.pixels.add(at + x).write(encode(*v)) };
            }
            rows.push(vk::BufferImageCopy {
                buffer_offset: ((at + a) * 4) as u64,
                image_subresource: layers,
                image_offset: vk::Offset3D {
                    x: (left as usize + a) as i32,
                    y: (p.top as usize + y) as i32,
                    z: 0,
                },
                image_extent: vk::Extent3D { width: (b - a + 1) as u32, height: 1, depth: 1 },
                ..Default::default()
            });
        }
        let range = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            level_count: 1,
            layer_count: 1,
            ..Default::default()
        };
        let (show, copy) =
            (vk::ImageLayout::PRESENT_SRC_KHR, vk::ImageLayout::TRANSFER_DST_OPTIMAL);
        let write = vk::AccessFlags::TRANSFER_WRITE;
        let empty = vk::AccessFlags::empty();
        let turn_into = |from, to, before, after| vk::ImageMemoryBarrier {
            src_access_mask: before,
            dst_access_mask: after,
            old_layout: from,
            new_layout: to,
            src_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
            dst_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
            image: self.image,
            subresource_range: range,
            ..Default::default()
        };
        let transfer = vk::PipelineStageFlags::TRANSFER;
        let bottom = vk::PipelineStageFlags::BOTTOM_OF_PIPE;
        let (no_flags, null) = (vk::DependencyFlags::empty(), std::ptr::null());
        let c = self.commands;
        unsafe {
            ok((f.begin)(c, &vk::CommandBufferBeginInfo::default()))?;
            let first = turn_into(show, copy, empty, write);
            (f.barrier)(c, transfer, transfer, no_flags, 0, null, 0, null.cast(), 1, &first);
            if !rows.is_empty() {
                (f.copy)(c, self.buffer, self.image, copy, rows.len() as u32, rows.as_ptr());
            }
            let last = turn_into(copy, show, write, empty);
            (f.barrier)(c, transfer, bottom, no_flags, 0, null, 0, null.cast(), 1, &last);
            ok((f.end)(c))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_channels_in_place() {
        let of = |f| encoder(f, vk::ColorSpaceKHR::SRGB_NONLINEAR).unwrap()(0x00_ff_80_00);
        assert_eq!(of(vk::Format::B8G8R8A8_UNORM), 0xffff8000);
        assert_eq!(of(vk::Format::R8G8B8A8_UNORM), 0xff0080ff);
        assert_eq!(of(vk::Format::A2B10G10R10_UNORM_PACK32), 3 << 30 | 514 << 10 | 1023);
        assert_eq!(of(vk::Format::A2R10G10B10_UNORM_PACK32), 3 << 30 | 1023 << 20 | 514 << 10);
    }

    #[test]
    fn hdr_white_is_203_nits() {
        // 203 nits is 58% of the HDR10 scale.
        assert_eq!(pq(0), 0);
        assert!((pq(255) as i32 - 594).abs() <= 1, "{}", pq(255));
    }

    #[test]
    fn leaves_unknown_frames_alone() {
        let srgb = vk::ColorSpaceKHR::SRGB_NONLINEAR;
        assert!(encoder(vk::Format::R16G16B16A16_SFLOAT, srgb).is_none());
        let other = vk::ColorSpaceKHR::EXTENDED_SRGB_LINEAR_EXT;
        assert!(encoder(vk::Format::B8G8R8A8_UNORM, other).is_none());
    }
}
