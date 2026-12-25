pub struct Icon {
    pub rgba: Vec<u8>,
    pub pixels: u32,
}

#[cfg(not(target_os = "macos"))]
pub fn icon() -> Icon {
    Icon {
        rgba: include_bytes!("icons/color-64.rgba").to_vec(),
        pixels: 64,
    }
}

#[cfg(target_os = "macos")]
pub fn icon() -> Icon {
    Icon {
        rgba: include_bytes!("icons/shape-36.rgba").to_vec(),
        pixels: 36,
    }
}
