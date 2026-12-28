#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_busiest_readable_card_keeps_its_own_memory_and_name() {
        let dir = tempfile::tempdir().unwrap();
        for (card, usage) in [("card0","7"), ("card1","80\n"), ("card2","103"), ("card3","?"), ("card0-HDMI-A-1","99")] {
            let device = dir.path().join(card).join("device");
            std::fs::create_dir_all(&device).unwrap();
            std::fs::write(device.join("gpu_busy_percent"), usage).unwrap();
        }
        let device = dir.path().join("card1/device");
        for (file, value) in [("product_name","Radeon\n"),("mem_info_vram_used","1073741824"),("mem_info_vram_total","4294967296")] {
            std::fs::write(device.join(file), value).unwrap();
        }
        let sample = busiest(dir.path(), sample(60, "Other", None));
        assert_eq!(sample.used, Some(80.0));
        assert_eq!(sample.note, "Radeon · 1.0 / 4.0 GiB");
        assert_eq!(busiest(dir.path(), super::sample(89, "NVIDIA", None)).note, "NVIDIA");
    }

    #[test]
    fn a_missing_library_or_failed_initialization_leaves_the_meter_unavailable() {
        assert!(Nvml::open("/missing/libnvidia-ml.so.1").is_none());
        assert!(!initialized(|| 9));
        assert!(sample(101,"Unknown", None).is_none());
        assert_eq!(sample(0,"GPU", Some((2,1))).unwrap().note,"GPU");
    }
}
