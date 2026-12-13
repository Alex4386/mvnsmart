//! PNG frame dumps.

use std::io::BufWriter;
use std::path::Path;

/// Writes an RGBA top-down frame as an 8-bit RGBA PNG, creating the directory if needed.
pub fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let need = width as usize * height as usize * 4;
    if rgba.len() < need {
        return Err(format!("frame is {} bytes, {width}x{height} needs {need}", rgba.len()));
    }
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let f = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(BufWriter::new(f), width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(&rgba[..need]).map_err(|e| e.to_string())?;
    w.finish().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn writes_png() {
        let dir = std::env::temp_dir().join(format!("wince-run-png-{}", std::process::id()));
        let p = dir.join("f.png");
        super::write_png(&p, 2, 2, &[255; 16]).unwrap();
        let b = std::fs::read(&p).unwrap();
        assert_eq!(&b[1..4], b"PNG");
        assert!(super::write_png(&p, 4, 4, &[0; 4]).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
