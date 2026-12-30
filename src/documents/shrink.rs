//! Makes the pictures of one read small enough to send. Only the hosted "kwant AI" account needs
//! it ([`super::reader::ApiReader::for_gateway`]): its gateway takes a smaller request than the
//! providers do. The stored file is never touched; only the copy in the request is.
//!
//! A picture is decoded at most once, one picture at a time on this server, off the async threads,
//! and only when its header says it is at most [`MAX_PIXELS`]: a small file can claim a huge
//! picture.

use super::reader::Page;
use image::ImageDecoder;

/// The longest side a picture is sent with; a model sees no more than this anyway.
const LONGEST_SIDE: u32 = 1_568;
/// The sides tried in turn, when lower quality alone isn't enough.
const SIDES: [u32; 4] = [LONGEST_SIDE, 1_176, 784, 392];
/// The JPEG qualities tried in turn at each side.
const QUALITIES: [u8; 3] = [85, 70, 50];
/// The longest side a provider takes a picture with, however small its file.
const MAX_SIDE: u32 = 8_000;
/// The largest picture that is decoded: a 48-megapixel phone photo fits.
const MAX_PIXELS: u64 = 50_000_000;
/// The most memory a decoded picture may take.
const MAX_DECODED_BYTES: u64 = 256 * 1024 * 1024;

/// How long `bytes` bytes are as base64.
fn base64_len(bytes: usize) -> usize {
    bytes.div_ceil(3) * 4
}

/// Whether `page` is a picture with a side no provider takes, by its header alone.
pub fn oversized(page: &Page) -> bool {
    let size = |bytes: &[u8]| image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok();
    page.mime != "application/pdf" && size(&page.bytes).is_some_and(|(width, height)| width.max(height) > MAX_SIDE)
}

/// `pages` with the pictures made smaller until all pages together are at most `room` bytes of
/// base64. A picture under its share of the room (and not [`oversized`]), and every PDF, stays as
/// it is. `None` when that can't be done: a PDF alone is over, or a picture can't be decoded or is
/// too large to.
pub async fn fit(pages: &[Page], room: usize) -> Option<Vec<Page>> {
    // One at a time: a decoded photo takes far more memory than its file
    static ONE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let _one = ONE.acquire().await.ok()?;
    let pages = pages.to_vec();
    tokio::task::spawn_blocking(move || fit_now(pages, room)).await.ok().flatten()
}

fn fit_now(mut pages: Vec<Page>, room: usize) -> Option<Vec<Page>> {
    let is_picture = |p: &Page| p.mime != "application/pdf";
    let fixed: usize = pages.iter().filter(|p| !is_picture(p)).map(|p| base64_len(p.bytes.len())).sum();
    let mut left = room.checked_sub(fixed)?;
    // Smallest first: what a small picture doesn't use of its share goes to the larger ones
    let mut order: Vec<usize> = (0..pages.len()).filter(|i| is_picture(&pages[*i])).collect();
    order.sort_by_key(|i| pages[*i].bytes.len());
    for (done, i) in order.iter().enumerate() {
        let share = left / (order.len() - done);
        let page = &mut pages[*i];
        if base64_len(page.bytes.len()) > share || oversized(page) {
            *page = Page { mime: "image/jpeg".into(), bytes: smaller(&page.bytes, share)? };
        }
        left -= base64_len(page.bytes.len());
    }
    Some(pages)
}

/// `bytes` as a JPEG of at most `share` bytes of base64.
fn smaller(bytes: &[u8], share: usize) -> Option<Vec<u8>> {
    let mut picture = decode(bytes)?;
    for side in SIDES {
        // `thumbnail` would also make a small picture larger
        if picture.width().max(picture.height()) > side {
            picture = picture.thumbnail(side, side);
        }
        let flat = on_white(&picture);
        for quality in QUALITIES {
            let mut out = Vec::new();
            let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
            flat.write_with_encoder(encoder).ok()?;
            if base64_len(out.len()) <= share {
                return Some(out);
            }
        }
    }
    None
}

/// The picture in `bytes`, turned the way its camera says. The size is read from the header and
/// checked before anything is allocated for the pixels.
fn decode(bytes: &[u8]) -> Option<image::DynamicImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_DECODED_BYTES);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS || decoder.total_bytes() > MAX_DECODED_BYTES {
        return None;
    }
    // A JPEG written again loses its orientation mark, so a sideways photo is turned here
    let turn = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut picture = image::DynamicImage::from_decoder(decoder).ok()?;
    if picture.width().max(picture.height()) > LONGEST_SIDE {
        picture = picture.thumbnail(LONGEST_SIDE, LONGEST_SIDE);
    }
    picture.apply_orientation(turn);
    Some(picture)
}

