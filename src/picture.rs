// Reads the picture files people have, such as photos and screenshots, with
// Windows' GDI+: PNG, JPEG, BMP, GIF and TIFF.

use crate::fog_image::{shrink, Pixels};
use crate::sys::wide;
use core::ffi::c_void;
use std::path::Path;
use std::sync::OnceLock;

/// Pictures with more pixels get smaller when they are read, as the editor
/// is a 32-bit program with little memory. A map of 128 by 128 tiles has as
/// many.
const MAX_PIXELS: usize = 4096 * 4096;

pub struct Picture {
    pub pixels: Pixels,
    /// The width and height of the picture in the file.
    pub size: (i32, i32),
}

#[repr(C)]
struct StartupInput {
    version: u32,
    callback: *const c_void,
    no_thread: i32,
    no_codecs: i32,
}

#[repr(C)]
struct BitmapData {
    width: u32,
    height: u32,
    stride: i32,
    format: i32,
    pixels: *mut u8,
    reserved: usize,
}

#[repr(C)]
struct PropertyItem {
    id: u32,
    length: u32,
    kind: u16,
    value: *const u16,
}

/// Premultiplied, 0xAARRGGBB, like Pixels.
const FORMAT_32BPP_PARGB: i32 = 0x000e_200b;
const LOCK_READ: u32 = 1;
/// The way a camera was held, in a photo's EXIF data.
const ORIENTATION: u32 = 0x0112;

#[link(name = "gdiplus")]
extern "system" {
    fn GdiplusStartup(token: *mut usize, input: *const StartupInput, output: *mut c_void) -> i32;
    fn GdipCreateBitmapFromFile(path: *const u16, bitmap: *mut *mut c_void) -> i32;
    fn GdipDisposeImage(image: *mut c_void) -> i32;
    fn GdipGetImageWidth(image: *mut c_void, width: *mut u32) -> i32;
    fn GdipGetImageHeight(image: *mut c_void, height: *mut u32) -> i32;
    fn GdipBitmapLockBits(bitmap: *mut c_void, rect: *const [i32; 4], flags: u32, format: i32, data: *mut BitmapData) -> i32;
    fn GdipBitmapUnlockBits(bitmap: *mut c_void, data: *mut BitmapData) -> i32;
    fn GdipGetPropertyItemSize(image: *mut c_void, id: u32, size: *mut u32) -> i32;
    fn GdipGetPropertyItem(image: *mut c_void, id: u32, size: u32, item: *mut c_void) -> i32;
    fn GdipImageRotateFlip(image: *mut c_void, kind: i32) -> i32;
}

fn start() -> bool {
    static STARTED: OnceLock<bool> = OnceLock::new();
    *STARTED.get_or_init(|| {
        let input = StartupInput { version: 1, callback: core::ptr::null(), no_thread: 0, no_codecs: 0 };
        let mut token = 0;
        unsafe { GdiplusStartup(&mut token, &input, core::ptr::null_mut()) == 0 }
    })
}

/// Reads the picture at `path`.
pub fn load(path: &Path) -> Result<Picture, String> {
    if !path.exists() {
        return Err("The file does not exist.".into());
    }
    if !start() {
        return Err("GDI+ did not start.".into());
    }
    let mut bitmap = core::ptr::null_mut();
    unsafe {
        if GdipCreateBitmapFromFile(wide(&path.to_string_lossy()).as_ptr(), &mut bitmap) != 0 || bitmap.is_null() {
            return Err("The file is not a PNG, JPEG, BMP, GIF or TIFF picture.".into());
        }
        turn_upright(bitmap);
        let pixels = read(bitmap);
        GdipDisposeImage(bitmap);
        let pixels = pixels?;
        let size = (pixels.width as i32, pixels.height as i32);
        let factor = (1..).find(|f| pixels.data.len() <= MAX_PIXELS * f * f).unwrap_or(1);
        Ok(Picture { pixels: if factor > 1 { shrink(&pixels, factor) } else { pixels }, size })
    }
}

