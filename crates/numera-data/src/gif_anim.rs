//! Animated GIFs of figures (`saveas(gcf, "anim.gif")` after `movie`): the frames come as PNG bytes
//! from the figure exporter and are encoded here, where the image codecs are (numera-core has none).

use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, Frame, ImageFormat};

/// PNG frames as one animated GIF, `delay_ms` per frame, `repeat` times (0: for ever).
pub fn encode(frames: &[Vec<u8>], delay_ms: u32, repeat: u16) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut enc = GifEncoder::new_with_speed(&mut out, 10);
        enc.set_repeat(if repeat == 0 { Repeat::Infinite } else { Repeat::Finite(repeat.saturating_sub(1)) }).map_err(|e| e.to_string())?;
        let delay = Delay::from_numer_denom_ms(delay_ms, 1);
        for png in frames {
            let img = image::load_from_memory_with_format(png, ImageFormat::Png).map_err(|e| format!("a frame could not be read: {e}"))?.into_rgba8();
            enc.encode_frame(Frame::from_parts(img, 0, 0, delay)).map_err(|e| e.to_string())?;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(shade: u8) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(8, 6, image::Rgba([shade, 0, 255 - shade, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn frames_become_one_looping_gif() {
        let gif = encode(&[png(0), png(128), png(255)], 100, 0).unwrap();
        assert_eq!(&gif[..6], b"GIF89a");
        assert!(gif.windows(11).any(|w| w == b"NETSCAPE2.0"), "loops");
        // read back: three frames of 8×6, 100 ms each
        use image::AnimationDecoder;
        let frames = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(&gif)).unwrap().into_frames().collect_frames().unwrap();
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[1].buffer().dimensions(), (8, 6));
        assert_eq!(frames[1].delay().numer_denom_ms(), (100, 1));
        let p = frames[2].buffer().get_pixel(3, 3);
        assert!(p[0] > 200 && p[2] < 60, "{p:?}");
        assert!(encode(&[b"not a png".to_vec()], 100, 0).unwrap_err().contains("could not be read"));
    }
}