/// The picture without transparency (JPEG has none), over white: a scan's black text on a clear
/// background stays readable.
fn on_white(picture: &image::DynamicImage) -> image::RgbImage {
    if !picture.color().has_alpha() {
        return picture.to_rgb8();
    }
    let clear = picture.to_rgba8();
    image::RgbImage::from_fn(clear.width(), clear.height(), |x, y| {
        let [r, g, b, a] = clear.get_pixel(x, y).0;
        let a = u16::from(a);
        let over = |c: u8| u8::try_from((u16::from(c) * a + 255 * (255 - a)) / 255).unwrap_or(255);
        image::Rgb([over(r), over(g), over(b)])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture no codec can pack: every pixel differs from the next.
    fn noise(width: u32, height: u32) -> image::RgbImage {
        let mut n = 0x2545_F491_u32;
        image::RgbImage::from_fn(width, height, |_, _| {
            n ^= n << 13;
            n ^= n >> 17;
            n ^= n << 5;
            let [r, g, b, _] = n.to_le_bytes();
            image::Rgb([r, g, b])
        })
    }

    fn encoded(picture: &image::DynamicImage, format: image::ImageFormat) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        picture.write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    fn page(mime: &str, bytes: Vec<u8>) -> Page {
        Page { mime: mime.into(), bytes }
    }

    fn total(pages: &[Page]) -> usize {
        pages.iter().map(|p| base64_len(p.bytes.len())).sum()
    }

    #[test]
    fn a_large_picture_fits_its_room_and_a_small_one_and_a_pdf_stay() {
        let large = page("image/png", encoded(&noise(1_800, 900).into(), image::ImageFormat::Png));
        let small = page("image/png", encoded(&noise(20, 20).into(), image::ImageFormat::Png));
        let pdf = page("application/pdf", vec![b'%'; 30_000]);
        let room = 400_000;
        let sent = fit_now(vec![large, small.clone(), pdf.clone()], room).expect("fits");
        assert!(total(&sent) <= room, "{} over {room}", total(&sent));
        assert_eq!((sent[1].mime.as_str(), &sent[1].bytes), ("image/png", &small.bytes));
        assert_eq!((sent[2].mime.as_str(), &sent[2].bytes), ("application/pdf", &pdf.bytes));
        assert_eq!(sent[0].mime, "image/jpeg");
        let picture = image::load_from_memory(&sent[0].bytes).expect("a valid picture");
        assert!(picture.width() <= LONGEST_SIDE);
        assert_eq!(picture.width() / picture.height(), 2, "its shape changed");
    }

    #[test]
    fn several_large_pictures_share_the_room() {
        let large = page("image/png", encoded(&noise(900, 900).into(), image::ImageFormat::Png));
        let room = 600_000;
        let sent = fit_now(vec![large; 4], room).expect("fits");
        assert!(total(&sent) <= room, "{} over {room}", total(&sent));
        assert!(sent.iter().all(|p| image::load_from_memory(&p.bytes).is_ok()));
    }

    #[test]
    fn what_cannot_be_made_smaller_is_refused() {
        assert!(fit_now(vec![page("application/pdf", vec![b'%'; 30_000])], 1_000).is_none(), "a PDF");
        assert!(fit_now(vec![page("image/gif", [b"GIF89a".as_slice(), &[0; 30_000]].concat())], 1_000).is_none(), "a GIF");
        assert!(fit_now(vec![page("image/png", vec![7; 30_000])], 1_000).is_none(), "not a picture");
    }

    /// A small file that claims a huge picture is refused by its header; a wide one is made smaller.
    #[test]
    fn a_small_file_with_a_huge_picture_is_refused_and_a_wide_one_is_not() {
        // The header of a 60,000 x 60,000 PNG (its checksum included) and no pixels
        let mut huge = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        huge.extend(60_000_u32.to_be_bytes());
        huge.extend(60_000_u32.to_be_bytes());
        huge.extend([8, 2, 0, 0, 0]);
        huge.extend(0x0FB0_E215_u32.to_be_bytes());
        huge.extend(b"\0\0\0\0IDAT\x35\xaf\x06\x1e");
        let huge = page("image/png", huge);
        assert!(oversized(&huge));
        assert!(fit_now(vec![huge], 1_000_000).is_none());

        let wide = page("image/png", encoded(&image::GrayImage::new(9_000, 100).into(), image::ImageFormat::Png));
        assert!(oversized(&wide));
        let sent = fit_now(vec![wide], 1_000_000).expect("fits");
        assert_eq!(image::load_from_memory(&sent[0].bytes).unwrap().width(), LONGEST_SIDE);
    }

    #[test]
    fn transparency_becomes_white() {
        let clear = image::RgbaImage::from_fn(2, 1, |x, _| image::Rgba([0, 0, 0, if x == 0 { 0 } else { 255 }]));
        let flat = on_white(&clear.into());
        assert_eq!((flat.get_pixel(0, 0).0, flat.get_pixel(1, 0).0), ([255; 3], [0; 3]));
    }

    /// A JPEG whose EXIF says "turn a quarter clockwise" (orientation 6) is sent upright.
    #[test]
    fn a_sideways_photo_is_turned() {
        let jpeg = encoded(&noise(60, 30).into(), image::ImageFormat::Jpeg);
        let exif = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        let mut turned = vec![0xFF, 0xD8, 0xFF, 0xE1];
        turned.extend(u16::try_from(exif.len() + 2).unwrap().to_be_bytes());
        turned.extend(exif);
        turned.extend(&jpeg[2..]);
        let picture = decode(&turned).expect("a valid picture");
        assert_eq!((picture.width(), picture.height()), (30, 60));
    }
}
