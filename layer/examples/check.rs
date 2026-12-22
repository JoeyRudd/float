//! Runs the layer in a Vulkan program with a window that is never shown, then reads the
//! frames back to see that the number is there, and that nothing else changed.
//!
//!     cargo build -p float-layer
//!     cargo run -p float-layer --example check -- target/debug/float_layer.dll

use std::error::Error;
use std::ffi::c_void;
use std::time::Instant;

use ash::{khr, vk};

#[path = "../src/shared.rs"]
#[allow(dead_code)]
mod shared;
use shared::{Picture, Shared};

const W: u32 = 640;
const H: u32 = 360;

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: isize,
        menu: isize,
        instance: isize,
        param: *const c_void,
    ) -> isize;
    fn DestroyWindow(h: isize) -> i32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> isize;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn main() -> Result<(), Box<dyn Error>> {
    let dll = std::env::args().nth(1).ok_or("give the path of float_layer.dll")?;
    let dll = std::fs::canonicalize(dll)?.display().to_string().replace(r"\\?\", "");
    let dir = std::env::temp_dir().join(format!("float-layer-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let manifest =
        include_str!("../float_layer.json").replace("float_layer.dll", &dll.replace('\\', "\\\\"));
    std::fs::write(dir.join("float_layer.json"), manifest)?;
    // Nothing is installed: only this program finds the layer, and no other ones.
    unsafe {
        std::env::set_var("VK_IMPLICIT_LAYER_PATH", &dir);
        std::env::set_var("FLOAT_LAYER_TEST", "1");
    }
    let done = unsafe { run() };
    std::fs::remove_dir_all(&dir)?;
    if done? { Ok(()) } else { Err("something is wrong".into()) }
}

unsafe fn run() -> Result<bool, Box<dyn Error>> {
    unsafe {
        let entry = ash::Entry::load()?;
        let layers = entry.enumerate_instance_layer_properties()?;
        let found = layers.iter().any(|l| l.layer_name_as_c_str() == Ok(c"VK_LAYER_FLOAT_fps"));
        println!("{} the loader finds the layer", if found { "ok  " } else { "FAIL" });
        let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_1);
        let wanted = [khr::surface::NAME.as_ptr(), khr::win32_surface::NAME.as_ptr()];
        let how = vk::InstanceCreateInfo::default()
            .application_info(&app)
            .enabled_extension_names(&wanted);
        let instance = entry.create_instance(&how, None)?;
        let module = GetModuleHandleW(std::ptr::null());
        // No WS_VISIBLE, so it never appears.
        let hwnd = CreateWindowExW(
            0,
            wide("STATIC").as_ptr(),
            wide("").as_ptr(),
            0x8000_0000,
            0,
            0,
            W as i32,
            H as i32,
            0,
            0,
            module,
            std::ptr::null(),
        );
        let surfaces = khr::surface::Instance::new(&entry, &instance);
        let how = vk::Win32SurfaceCreateInfoKHR::default().hwnd(hwnd).hinstance(module);
        let surface = khr::win32_surface::Instance::new(&entry, &instance)
            .create_win32_surface(&how, None)?;

        let gpu = instance
            .enumerate_physical_devices()?
            .into_iter()
            .max_by_key(|p| {
                instance.get_physical_device_properties(*p).device_type
                    == vk::PhysicalDeviceType::DISCRETE_GPU
            })
            .ok_or("no graphics card")?;
        let queues = [vk::DeviceQueueCreateInfo::default().queue_priorities(&[1.0])];
        let wanted = [khr::swapchain::NAME.as_ptr()];
        let how = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queues)
            .enabled_extension_names(&wanted);
        let device = instance.create_device(gpu, &how, None)?;
        let queue = device.get_device_queue(0, 0);
        let memory = instance.get_physical_device_memory_properties(gpu);
        let mut all = found;
        let mut tried = 0;
        for f in surfaces.get_physical_device_surface_formats(gpu, surface)? {
            let known = [
                vk::Format::B8G8R8A8_UNORM,
                vk::Format::R8G8B8A8_UNORM,
                vk::Format::A2B10G10R10_UNORM_PACK32,
            ];
            if !known.contains(&f.format) || f.color_space != vk::ColorSpaceKHR::SRGB_NONLINEAR {
                continue;
            }
            tried += 1;
            let t = Test { device: &device, queue, memory: &memory, surface, format: f };
            let ok = t.run(&khr::swapchain::Device::new(&instance, &device))?;
            println!("{} frame format {}", if ok { "ok  " } else { "FAIL" }, f.format.as_raw());
            all &= ok;
        }
        device.destroy_device(None);
        surfaces.destroy_surface(surface, None);
        instance.destroy_instance(None);
        DestroyWindow(hwnd);
        println!("{} closes down cleanly", if tried > 0 { "ok  " } else { "FAIL" });
        Ok(all && tried > 0)
    }
}

struct Test<'a> {
    device: &'a ash::Device,
    queue: vk::Queue,
    memory: &'a vk::PhysicalDeviceMemoryProperties,
    surface: vk::SurfaceKHR,
    format: vk::SurfaceFormatKHR,
}

