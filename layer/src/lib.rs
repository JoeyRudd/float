//! A Vulkan layer that puts Float's FPS number into a game's own frames.
//!
//! Shelved: Float no longer sends it a picture.
//!
//! Layers are Vulkan's own way to add something between a game and the driver. The
//! number becomes part of the frame, so Windows sees one picture and variable refresh
//! rate keeps working, which no window over the game managed at high refresh rates.
//!
//! It only copies a small finished picture from Float into each frame, just before the
//! frame is shown. It never reads the game's memory or its frames, and in any program
//! that isn't on the list it steps aside.

// Vulkan calls everything here from other languages. A panic would take the game down,
// so nothing may panic: anything unexpected means the frame goes on untouched.
#![allow(clippy::missing_safety_doc, clippy::missing_transmute_annotations)]

mod draw;
// Writing is for Float.
#[allow(dead_code)]
mod shared;

use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_void};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use ash::vk::{self, Handle};

use draw::{Device, Swapchain};

/// The games this works in.
const GAMES: [&str; 1] = ["rdr2.exe"];

fn wanted() -> bool {
    static WANTED: OnceLock<bool> = OnceLock::new();
    *WANTED.get_or_init(|| {
        if std::env::var_os("FLOAT_LAYER_TEST").is_some() {
            return true;
        }
        let exe = std::env::current_exe().unwrap_or_default();
        let name = exe.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        GAMES.contains(&name.as_str())
    })
}

type SetLoaderData = unsafe extern "system" fn(vk::Device, *mut c_void) -> vk::Result;

/// The next layer down, or the driver.
#[repr(C)]
struct InstanceLink {
    next: *mut InstanceLink,
    instance_proc: vk::PFN_vkGetInstanceProcAddr,
    physical_proc: *const c_void,
}

#[repr(C)]
struct DeviceLink {
    next: *mut DeviceLink,
    instance_proc: vk::PFN_vkGetInstanceProcAddr,
    device_proc: vk::PFN_vkGetDeviceProcAddr,
}

/// What the loader hides in the `p_next` chain when something is created.
#[repr(C)]
struct LoaderInfo {
    kind: vk::StructureType,
    next: *mut LoaderInfo,
    function: u32,
    data: *mut c_void,
}

const LINK: u32 = 0;
const SET_DATA: u32 = 1;

unsafe fn loader_info(
    mut at: *const c_void,
    kind: vk::StructureType,
    function: u32,
) -> Option<&'static mut LoaderInfo> {
    while !at.is_null() {
        let info = unsafe { &mut *at.cast_mut().cast::<LoaderInfo>() };
        if info.kind == kind && info.function == function {
            return Some(info);
        }
        at = info.next.cast();
    }
    None
}

#[derive(Clone, Copy)]
struct Instance {
    handle: vk::Instance,
    proc: vk::PFN_vkGetInstanceProcAddr,
}

#[derive(Default)]
struct State {
    instances: HashMap<usize, Instance>,
    devices: HashMap<usize, Device>,
    swapchains: HashMap<vk::SwapchainKHR, Swapchain>,
}

fn state() -> MutexGuard<'static, State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(Mutex::default).lock().unwrap_or_else(PoisonError::into_inner)
}

/// Everything made from one instance or device starts with the same pointer.
unsafe fn key(handle: u64) -> usize {
    unsafe { *(handle as *const usize) }
}

#[repr(C)]
pub struct Negotiate {
    kind: u32,
    next: *mut c_void,
    version: u32,
    instance_proc: Option<vk::PFN_vkGetInstanceProcAddr>,
    device_proc: Option<vk::PFN_vkGetDeviceProcAddr>,
    physical_proc: *const c_void,
}

/// The one function the loader looks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkNegotiateLoaderLayerInterfaceVersion(
    n: *mut Negotiate,
) -> vk::Result {
    let Some(n) = (unsafe { n.as_mut() }) else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    if n.version < 2 {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    }
    n.version = 2;
    n.instance_proc = Some(instance_proc);
    n.device_proc = Some(device_proc);
    n.physical_proc = std::ptr::null();
    vk::Result::SUCCESS
}

macro_rules! ours {
    ($name:expr, $($vk:literal => $f:expr => $t:ty),+ $(,)?) => {
        match $name {
            $($vk => {
                let f: $t = $f;
                Some(unsafe { std::mem::transmute::<$t, unsafe extern "system" fn()>(f) })
            })+
            _ => None,
        }
    };
}