/// Turns a photo the way it was taken. Phones store it as the sensor saw it.
unsafe fn turn_upright(bitmap: *mut c_void) {
    let mut size = 0;
    if GdipGetPropertyItemSize(bitmap, ORIENTATION, &mut size) != 0 || (size as usize) < core::mem::size_of::<PropertyItem>() {
        return;
    }
    // u64s, for the item's alignment.
    let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
    let item = buffer.as_mut_ptr() as *mut PropertyItem;
    if GdipGetPropertyItem(bitmap, ORIENTATION, size, item.cast()) != 0 || (*item).value.is_null() {
        return;
    }
    // GDI+'s numbers for a turn of 180, 90 and 270 degrees clockwise.
    let turn = match (*item).value.read_unaligned() {
        3 => 2,
        6 => 1,
        8 => 3,
        _ => return,
    };
    GdipImageRotateFlip(bitmap, turn);
}

unsafe fn read(bitmap: *mut c_void) -> Result<Pixels, String> {
    let (mut width, mut height) = (0, 0);
    GdipGetImageWidth(bitmap, &mut width);
    GdipGetImageHeight(bitmap, &mut height);
    if width == 0 || height == 0 {
        return Err("The picture is empty.".into());
    }
    let mut data = BitmapData { width: 0, height: 0, stride: 0, format: 0, pixels: core::ptr::null_mut(), reserved: 0 };
    if GdipBitmapLockBits(bitmap, &[0, 0, width as i32, height as i32], LOCK_READ, FORMAT_32BPP_PARGB, &mut data) != 0 {
        return Err("The picture is too large or damaged.".into());
    }
    let mut pixels = Pixels::new(width as usize, height as usize);
    for (y, row) in pixels.data.chunks_mut(width as usize).enumerate() {
        let source = data.pixels.offset(y as isize * data.stride as isize) as *const u32;
        core::ptr::copy_nonoverlapping(source, row.as_mut_ptr(), width as usize);
    }
    GdipBitmapUnlockBits(bitmap, &mut data);
    Ok(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file in the folder for temporary files, deleted afterwards.
    struct File(std::path::PathBuf);

    impl File {
        fn new(name: &str) -> File {
            File(std::env::temp_dir().join(format!("vxace-mapper-{}-{name}", std::process::id())))
        }
    }

    impl Drop for File {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn reads_a_png_with_its_transparency() {
        let file = File::new("a.png");
        let mut pixels = Pixels::new(3, 2);
        pixels.data = vec![0xffff_0000, 0xff00_ff00, 0xff00_00ff, 0, 0x8080_0000, 0xffff_ffff];
        pixels.save(&file.0).unwrap();
        let read = load(&file.0).unwrap().pixels;
        assert_eq!((read.width, read.height), (3, 2));
        assert_eq!(read.data, pixels.data);
    }

    #[test]
    fn large_pictures_get_smaller() {
        let file = File::new("large.png");
        Pixels::new(8192, 2050).save(&file.0).unwrap();
        let large = load(&file.0).unwrap();
        assert_eq!((large.pixels.width, large.pixels.height, large.size), (4096, 1025, (8192, 2050)));
    }

    #[test]
    fn a_photo_comes_out_upright() {
        // 32 by 16 pixels, red on the left and blue on the right, with a note
        // that the camera was held on its side.
        let file = File::new("turned.jpg");
        std::fs::write(&file.0, include_bytes!("testdata/turned.jpg")).unwrap();
        let photo = load(&file.0).unwrap().pixels;
        assert_eq!((photo.width, photo.height), (16, 32));
        let red = |x: usize, y: usize| photo.data[y * 16 + x] >> 16 & 0xff > 200;
        assert!(red(8, 4) && !red(8, 28));
    }

    #[test]
    fn says_what_is_wrong_with_other_files() {
        let file = File::new("note.txt");
        std::fs::write(&file.0, "not a picture").unwrap();
        assert!(load(&file.0).is_err_and(|e| e.contains("PNG")));
        assert!(load(Path::new("C:/no/such/file.png")).is_err_and(|e| e.contains("exist")));
    }
}