impl Test<'_> {
    unsafe fn run(&self, chains: &khr::swapchain::Device) -> Result<bool, Box<dyn Error>> {
        unsafe {
            let d = self.device;
            let how = vk::SwapchainCreateInfoKHR::default()
                .surface(self.surface)
                .min_image_count(3)
                .image_format(self.format.format)
                .image_color_space(self.format.color_space)
                .image_extent(vk::Extent2D { width: W, height: H })
                .image_array_layers(1)
                .image_usage(
                    vk::ImageUsageFlags::COLOR_ATTACHMENT
                        | vk::ImageUsageFlags::TRANSFER_DST
                        | vk::ImageUsageFlags::TRANSFER_SRC,
                )
                .pre_transform(vk::SurfaceTransformFlagsKHR::IDENTITY)
                .composite_alpha(vk::CompositeAlphaFlagsKHR::OPAQUE)
                .present_mode(vk::PresentModeKHR::FIFO)
                .clipped(true);
            let chain = chains.create_swapchain(&how, None)?;
            let images = chains.get_swapchain_images(chain)?;
            let pool = d.create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )?;
            let commands = d.allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(pool)
                    .command_buffer_count(1),
            )?[0];
            let (got, fence) = (
                d.create_fence(&Default::default(), None)?,
                d.create_fence(&Default::default(), None)?,
            );
            let buffer = d.create_buffer(
                &vk::BufferCreateInfo::default()
                    .size((W * H * 4) as u64)
                    .usage(vk::BufferUsageFlags::TRANSFER_DST),
                None,
            )?;
            let needs = d.get_buffer_memory_requirements(buffer);
            let want =
                vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
            let kind = (0..self.memory.memory_type_count)
                .find(|i| {
                    needs.memory_type_bits >> i & 1 == 1
                        && self.memory.memory_types[*i as usize].property_flags.contains(want)
                })
                .ok_or("no memory")?;
            let how = vk::MemoryAllocateInfo::default()
                .allocation_size(needs.size)
                .memory_type_index(kind);
            let memory = d.allocate_memory(&how, None)?;
            d.bind_buffer_memory(buffer, memory, 0)?;
            let at = d.map_memory(memory, 0, vk::WHOLE_SIZE, Default::default())?.cast::<u32>();
            let range = vk::ImageSubresourceRange::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .level_count(1)
                .layer_count(1);

            // Shows one frame. With `look`, first copies out what this image showed before.
            let mut shown = vec![false; images.len()];
            let mut frame = |clear: bool, look: bool| -> Result<bool, vk::Result> {
                let (i, _) =
                    chains.acquire_next_image(chain, u64::MAX, vk::Semaphore::null(), got)?;
                d.wait_for_fences(&[got], true, u64::MAX)?;
                d.reset_fences(&[got])?;
                let image = images[i as usize];
                let old = shown[i as usize];
                let (before, first) =
                    (vk::ImageLayout::PRESENT_SRC_KHR, vk::ImageLayout::UNDEFINED);
                d.begin_command_buffer(commands, &Default::default())?;
                let turn = |from, to| {
                    let all = vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE;
                    let b = [vk::ImageMemoryBarrier::default()
                        .old_layout(from)
                        .new_layout(to)
                        .src_access_mask(all)
                        .dst_access_mask(all)
                        .image(image)
                        .subresource_range(range)];
                    let any = vk::PipelineStageFlags::ALL_COMMANDS;
                    d.cmd_pipeline_barrier(commands, any, any, Default::default(), &[], &[], &b);
                };
                let looked = look && old;
                if looked {
                    turn(before, vk::ImageLayout::TRANSFER_SRC_OPTIMAL);
                    let region = [vk::BufferImageCopy::default()
                        .image_subresource(
                            vk::ImageSubresourceLayers::default()
                                .aspect_mask(vk::ImageAspectFlags::COLOR)
                                .layer_count(1),
                        )
                        .image_extent(vk::Extent3D { width: W, height: H, depth: 1 })];
                    let layout = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
                    d.cmd_copy_image_to_buffer(commands, image, layout, buffer, &region);
                    turn(layout, before);
                }
                if clear {
                    let to = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
                    turn(if old { before } else { first }, to);
                    let colour = vk::ClearColorValue { float32: [1.0, 0.0, 0.0, 1.0] };
                    d.cmd_clear_color_image(commands, image, to, &colour, &[range]);
                    turn(to, before);
                }
                d.end_command_buffer(commands)?;
                let c = [commands];
                d.queue_submit(
                    self.queue,
                    &[vk::SubmitInfo::default().command_buffers(&c)],
                    fence,
                )?;
                d.wait_for_fences(&[fence], true, u64::MAX)?;
                d.reset_fences(&[fence])?;
                shown[i as usize] = true;
                let (c, i) = ([chain], [i]);
                let how = vk::PresentInfoKHR::default().swapchains(&c).image_indices(&i);
                chains.queue_present(self.queue, &how)?;
                Ok(looked)
            };
            let mut seen = || -> Result<Vec<u32>, vk::Result> {
                for _ in 0..8 {
                    frame(true, false)?;
                }
                while !frame(true, true)? {}
                Ok(std::slice::from_raw_parts(at, (W * H) as usize).to_vec())
            };

            // Red all over without Float.
            let plain = seen()?;
            let red = plain[0];
            let mut ok = plain.iter().all(|p| *p == red);
            println!("     without Float: all red {ok}");

            // A pill-shaped picture, with one odd pixel to catch mirroring.
            let (w, h, top, side) = (46u32, 26u32, 11u32, 9u32);
            let mut pixels = vec![0xff00_ff00u32; (w * h) as usize];
            for x in [0, 1, w - 2, w - 1] {
                pixels[x as usize] = 0x4000_ff00;
            }
            pixels[(5 * w + 7) as usize] = 0xff00_00ff;
            let float = Shared::create(Shared::NAME).ok_or("no shared memory")?;
            float.write(
                std::process::id(),
                &Picture { width: w, height: h, top, side, right: true, pixels },
            );
            // The layer looks for Float every 120 frames. `seen` shows nine or more.
            for _ in 0..15 {
                seen()?;
            }
            float.beat();
            let with = seen()?;
            let left = W - side - w;
            let mut wrong = 0;
            for y in 0..H {
                for x in 0..W {
                    let p = with[(y * W + x) as usize];
                    let (px, py) = (x.wrapping_sub(left), y.wrapping_sub(top));
                    let inside = px < w && py < h && !(py == 0 && (px < 2 || px >= w - 2));
                    wrong += usize::from((p != red) != inside);
                }
            }
            let (odd, usual) = (
                with[((top + 5) * W + left + 7) as usize],
                with[((top + 6) * W + left + 7) as usize],
            );
            println!("     with Float: {wrong} pixels wrong, green {usual:#x}, blue {odd:#x}");
            ok &= wrong == 0 && odd != usual;

            // Float says nothing any more: the number goes.
            std::thread::sleep(std::time::Duration::from_millis(3200));
            let gone = seen()?.iter().all(|p| *p == red);
            println!("     after Float is gone: all red {gone}");
            ok &= gone;
            let signed = Shared::open(&shared::sign(std::process::id())).is_some();
            println!("     leaves its mark for Float: {signed}");
            ok &= signed;

            d.device_wait_idle()?;
            let t = Instant::now();
            chains.destroy_swapchain(chain, None);
            println!("     closing took {} ms", t.elapsed().as_millis());
            d.destroy_buffer(buffer, None);
            d.free_memory(memory, None);
            d.destroy_fence(got, None);
            d.destroy_fence(fence, None);
            d.destroy_command_pool(pool, None);
            Ok(ok)
        }
    }
}