fn device_function(name: &[u8]) -> vk::PFN_vkVoidFunction {
    ours!(name,
        b"vkGetDeviceProcAddr" => device_proc => vk::PFN_vkGetDeviceProcAddr,
        b"vkDestroyDevice" => destroy_device => vk::PFN_vkDestroyDevice,
        b"vkGetDeviceQueue" => get_queue => vk::PFN_vkGetDeviceQueue,
        b"vkGetDeviceQueue2" => get_queue2 => vk::PFN_vkGetDeviceQueue2,
        b"vkCreateSwapchainKHR" => create_swapchain => vk::PFN_vkCreateSwapchainKHR,
        b"vkDestroySwapchainKHR" => destroy_swapchain => vk::PFN_vkDestroySwapchainKHR,
        b"vkQueuePresentKHR" => present => vk::PFN_vkQueuePresentKHR,
    )
}

unsafe extern "system" fn instance_proc(
    instance: vk::Instance,
    name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    let text = unsafe { CStr::from_ptr(name) }.to_bytes();
    let own = ours!(text,
        b"vkGetInstanceProcAddr" => instance_proc => vk::PFN_vkGetInstanceProcAddr,
        b"vkCreateInstance" => create_instance => vk::PFN_vkCreateInstance,
        b"vkDestroyInstance" => destroy_instance => vk::PFN_vkDestroyInstance,
        b"vkCreateDevice" => create_device => vk::PFN_vkCreateDevice,
    );
    if own.is_some() {
        return own;
    }
    if wanted()
        && let Some(f) = device_function(text)
    {
        return Some(f);
    }
    if instance == vk::Instance::null() {
        return None;
    }
    let next = state().instances.get(&unsafe { key(instance.as_raw()) }).copied()?;
    unsafe { (next.proc)(instance, name) }
}

unsafe extern "system" fn device_proc(
    device: vk::Device,
    name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    let (next, ours) = {
        let s = state();
        let d = s.devices.get(&unsafe { key(device.as_raw()) })?;
        (d.proc, d.drawing())
    };
    // Only offer what the game would have had without us.
    let theirs = unsafe { next(device, name) }?;
    let text = unsafe { CStr::from_ptr(name) }.to_bytes();
    let always = matches!(text, b"vkGetDeviceProcAddr" | b"vkDestroyDevice");
    if ours || always { device_function(text).or(Some(theirs)) } else { Some(theirs) }
}

unsafe extern "system" fn create_instance(
    info: *const vk::InstanceCreateInfo<'_>,
    alloc: *const vk::AllocationCallbacks<'_>,
    out: *mut vk::Instance,
) -> vk::Result {
    unsafe {
        let kind = vk::StructureType::LOADER_INSTANCE_CREATE_INFO;
        let Some(chain) = loader_info((*info).p_next, kind, LINK) else {
            return vk::Result::ERROR_INITIALIZATION_FAILED;
        };
        let link = &*chain.data.cast::<InstanceLink>();
        let next = link.instance_proc;
        chain.data = link.next.cast();
        let Some(create) = next(vk::Instance::null(), c"vkCreateInstance".as_ptr()) else {
            return vk::Result::ERROR_INITIALIZATION_FAILED;
        };
        let create: vk::PFN_vkCreateInstance = std::mem::transmute(create);
        let done = create(info, alloc, out);
        if done == vk::Result::SUCCESS {
            let new = Instance { handle: *out, proc: next };
            state().instances.insert(key((*out).as_raw()), new);
        }
        done
    }
}

unsafe extern "system" fn destroy_instance(
    instance: vk::Instance,
    alloc: *const vk::AllocationCallbacks<'_>,
) {
    if instance == vk::Instance::null() {
        return;
    }
    unsafe {
        let Some(old) = state().instances.remove(&key(instance.as_raw())) else { return };
        if let Some(f) = (old.proc)(instance, c"vkDestroyInstance".as_ptr()) {
            std::mem::transmute::<_, vk::PFN_vkDestroyInstance>(f)(instance, alloc);
        }
    }
}

unsafe extern "system" fn create_device(
    physical: vk::PhysicalDevice,
    info: *const vk::DeviceCreateInfo<'_>,
    alloc: *const vk::AllocationCallbacks<'_>,
    out: *mut vk::Device,
) -> vk::Result {
    const FAILED: vk::Result = vk::Result::ERROR_INITIALIZATION_FAILED;
    unsafe {
        let kind = vk::StructureType::LOADER_DEVICE_CREATE_INFO;
        let Some(chain) = loader_info((*info).p_next, kind, LINK) else { return FAILED };
        let set_data = loader_info((*info).p_next, kind, SET_DATA)
            .map(|i| std::mem::transmute::<*mut c_void, SetLoaderData>(i.data));
        let link = &*chain.data.cast::<DeviceLink>();
        let (next_instance, next_device) = (link.instance_proc, link.device_proc);
        chain.data = link.next.cast();

        let Some(instance) = state().instances.get(&key(physical.as_raw())).copied() else {
            return FAILED;
        };
        let Some(create) = next_instance(instance.handle, c"vkCreateDevice".as_ptr()) else {
            return FAILED;
        };
        let create: vk::PFN_vkCreateDevice = std::mem::transmute(create);
        let done = create(physical, info, alloc, out);
        if done == vk::Result::SUCCESS {
            let find = |name: &CStr| next_instance(instance.handle, name.as_ptr());
            let set_data = set_data.filter(|_| wanted());
            let new = Device::new(*out, physical, next_device, find, set_data);
            state().devices.insert(key((*out).as_raw()), new);
        }
        done
    }
}

