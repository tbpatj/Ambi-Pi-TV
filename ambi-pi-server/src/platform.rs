pub fn is_raspberry_pi() -> bool {
    #[cfg(target_os = "linux")]
    {
        const PATHS: [&str; 2] = [
            "/proc/device-tree/model",
            "/sys/firmware/devicetree/base/model",
        ];
        for path in PATHS {
            if let Ok(model) = std::fs::read_to_string(path) {
                if model.contains("Raspberry Pi") {
                    return true;
                }
            }
        }
        false
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

pub fn hardware_enabled() -> bool {
    cfg!(all(feature = "rpi", target_os = "linux")) && is_raspberry_pi()
}
