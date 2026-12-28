use std::ffi::{CStr, c_char, c_void};
use std::path::Path;

use libloading::Library;

use super::{GpuSample, capacity_note};

#[derive(Default)]
pub(super) struct Gpu {
    driver: std::sync::OnceLock<Option<Nvml>>,
}

impl Gpu {
    pub(super) fn usage(&self) -> GpuSample {
        let driver = self.driver.get_or_init(|| Nvml::open("libnvidia-ml.so.1"));
        busiest(
            Path::new("/sys/class/drm"),
            driver.as_ref().and_then(Nvml::busiest),
        )
    }
}

fn sample(percent: u32, name: &str, memory: Option<(u64, u64)>) -> Option<GpuSample> {
    if percent > 100 {
        return None;
    }
    let capacity = memory
        .filter(|(used, total)| used <= total)
        .map(|(used, total)| capacity_note(used, total))
        .unwrap_or_default();
    let note = [name.trim(), &capacity]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    Some(GpuSample {
        used: Some(percent as f32),
        note,
    })
}

fn busiest(root: &Path, nvidia: Option<GpuSample>) -> GpuSample {
    std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|card| {
            card.file_name()
                .to_str()?
                .strip_prefix("card")?
                .parse::<u32>()
                .ok()?;
            let dir = card.path().join("device");
            let file = |key: &str| std::fs::read_to_string(dir.join(key)).ok();
            let percent = file("gpu_busy_percent")?.trim().parse().ok()?;
            let bytes = |key| file(key)?.trim().parse::<u64>().ok();
            let memory = bytes("mem_info_vram_used").zip(bytes("mem_info_vram_total"));
            sample(
                percent,
                &file("product_name").unwrap_or_else(|| "AMD".into()),
                memory,
            )
        })
        .chain(nvidia)
        .max_by(|a, b| {
            a.used
                .unwrap_or_default()
                .total_cmp(&b.used.unwrap_or_default())
        })
        .unwrap_or_default()
}

type Device = *mut c_void;

#[repr(C)]
#[derive(Default)]
struct Utilization {
    gpu: u32,
    memory: u32,
}

#[repr(C)]
#[derive(Default)]
struct Memory {
    total: u64,
    free: u64,
    used: u64,
}

struct Nvml {
    _library: Library,
    shutdown: unsafe extern "C" fn() -> i32,
    count: unsafe extern "C" fn(*mut u32) -> i32,
    device: unsafe extern "C" fn(u32, *mut Device) -> i32,
    usage: unsafe extern "C" fn(Device, *mut Utilization) -> i32,
    name: unsafe extern "C" fn(Device, *mut c_char, u32) -> i32,
    memory: unsafe extern "C" fn(Device, *mut Memory) -> i32,
}

fn read<T: Default>(call: impl FnOnce(&mut T) -> i32) -> Option<T> {
    let mut value = T::default();
    (call(&mut value) == 0).then_some(value)
}

impl Nvml {
    fn open(path: &str) -> Option<Self> {
        // SAFETY: the system NVML library exports these C signatures. Resolve
        // everything before init and retain the library through shutdown.
        unsafe {
            let lib = Library::new(path).ok()?;
            let init = *lib
                .get::<unsafe extern "C" fn() -> i32>("nvmlInit_v2")
                .ok()?;
            let shutdown = *lib.get("nvmlShutdown").ok()?;
            let count = *lib.get("nvmlDeviceGetCount_v2").ok()?;
            let device = *lib.get("nvmlDeviceGetHandleByIndex_v2").ok()?;
            let usage = *lib.get("nvmlDeviceGetUtilizationRates").ok()?;
            let name = *lib.get("nvmlDeviceGetName").ok()?;
            let memory = *lib.get("nvmlDeviceGetMemoryInfo").ok()?;
            read::<()>(|_| init())?;
            Some(Self {
                _library: lib,
                shutdown,
                count,
                device,
                usage,
                name,
                memory,
            })
        }
    }

    fn busiest(&self) -> Option<GpuSample> {
        // SAFETY: the driver is initialized, handles come from this driver
        // and the output buffers match the unversioned NVML structs.
        unsafe {
            let count = read(|out| (self.count)(out))?;
            let (percent, device) = (0..count)
                .filter_map(|index| {
                    let handle = read(|out| (self.device)(index, out))?;
                    if handle.is_null() {
                        return None;
                    }
                    let percent = read(|out| (self.usage)(handle, out))?.gpu;
                    (percent <= 100).then_some((percent, handle))
                })
                .max_by_key(|(percent, _)| *percent)?;
            let mut buf = [0u8; 128];
            let name = if (self.name)(device, buf.as_mut_ptr().cast(), buf.len() as u32) == 0 {
                CStr::from_bytes_until_nul(&buf)
                    .ok()
                    .and_then(|s| s.to_str().ok())
            } else {
                None
            };
            let memory = read(|out| (self.memory)(device, out)).map(|m| (m.used, m.total));
            sample(percent, name.unwrap_or("NVIDIA"), memory)
        }
    }
}

impl Drop for Nvml {
    fn drop(&mut self) {
        // SAFETY: each successful initialization owns one shutdown.
        unsafe {
            (self.shutdown)();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_busiest_readable_card_keeps_its_own_memory_and_name() {
        let dir = tempfile::tempdir().unwrap();
        for (card, usage) in [
            ("card0", "7"),
            ("card1", "80\n"),
            ("card2", "103"),
            ("card3", "?"),
            ("card0-HDMI-A-1", "99"),
        ] {
            let device = dir.path().join(card).join("device");
            std::fs::create_dir_all(&device).unwrap();
            std::fs::write(device.join("gpu_busy_percent"), usage).unwrap();
        }
        let device = dir.path().join("card1/device");
        for (file, value) in [
            ("product_name", "Radeon\n"),
            ("mem_info_vram_used", "1073741824"),
            ("mem_info_vram_total", "4294967296"),
        ] {
            std::fs::write(device.join(file), value).unwrap();
        }
        let sample = busiest(dir.path(), sample(60, "Other", None));
        assert_eq!(sample.used, Some(80.0));
        assert_eq!(sample.note, "Radeon · 1.0 / 4.0 GiB");
        assert_eq!(
            busiest(dir.path(), super::sample(89, "NVIDIA", None)).note,
            "NVIDIA"
        );
    }

    #[test]
    fn a_missing_library_or_failed_initialization_leaves_the_meter_unavailable() {
        assert!(Nvml::open("/missing/libnvidia-ml.so.1").is_none());
        assert!(read::<()>(|_| 9).is_none());
        assert!(sample(101, "Unknown", None).is_none());
        assert_eq!(sample(0, "GPU", Some((2, 1))).unwrap().note, "GPU");
    }
}