unsafe extern "system" fn destroy_device(
    device: vk::Device,
    alloc: *const vk::AllocationCallbacks<'_>,
) {
    if device == vk::Device::null() {
        return;
    }
    unsafe {
        let Some(old) = state().devices.remove(&key(device.as_raw())) else { return };
        if let Some(f) = (old.proc)(device, c"vkDestroyDevice".as_ptr()) {
            std::mem::transmute::<_, vk::PFN_vkDestroyDevice>(f)(device, alloc);
        }
    }
}

unsafe extern "system" fn get_queue(d: vk::Device, family: u32, i: u32, out: *mut vk::Queue) {
    let mut s = state();
    if let Some(device) = s.devices.get_mut(&unsafe { key(d.as_raw()) })
        && let Some(f) = unsafe { (device.proc)(d, c"vkGetDeviceQueue".as_ptr()) }
    {
        unsafe {
            std::mem::transmute::<_, vk::PFN_vkGetDeviceQueue>(f)(d, family, i, out);
            device.queues.insert(*out, family);
        }
    }
}

unsafe extern "system" fn get_queue2(
    d: vk::Device,
    info: *const vk::DeviceQueueInfo2<'_>,
    out: *mut vk::Queue,
) {
    let mut s = state();
    if let Some(device) = s.devices.get_mut(&unsafe { key(d.as_raw()) })
        && let Some(f) = unsafe { (device.proc)(d, c"vkGetDeviceQueue2".as_ptr()) }
    {
        unsafe {
            std::mem::transmute::<_, vk::PFN_vkGetDeviceQueue2>(f)(d, info, out);
            device.queues.insert(*out, (*info).queue_family_index);
        }
    }
}

unsafe extern "system" fn create_swapchain(
    d: vk::Device,
    info: *const vk::SwapchainCreateInfoKHR<'_>,
    alloc: *const vk::AllocationCallbacks<'_>,
    out: *mut vk::SwapchainKHR,
) -> vk::Result {
    let mut s = state();
    let Some(device) = s.devices.get(&unsafe { key(d.as_raw()) }) else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let Some(f) = &device.vk else { return vk::Result::ERROR_INITIALIZATION_FAILED };
    unsafe {
        // Ask for frames that can be copied into. If that isn't possible, do without.
        let mut changed = *info;
        changed.image_usage |= vk::ImageUsageFlags::TRANSFER_DST;
        if device.can_copy_into(&changed)
            && (f.create_swapchain)(d, &changed, alloc, out) == vk::Result::SUCCESS
        {
            if let Some(new) = Swapchain::new(device, *out, &changed) {
                s.swapchains.insert(*out, new);
            }
            return vk::Result::SUCCESS;
        }
        (f.create_swapchain)(d, info, alloc, out)
    }
}

unsafe extern "system" fn destroy_swapchain(
    d: vk::Device,
    swapchain: vk::SwapchainKHR,
    alloc: *const vk::AllocationCallbacks<'_>,
) {
    let mut s = state();
    let old = s.swapchains.remove(&swapchain);
    if let Some(device) = s.devices.get(&unsafe { key(d.as_raw()) })
        && let Some(f) = &device.vk
    {
        if let Some(old) = old {
            unsafe { old.destroy(f) };
        }
        unsafe { (f.destroy_swapchain)(d, swapchain, alloc) };
    }
}

unsafe extern "system" fn present(
    queue: vk::Queue,
    info: *const vk::PresentInfoKHR<'_>,
) -> vk::Result {
    let (next, drawn) = {
        let mut s = state();
        let State { devices, swapchains, .. } = &mut *s;
        let Some(device) = devices.get(&unsafe { key(queue.as_raw()) }) else {
            return vk::Result::ERROR_DEVICE_LOST;
        };
        let Some(f) = &device.vk else { return vk::Result::ERROR_DEVICE_LOST };
        let i = unsafe { &*info };
        // Games show one picture at a time.
        let drawn = if i.swapchain_count == 1 {
            swapchains
                .get_mut(&unsafe { *i.p_swapchains })
                .and_then(|c| unsafe { c.draw(device, f, queue, i) })
        } else {
            None
        };
        (f.queue_present, drawn)
    };
    match drawn {
        // The frame may be shown once the number is in it.
        Some(ready) => {
            let mut changed = unsafe { *info };
            changed.wait_semaphore_count = 1;
            changed.p_wait_semaphores = &ready;
            unsafe { next(queue, &changed) }
        }
        None => unsafe { next(queue, info) },
    }
}
